use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use super::Project;
use crate::safety::canon_eq;
use crate::target::{Action, Scope, Target};

/// Artifact directories that can appear outside a Flutter package, typically in
/// Gradle or Kotlin Multiplatform projects sitting alongside them.
pub const ORPHAN_NAMES: &[&str] = &["build", ".dart_tool", ".gradle", ".cxx"];

/// Directories that are never worth walking into. `.venv` and `site-packages`
/// are here because Python packages contain their own `build` directories that
/// have nothing to do with us.
pub const SKIP: &[&str] = &[
    ".git",
    "node_modules",
    "Pods",
    ".symlinks",
    ".venv",
    "venv",
    "site-packages",
];

/// Pre-indexed project paths and scan-root metadata for fast O(1) ancestor lookups.
#[derive(Debug, Clone)]
pub struct ProjectIndex {
    pub scan_root: PathBuf,
    pub scan_root_is_git: bool,
    pub scan_root_is_project: bool,
    pub scan_root_name: String,
    pub known_project_paths: Vec<PathBuf>,
}

impl ProjectIndex {
    pub fn new(scan_root: &Path, known_projects: &[Project]) -> Self {
        let scan_root_canon = scan_root
            .canonicalize()
            .unwrap_or_else(|_| scan_root.to_path_buf());
        let scan_root_is_git = scan_root_canon.join(".git").exists();
        let known_paths: Vec<PathBuf> = known_projects
            .iter()
            .map(|p| p.path.canonicalize().unwrap_or_else(|_| p.path.clone()))
            .collect();
        let scan_root_is_project = scan_root_is_git
            || scan_root_canon.join("pubspec.yaml").is_file()
            || known_paths.contains(&scan_root_canon);
        let scan_root_name = scan_root_canon
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| scan_root_canon.display().to_string());

        Self {
            scan_root: scan_root_canon,
            scan_root_is_git,
            scan_root_is_project,
            scan_root_name,
            known_project_paths: known_paths,
        }
    }

    pub fn group_for(&self, path: &Path) -> (String, String) {
        let path_canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());

        if path_canon == self.scan_root {
            return (self.scan_root_name.clone(), String::new());
        }

        if self.scan_root_is_project {
            let sub = path_canon
                .strip_prefix(&self.scan_root)
                .unwrap_or(&path_canon)
                .display()
                .to_string();
            return (self.scan_root_name.clone(), sub);
        }

        let mut ancestors: Vec<PathBuf> = Vec::new();
        let mut curr = path_canon.as_path();
        while curr != self.scan_root {
            ancestors.push(curr.to_path_buf());
            if let Some(parent) = curr.parent() {
                curr = parent;
            } else {
                break;
            }
        }
        ancestors.reverse();

        for anc in &ancestors {
            if anc.join(".git").exists() {
                let group_name = anc
                    .strip_prefix(&self.scan_root)
                    .unwrap_or(anc)
                    .display()
                    .to_string();
                let sub = path_canon
                    .strip_prefix(anc)
                    .unwrap_or(&path_canon)
                    .display()
                    .to_string();
                return (group_name, sub);
            }
        }

        for anc in &ancestors {
            if self.known_project_paths.contains(anc) {
                let group_name = anc
                    .strip_prefix(&self.scan_root)
                    .unwrap_or(anc)
                    .display()
                    .to_string();
                let sub = path_canon
                    .strip_prefix(anc)
                    .unwrap_or(&path_canon)
                    .display()
                    .to_string();
                return (group_name, sub);
            }
        }

        if let Some(top) = ancestors.first() {
            let group_name = top
                .strip_prefix(&self.scan_root)
                .unwrap_or(top)
                .display()
                .to_string();
            let sub = path_canon
                .strip_prefix(top)
                .unwrap_or(&path_canon)
                .display()
                .to_string();
            return (group_name, sub);
        }

        let name = path_canon
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path_canon.display().to_string());
        (name, String::new())
    }
}

/// Determines the top-level group name (repository or top project folder relative
/// to `scan_root`) and the relative subproject path within that group.
pub fn group_for(path: &Path, scan_root: &Path, known_projects: &[Project]) -> (String, String) {
    let index = ProjectIndex::new(scan_root, known_projects);
    index.group_for(path)
}

pub fn for_project_with_index(project: &Project, index: &ProjectIndex) -> Vec<Target> {
    let root = &project.path;
    let (group, sub_path) = index.group_for(root);
    let mut targets = Vec::new();

    let make_label = |artifact: &str| {
        if sub_path.is_empty() {
            artifact.to_string()
        } else {
            format!("{sub_path} › {artifact}")
        }
    };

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

/// Every artifact a single project leaves behind, including the ones
/// `flutter clean` does not remove.
pub fn for_project(project: &Project, scan_root: &Path, known_projects: &[Project]) -> Vec<Target> {
    let index = ProjectIndex::new(scan_root, known_projects);
    for_project_with_index(project, &index)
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

pub fn is_project_artifact(path: &Path, projects: &[Project]) -> bool {
    for project in projects {
        if canon_eq(path, &project.path.join("build"))
            || canon_eq(path, &project.path.join(".dart_tool"))
            || canon_eq(path, &project.path.join(".gradle"))
            || canon_eq(path, &project.path.join("android/.gradle"))
        {
            return true;
        }
        let android_dir = project.path.join("android");
        if let (Ok(canon_path), Ok(canon_android)) =
            (path.canonicalize(), android_dir.canonicalize())
            && canon_path.starts_with(canon_android)
            && canon_path.file_name().is_some_and(|n| n == ".cxx")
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
