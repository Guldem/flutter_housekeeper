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

/// Determines the top-level group name (repository or top project folder relative
/// to `scan_root`) and the relative subproject path within that group.
pub fn group_for(path: &Path, scan_root: &Path, known_projects: &[Project]) -> (String, String) {
    let scan_root = scan_root
        .canonicalize()
        .unwrap_or_else(|_| scan_root.to_path_buf());
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());

    let scan_root_is_git = scan_root.join(".git").exists();
    let scan_root_is_project = scan_root_is_git
        || scan_root.join("pubspec.yaml").is_file()
        || known_projects
            .iter()
            .any(|p| p.path.canonicalize().unwrap_or_else(|_| p.path.clone()) == scan_root);

    if path == scan_root {
        let name = scan_root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| scan_root.display().to_string());
        return (name, String::new());
    }

    if scan_root_is_project {
        let name = scan_root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| scan_root.display().to_string());
        let sub = path
            .strip_prefix(&scan_root)
            .unwrap_or(&path)
            .display()
            .to_string();
        return (name, sub);
    }

    // Collect all ancestors between scan_root and path (exclusive of scan_root, inclusive of path)
    let mut ancestors: Vec<PathBuf> = Vec::new();
    let mut curr = path.as_path();
    while curr != scan_root {
        ancestors.push(curr.to_path_buf());
        if let Some(parent) = curr.parent() {
            curr = parent;
        } else {
            break;
        }
    }
    ancestors.reverse();

    // 1. Look for highest ancestor with .git
    for anc in &ancestors {
        if anc.join(".git").exists() {
            let group_name = anc
                .strip_prefix(&scan_root)
                .unwrap_or(anc)
                .display()
                .to_string();
            let sub = path
                .strip_prefix(anc)
                .unwrap_or(&path)
                .display()
                .to_string();
            return (group_name, sub);
        }
    }

    // 2. Look for highest ancestor that is a known Flutter project
    for anc in &ancestors {
        if known_projects
            .iter()
            .any(|p| p.path.canonicalize().unwrap_or_else(|_| p.path.clone()) == *anc)
        {
            let group_name = anc
                .strip_prefix(&scan_root)
                .unwrap_or(anc)
                .display()
                .to_string();
            let sub = path
                .strip_prefix(anc)
                .unwrap_or(&path)
                .display()
                .to_string();
            return (group_name, sub);
        }
    }

    // 3. Fallback: use first directory under scan_root as group
    if let Some(top) = ancestors.first() {
        let group_name = top
            .strip_prefix(&scan_root)
            .unwrap_or(top)
            .display()
            .to_string();
        let sub = path
            .strip_prefix(top)
            .unwrap_or(&path)
            .display()
            .to_string();
        return (group_name, sub);
    }

    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    (name, String::new())
}

/// Every artifact a single project leaves behind, including the ones
/// `flutter clean` does not remove.
pub fn for_project(project: &Project, scan_root: &Path, known_projects: &[Project]) -> Vec<Target> {
    let root = &project.path;
    let (group, sub_path) = group_for(root, scan_root, known_projects);
    let mut targets = Vec::new();

    let make_label = |artifact: &str| {
        if sub_path.is_empty() {
            artifact.to_string()
        } else {
            format!("{sub_path} › {artifact}")
        }
    };

    // `flutter clean` handles these two together, so they are one row.
    let flutter_managed: Vec<PathBuf> = ["build", ".dart_tool"]
        .iter()
        .map(|d| root.join(d))
        .filter(|p| p.is_dir())
        .collect();

    if !flutter_managed.is_empty() {
        targets.push(
            Target::new(
                &group,
                make_label("build/ + .dart_tool/"),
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
                &group,
                make_label(rel),
                path,
                Action::Delete,
                Scope::Project,
            ));
        }
    }

    for path in find_cxx_dirs(root) {
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        targets.push(Target::new(
            &group,
            make_label(&rel),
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

fn is_project_artifact(path: &Path, projects: &[Project]) -> bool {
    let path_canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    for project in projects {
        let p_canon = project
            .path
            .canonicalize()
            .unwrap_or_else(|_| project.path.clone());
        if path_canon == p_canon.join("build")
            || path_canon == p_canon.join(".dart_tool")
            || path_canon == p_canon.join(".gradle")
            || path_canon == p_canon.join("android/.gradle")
        {
            return true;
        }
        if path_canon.starts_with(p_canon.join("android"))
            && path_canon.file_name().is_some_and(|n| n == ".cxx")
        {
            return true;
        }
    }
    false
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

        // Anything inside a known project that is already covered by `for_project` is skipped.
        if is_project_artifact(&path, projects) {
            walker.skip_current_dir();
            continue;
        }

        found.push(path);
        walker.skip_current_dir();
    }

    found
        .into_iter()
        .map(|path| {
            let (group, sub_path) = group_for(&path, root, projects);
            let label = if sub_path.is_empty() {
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string())
            } else {
                sub_path
            };
            Target::new(group, label, path, Action::Delete, Scope::Orphan)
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

        assert!(for_project(&project, tmp.path(), std::slice::from_ref(&project)).is_empty());
    }

    #[test]
    fn groups_build_and_dart_tool_into_one_flutter_clean_target() {
        let tmp = TempDir::new().unwrap();
        let project = project_at(tmp.path(), "app");
        fs::create_dir(project.path.join("build")).unwrap();
        fs::create_dir(project.path.join(".dart_tool")).unwrap();

        let targets = for_project(&project, tmp.path(), std::slice::from_ref(&project));

        assert_eq!(labels(&targets), ["build/ + .dart_tool/"]);
        assert_eq!(targets[0].group, "app");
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

        let targets = for_project(&project, tmp.path(), std::slice::from_ref(&project));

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

        let targets = for_project(&project, tmp.path(), std::slice::from_ref(&project));

        assert_eq!(labels(&targets), ["android/app/.cxx"]);
    }

    #[test]
    fn formats_nested_subproject_labels() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("monorepo");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();

        let main_app = project_at(&root, "apps/main");
        fs::create_dir_all(main_app.path.join("build")).unwrap();

        let sub_pkg = project_at(&root, "packages/ui");
        fs::create_dir_all(sub_pkg.path.join("build")).unwrap();
        fs::create_dir_all(sub_pkg.path.join("ios/Pods")).unwrap();

        let projects = vec![main_app.clone(), sub_pkg.clone()];

        let main_targets = for_project(&main_app, tmp.path(), &projects);
        assert_eq!(main_targets[0].group, "monorepo");
        assert_eq!(main_targets[0].label, "apps/main › build/ + .dart_tool/");

        let sub_targets = for_project(&sub_pkg, tmp.path(), &projects);
        assert_eq!(sub_targets[0].group, "monorepo");
        assert_eq!(sub_targets[0].label, "packages/ui › build/ + .dart_tool/");
        assert_eq!(sub_targets[1].label, "packages/ui › ios/Pods");
    }

    #[test]
    fn finds_build_dirs_that_belong_to_no_package() {
        let tmp = TempDir::new().unwrap();
        fs::create_dir_all(tmp.path().join("kotlin_app/build")).unwrap();

        let targets = orphans(tmp.path(), &[], &[]);

        assert_eq!(targets[0].group, "kotlin_app");
        assert_eq!(labels(&targets), ["build"]);
        assert_eq!(targets[0].scope, Scope::Orphan);
    }

    #[test]
    fn assigns_orphan_build_to_parent_repo_group() {
        let tmp = TempDir::new().unwrap();
        let repo = tmp.path().join("my_repo");
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::create_dir_all(repo.join("backend/build")).unwrap();

        let targets = orphans(tmp.path(), &[], &[]);

        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].group, "my_repo");
        assert_eq!(targets[0].label, "backend/build");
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

        assert_eq!(targets[0].group, "gradle_app");
        assert_eq!(labels(&targets), ["build"]);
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
        fs::write(
            target_dir.join("CACHEDIR.TAG"),
            "Signature: 8a477f597d28d172",
        )
        .unwrap();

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

        assert_eq!(targets[0].group, "melos_root");
        assert_eq!(labels(&targets), [".dart_tool"]);
    }
}
