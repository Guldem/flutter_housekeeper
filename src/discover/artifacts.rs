use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use super::Project;
use crate::target::{Action, Scope, Target};

/// Artifact directories that can appear outside a Flutter package, typically in
/// Gradle or Kotlin Multiplatform projects sitting alongside them.
const ORPHAN_NAMES: &[&str] = &["build", ".dart_tool", ".gradle", ".cxx"];

/// Directories that are never worth walking into. `.venv` and `site-packages`
/// are here because Python packages contain their own `build` directories that
/// have nothing to do with us.
const SKIP: &[&str] = &[
    ".git",
    "node_modules",
    "Pods",
    ".symlinks",
    ".venv",
    "venv",
    "site-packages",
];

/// Every artifact a single project leaves behind, including the ones
/// `flutter clean` does not remove.
pub fn for_project(project: &Project) -> Vec<Target> {
    let root = &project.path;
    let mut targets = Vec::new();

    // `flutter clean` handles these two together, so they are one row.
    let flutter_managed: Vec<PathBuf> = ["build", ".dart_tool"]
        .iter()
        .map(|d| root.join(d))
        .filter(|p| p.is_dir())
        .collect();

    if !flutter_managed.is_empty() {
        targets.push(
            Target::new(
                &project.name,
                "build/ + .dart_tool/",
                root.clone(),
                Action::FlutterClean {
                    uses_fvm: project.uses_fvm,
                },
                Scope::Project,
            )
            .with_size_paths(flutter_managed),
        );
    }

    // Everything below is left behind by `flutter clean` and must be removed
    // directly. Each path is still re-checked by the safety gate at deletion.
    let leftovers = [
        "ios/Pods",
        "macos/Pods",
        "ios/.symlinks",
        "macos/.symlinks",
        "ios/Flutter/ephemeral",
        "macos/Flutter/ephemeral",
        "linux/flutter/ephemeral",
        "windows/flutter/ephemeral",
        "android/.gradle",
        ".gradle",
    ];

    for rel in leftovers {
        let path = root.join(rel);
        if path.is_dir() {
            targets.push(Target::new(
                &project.name,
                rel,
                path,
                Action::Delete,
                Scope::Project,
            ));
        }
    }

    for path in find_cxx_dirs(root) {
        let label = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        targets.push(Target::new(
            &project.name,
            label,
            path,
            Action::Delete,
            Scope::Project,
        ));
    }

    targets
}

/// NDK build directories, which sit at unpredictable depths under `android/`.
fn find_cxx_dirs(root: &Path) -> Vec<PathBuf> {
    let android = root.join("android");
    if !android.is_dir() {
        return Vec::new();
    }

    WalkDir::new(&android)
        .max_depth(3)
        .into_iter()
        .filter_entry(|e| e.file_name() != ".gradle")
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_dir() && e.file_name() == ".cxx")
        .map(|e| e.into_path())
        .collect()
}

/// Build output belonging to no Flutter package: Gradle modules, Kotlin
/// Multiplatform projects, and leftovers from deleted code.
pub fn orphans(root: &Path, projects: &[Project], excludes: &[String]) -> Vec<Target> {
    let mut found: Vec<PathBuf> = Vec::new();

    let walker = WalkDir::new(root).follow_links(false).into_iter();
    let mut walker = walker.filter_entry(move |e| {
        if e.depth() == 0 {
            return true;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if SKIP.contains(&name.as_str()) || excludes.contains(&name) {
            return false;
        }
        // Cargo and other tools mark their cache roots this way. Their internal
        // `build` directories are not ours to reason about.
        !is_tagged_cache(e.path())
    });

    while let Some(entry) = walker.next() {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_dir() || entry.depth() == 0 {
            continue;
        }

        let name = entry.file_name().to_string_lossy().into_owned();
        if !ORPHAN_NAMES.contains(&name.as_str()) {
            continue;
        }

        let path = entry.path().to_path_buf();

        // Anything inside a known project is already covered by `for_project`.
        if projects.iter().any(|p| path.starts_with(&p.path)) {
            walker.skip_current_dir();
            continue;
        }

        found.push(path);
        walker.skip_current_dir();
    }

    found
        .into_iter()
        .map(|path| {
            let label = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .display()
                .to_string();
            Target::new("Not a Flutter project", label, path, Action::Delete, Scope::Orphan)
        })
        .collect()
}

/// True when a directory carries the standard "this is a cache" marker that
/// Cargo, Gradle and others write.
fn is_tagged_cache(dir: &Path) -> bool {
    dir.join("CACHEDIR.TAG").is_file()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn project_at(root: &Path, rel: &str) -> Project {
        let dir = root.join(rel);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("pubspec.yaml"),
            "name: a\ndependencies:\n  flutter:\n    sdk: flutter\n",
        )
        .unwrap();
        Project::new(dir)
    }

    fn labels(targets: &[Target]) -> Vec<String> {
        targets.iter().map(|t| t.label.clone()).collect()
    }

    #[test]
    fn finds_nothing_in_an_already_clean_project() {
        let tmp = TempDir::new().unwrap();
        let project = project_at(tmp.path(), "app");

        assert!(for_project(&project).is_empty());
    }

    #[test]
    fn groups_build_and_dart_tool_into_one_flutter_clean_target() {
        let tmp = TempDir::new().unwrap();
        let project = project_at(tmp.path(), "app");
        fs::create_dir(project.path.join("build")).unwrap();
        fs::create_dir(project.path.join(".dart_tool")).unwrap();

        let targets = for_project(&project);

        assert_eq!(labels(&targets), ["build/ + .dart_tool/"]);
        assert_eq!(targets[0].size_paths.len(), 2);
        assert!(matches!(targets[0].action, Action::FlutterClean { .. }));
    }

    #[test]
    fn finds_the_leftovers_flutter_clean_ignores() {
        let tmp = TempDir::new().unwrap();
        let project = project_at(tmp.path(), "app");
        for rel in ["ios/Pods", "macos/Pods", "android/.gradle", "ios/.symlinks"] {
            fs::create_dir_all(project.path.join(rel)).unwrap();
        }

        let targets = for_project(&project);

        assert_eq!(
            labels(&targets),
            ["ios/Pods", "macos/Pods", "ios/.symlinks", "android/.gradle"]
        );
        assert!(targets.iter().all(|t| t.action == Action::Delete));
    }

    #[test]
    fn finds_nested_ndk_directories() {
        let tmp = TempDir::new().unwrap();
        let project = project_at(tmp.path(), "app");
        fs::create_dir_all(project.path.join("android/app/.cxx")).unwrap();

        let targets = for_project(&project);

        assert_eq!(labels(&targets), ["android/app/.cxx"]);
    }

    #[test]
    fn finds_build_dirs_that_belong_to_no_package() {
        let tmp = TempDir::new().unwrap();
        fs::create_dir_all(tmp.path().join("kotlin_app/build")).unwrap();

        let targets = orphans(tmp.path(), &[], &[]);

        assert_eq!(labels(&targets), ["kotlin_app/build"]);
        assert_eq!(targets[0].scope, Scope::Orphan);
    }

    #[test]
    fn ignores_build_dirs_already_covered_by_a_project() {
        let tmp = TempDir::new().unwrap();
        let project = project_at(tmp.path(), "app");
        fs::create_dir(project.path.join("build")).unwrap();

        let targets = orphans(tmp.path(), std::slice::from_ref(&project), &[]);

        assert!(targets.is_empty());
    }

    #[test]
    fn does_not_descend_into_an_orphan_it_already_found() {
        let tmp = TempDir::new().unwrap();
        fs::create_dir_all(tmp.path().join("gradle_app/build/intermediates/build")).unwrap();

        let targets = orphans(tmp.path(), &[], &[]);

        assert_eq!(labels(&targets), ["gradle_app/build"]);
    }

    #[test]
    fn honours_excludes_when_hunting_orphans() {
        let tmp = TempDir::new().unwrap();
        fs::create_dir_all(tmp.path().join("archive/old/build")).unwrap();

        let targets = orphans(tmp.path(), &[], &["archive".to_string()]);

        assert!(targets.is_empty());
    }

    #[test]
    fn ignores_build_dirs_inside_a_cargo_target_directory() {
        let tmp = TempDir::new().unwrap();
        let target_dir = tmp.path().join("rust_app/target");
        fs::create_dir_all(target_dir.join("debug/build")).unwrap();
        fs::write(target_dir.join("CACHEDIR.TAG"), "Signature: 8a477f597d28d172").unwrap();

        let found = orphans(tmp.path(), &[], &[]);

        assert!(found.is_empty(), "Cargo internals are not ours: {found:?}");
    }

    #[test]
    fn ignores_build_dirs_inside_a_python_virtualenv() {
        let tmp = TempDir::new().unwrap();
        fs::create_dir_all(tmp.path().join("tool/.venv/lib/site-packages/build")).unwrap();

        assert!(orphans(tmp.path(), &[], &[]).is_empty());
    }

    #[test]
    fn treats_a_stray_dart_tool_as_one_orphan() {
        let tmp = TempDir::new().unwrap();
        fs::create_dir_all(tmp.path().join("melos_root/.dart_tool/build")).unwrap();

        let targets = orphans(tmp.path(), &[], &[]);

        assert_eq!(labels(&targets), ["melos_root/.dart_tool"]);
    }
}
