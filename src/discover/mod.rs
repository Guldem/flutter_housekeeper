pub mod artifacts;
pub mod global;
pub mod project;

pub use crate::project::Project;
pub use global::Locations;
pub use project::{ScanError, scan, scan_into};

use std::path::Path;
use walkdir::WalkDir;

use crate::config::Config;
use crate::discover::artifacts::{ORPHAN_NAMES, ProjectIndex, SKIP};
use crate::target::{Action, Scope, Target};

/// Performs a single filesystem walk under `scan_root`, discovering all Flutter projects
/// and orphan build directories in one pass.
pub fn scan_all_into<F>(
    root: &Path,
    excludes: &[String],
    mut on_project: F,
) -> (Vec<Project>, Vec<Target>, Vec<ScanError>)
where
    F: FnMut(&Project),
{
    let mut errors = Vec::new();
    let mut projects = Vec::new();
    let mut orphan_candidates = Vec::new();

    let walker = WalkDir::new(root).follow_links(false).into_iter();
    let mut walker = walker.filter_entry(move |e| {
        if e.depth() == 0 {
            return true;
        }
        let name = e.file_name().to_string_lossy();
        if SKIP.contains(&name.as_ref()) || excludes.iter().any(|ex| ex == name.as_ref()) {
            return false;
        }
        if e.file_type().is_dir() && e.path().join("CACHEDIR.TAG").is_file() {
            return false;
        }
        true
    });

    while let Some(entry) = walker.next() {
        let entry = match entry {
            Ok(e) => e,
            Err(err) => {
                errors.push(ScanError {
                    path: err.path().unwrap_or(root).to_path_buf(),
                    message: err.to_string(),
                });
                continue;
            }
        };

        if !entry.file_type().is_dir() || entry.depth() == 0 {
            continue;
        }

        let name = entry.file_name().to_string_lossy();

        // If it's a hidden directory (starts with '.')
        if name.starts_with('.') && name != "." {
            if ORPHAN_NAMES.contains(&name.as_ref()) {
                orphan_candidates.push(entry.path().to_path_buf());
            }
            walker.skip_current_dir();
            continue;
        }

        // If it's an artifact name like build or .cxx
        if ORPHAN_NAMES.contains(&name.as_ref()) {
            orphan_candidates.push(entry.path().to_path_buf());
            walker.skip_current_dir();
            continue;
        }

        // Check for pubspec.yaml
        let pubspec = entry.path().join("pubspec.yaml");
        if pubspec.is_file() {
            match project::is_flutter_package(&pubspec) {
                Ok(true) => {
                    let p = Project::new(entry.path().to_path_buf());
                    on_project(&p);
                    projects.push(p);
                }
                Ok(false) => {}
                Err(message) => errors.push(ScanError {
                    path: pubspec,
                    message,
                }),
            }
        }
    }

    projects.sort_by_key(|a| a.name.to_lowercase());
    let index = ProjectIndex::new(root, &projects);

    let mut targets: Vec<Target> = projects
        .iter()
        .flat_map(|p| artifacts::for_project_with_index(p, &index))
        .collect();

    for candidate in orphan_candidates {
        if artifacts::is_project_artifact(&candidate, &projects) {
            continue;
        }
        let (group, sub_path) = index.group_for(&candidate);
        let label = if sub_path.is_empty() {
            candidate
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| candidate.display().to_string())
        } else {
            sub_path
        };
        targets.push(Target::new(
            group,
            label,
            candidate,
            Action::Delete,
            Scope::Orphan,
        ));
    }

    (projects, targets, errors)
}

/// Collects every target for the current configuration using a single-walk discovery.
pub fn collect(config: &Config, global: bool, locations: &Locations) -> (Vec<Target>, Vec<String>) {
    let (_projects, mut targets, scan_errors) =
        scan_all_into(&config.scan_root, &config.exclude, |_| {});

    if global {
        targets.extend(global::discover(
            locations,
            &config.usage_roots,
            config.include_pub_cache,
            config.include_xcode_archives,
        ));
    }

    let errors = scan_errors
        .into_iter()
        .map(|e| format!("{}: {}", e.path.display(), e.message))
        .collect();

    (targets, errors)
}

/// Helper that scans projects streaming progress through `on_project`, then builds all targets.
pub fn collect_streamed<F>(
    config: &Config,
    global: bool,
    locations: &Locations,
    on_project: F,
) -> (Vec<Target>, Vec<ScanError>)
where
    F: FnMut(&Project),
{
    let (_projects, mut targets, errors) =
        scan_all_into(&config.scan_root, &config.exclude, on_project);

    if global {
        targets.extend(global::discover(
            locations,
            &config.usage_roots,
            config.include_pub_cache,
            config.include_xcode_archives,
        ));
    }

    (targets, errors)
}
