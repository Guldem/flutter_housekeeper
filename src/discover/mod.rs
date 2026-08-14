pub mod artifacts;
pub mod global;
pub mod project;

pub use crate::project::Project;
pub use global::Locations;
pub use project::{ScanError, scan, scan_into};

use crate::config::Config;
use crate::target::Target;

/// Collects every target for the current configuration.
pub fn collect(config: &Config, global: bool, locations: &Locations) -> (Vec<Target>, Vec<String>) {
    let (projects, scan_errors) = scan(&config.scan_root, &config.exclude);

    let mut targets: Vec<Target> = projects
        .iter()
        .flat_map(|p| artifacts::for_project(p, &config.scan_root, &projects))
        .collect();

    targets.extend(artifacts::orphans(
        &config.scan_root,
        &projects,
        &config.exclude,
    ));

    if global {
        targets.extend(global::discover(
            locations,
            &config.usage_roots,
            config.include_pub_cache,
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
    mut on_project: F,
) -> (Vec<Target>, Vec<ScanError>)
where
    F: FnMut(&Project),
{
    let mut projects = Vec::new();
    let errors = scan_into(&config.scan_root, &config.exclude, |p| {
        on_project(&p);
        projects.push(p);
    });

    let mut targets: Vec<Target> = projects
        .iter()
        .flat_map(|p| artifacts::for_project(p, &config.scan_root, &projects))
        .collect();

    targets.extend(artifacts::orphans(
        &config.scan_root,
        &projects,
        &config.exclude,
    ));

    if global {
        targets.extend(global::discover(
            locations,
            &config.usage_roots,
            config.include_pub_cache,
        ));
    }

    (targets, errors)
}
