use std::path::{Path, PathBuf};

use walkdir::{DirEntry, WalkDir};
use yaml_rust2::YamlLoader;

use super::Project;

/// Directories that never contain a project we care about.
const ALWAYS_SKIP: &[&str] = &[
    ".git",
    "build",
    ".dart_tool",
    "Pods",
    ".symlinks",
    "node_modules",
    ".fvm",
    "Carthage",
    ".gradle",
];

/// A directory we could not read, or a pubspec we could not parse.
#[derive(Debug, Clone)]
pub struct ScanError {
    pub path: PathBuf,
    pub message: String,
}

/// Walks `root` and reports every Flutter project found.
///
/// Projects are streamed through `on_project` so a caller can render progress
/// while the walk is still running.
pub fn scan_into<F>(root: &Path, excludes: &[String], mut on_project: F) -> Vec<ScanError>
where
    F: FnMut(Project),
{
    let mut errors = Vec::new();

    let walker = WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(move |e| keep(e, excludes));

    for entry in walker {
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

        if !entry.file_type().is_dir() {
            continue;
        }

        let pubspec = entry.path().join("pubspec.yaml");
        if !pubspec.is_file() {
            continue;
        }

        match is_flutter_package(&pubspec) {
            Ok(true) => {
                let path = entry.into_path();
                on_project(Project::new(path));
            }
            Ok(false) => {}
            Err(message) => errors.push(ScanError {
                path: pubspec,
                message,
            }),
        }
    }

    errors
}

/// Collects every Flutter project under `root`, sorted by name.
pub fn scan(root: &Path, excludes: &[String]) -> (Vec<Project>, Vec<ScanError>) {
    let mut projects = Vec::new();
    let errors = scan_into(root, excludes, |p| projects.push(p));
    projects.sort_by_key(|a| a.name.to_lowercase());
    (projects, errors)
}

/// Decides whether the walker should visit `entry`.
fn keep(entry: &DirEntry, excludes: &[String]) -> bool {
    if entry.depth() == 0 {
        return true;
    }

    let name = entry.file_name().to_string_lossy();

    if entry.file_type().is_dir() {
        if name.starts_with('.') && name != "." {
            // Hidden directories hold caches and tooling, never projects.
            return false;
        }
        if ALWAYS_SKIP.contains(&name.as_ref()) || excludes.iter().any(|e| *e == name) {
            return false;
        }
    }

    true
}

/// True when the pubspec declares a dependency on Flutter.
pub(crate) fn is_flutter_package(pubspec: &Path) -> Result<bool, String> {
    let text = std::fs::read_to_string(pubspec).map_err(|e| e.to_string())?;
    let docs = YamlLoader::load_from_str(&text).map_err(|e| e.to_string())?;
    let Some(doc) = docs.first() else {
        return Ok(false);
    };

    let Some(deps) = doc["dependencies"].as_hash() else {
        return Ok(false);
    };

    Ok(deps.keys().any(|k| k.as_str() == Some("flutter")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    const FLUTTER_PUBSPEC: &str = "name: app\ndependencies:\n  flutter:\n    sdk: flutter\n";
    const DART_PUBSPEC: &str = "name: lib\ndependencies:\n  meta: ^1.0.0\n";

    fn project(root: &Path, rel: &str, pubspec: &str) -> PathBuf {
        let dir = root.join(rel);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("pubspec.yaml"), pubspec).unwrap();
        dir
    }

    fn names(projects: &[Project]) -> Vec<String> {
        projects.iter().map(|p| p.name.clone()).collect()
    }

    #[test]
    fn finds_flutter_projects() {
        let tmp = TempDir::new().unwrap();
        project(tmp.path(), "app_one", FLUTTER_PUBSPEC);

        let (projects, errors) = scan(tmp.path(), &[]);

        assert_eq!(names(&projects), ["app_one"]);
        assert!(errors.is_empty());
    }

    #[test]
    fn ignores_pure_dart_packages() {
        let tmp = TempDir::new().unwrap();
        project(tmp.path(), "dart_lib", DART_PUBSPEC);

        let (projects, _) = scan(tmp.path(), &[]);

        assert!(projects.is_empty());
    }

    #[test]
    fn ignores_directories_without_a_pubspec() {
        let tmp = TempDir::new().unwrap();
        fs::create_dir_all(tmp.path().join("notes/deep")).unwrap();

        let (projects, _) = scan(tmp.path(), &[]);

        assert!(projects.is_empty());
    }

    #[test]
    fn finds_nested_flutter_subprojects() {
        let tmp = TempDir::new().unwrap();
        project(tmp.path(), "app", FLUTTER_PUBSPEC);
        project(tmp.path(), "app/example", FLUTTER_PUBSPEC);

        let (projects, _) = scan(tmp.path(), &[]);

        assert_eq!(names(&projects), ["app", "example"]);
    }

    #[test]
    fn finds_projects_nested_below_plain_directories() {
        let tmp = TempDir::new().unwrap();
        project(tmp.path(), "clients/acme/app", FLUTTER_PUBSPEC);

        let (projects, _) = scan(tmp.path(), &[]);

        assert_eq!(names(&projects), ["app"]);
    }

    #[test]
    fn honours_excludes() {
        let tmp = TempDir::new().unwrap();
        project(tmp.path(), "archive/old_app", FLUTTER_PUBSPEC);
        project(tmp.path(), "current", FLUTTER_PUBSPEC);

        let (projects, _) = scan(tmp.path(), &["archive".to_string()]);

        assert_eq!(names(&projects), ["current"]);
    }

    #[test]
    fn detects_fvm_projects() {
        let tmp = TempDir::new().unwrap();
        let dir = project(tmp.path(), "pinned", FLUTTER_PUBSPEC);
        fs::write(dir.join(".fvmrc"), "{}").unwrap();

        let (projects, _) = scan(tmp.path(), &[]);

        assert!(projects[0].uses_fvm);
    }

    #[test]
    fn reports_malformed_pubspecs_without_panicking() {
        let tmp = TempDir::new().unwrap();
        project(tmp.path(), "broken", "name: [unclosed\n");

        let (projects, errors) = scan(tmp.path(), &[]);

        assert!(projects.is_empty());
        assert_eq!(errors.len(), 1);
    }

    #[test]
    fn parses_flow_style_pubspec() {
        let tmp = TempDir::new().unwrap();
        project(
            tmp.path(),
            "flow_app",
            "name: flow_app\ndependencies: {flutter: {sdk: flutter}}\n",
        );

        let (projects, errors) = scan(tmp.path(), &[]);

        assert_eq!(names(&projects), ["flow_app"]);
        assert!(errors.is_empty());
    }

    #[test]
    fn ignores_commented_flutter_dependency() {
        let tmp = TempDir::new().unwrap();
        project(
            tmp.path(),
            "commented_app",
            "name: commented_app\ndependencies:\n  # flutter:\n  meta: ^1.0.0\n",
        );

        let (projects, _) = scan(tmp.path(), &[]);

        assert!(projects.is_empty());
    }

    #[test]
    fn ignores_dev_dependencies_only() {
        let tmp = TempDir::new().unwrap();
        project(
            tmp.path(),
            "test_pkg",
            "name: test_pkg\ndev_dependencies:\n  flutter_test:\n    sdk: flutter\n",
        );

        let (projects, _) = scan(tmp.path(), &[]);

        assert!(projects.is_empty());
    }
}
