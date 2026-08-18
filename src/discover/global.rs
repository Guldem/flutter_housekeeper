use std::collections::HashSet;
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::safety::Guard;
use crate::target::{Action, Safety, Scope, Target};

pub const DERIVED_DATA_GROUP: &str = "Xcode DerivedData";
pub const DEVICE_SUPPORT_GROUP: &str = "Xcode iOS DeviceSupport";
pub const ARCHIVES_GROUP: &str = "Xcode Archives";
pub const COCOAPODS_REPOS_GROUP: &str = "CocoaPods Spec Repos";
pub const FVM_GROUP: &str = "Flutter SDKs (fvm)";
pub const GRADLE_GROUP: &str = "Gradle caches";
pub const MISC_GROUP: &str = "Other caches";

/// Well-known cache locations, resolved once so tests can point them elsewhere.
#[derive(Debug, Clone)]
pub struct Locations {
    pub derived_data: PathBuf,
    pub ios_device_support: PathBuf,
    pub xcode_archives: PathBuf,
    pub simulator_caches: PathBuf,
    pub fvm_versions: PathBuf,
    pub fvm_default: PathBuf,
    pub gradle_caches: PathBuf,
    pub swiftpm_cache: PathBuf,
    pub cocoapods_cache: PathBuf,
    pub cocoapods_repos: PathBuf,
    pub android_build_cache: PathBuf,
    pub pub_cache: PathBuf,
}

pub fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

impl Locations {
    #[cfg(target_os = "macos")]
    pub fn detect() -> Self {
        let home = home_dir();
        Self {
            derived_data: home.join("Library/Developer/Xcode/DerivedData"),
            ios_device_support: home.join("Library/Developer/Xcode/iOS DeviceSupport"),
            xcode_archives: home.join("Library/Developer/Xcode/Archives"),
            simulator_caches: home.join("Library/Developer/CoreSimulator/Caches"),
            fvm_versions: home.join("fvm/versions"),
            fvm_default: home.join("fvm/default"),
            gradle_caches: home.join(".gradle/caches"),
            swiftpm_cache: home.join("Library/Caches/org.swift.swiftpm"),
            cocoapods_cache: home.join("Library/Caches/CocoaPods"),
            cocoapods_repos: home.join(".cocoapods/repos"),
            android_build_cache: home.join(".android/build-cache"),
            pub_cache: home.join(".pub-cache"),
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn detect() -> Self {
        let home = home_dir();
        Self {
            derived_data: PathBuf::new(),
            ios_device_support: PathBuf::new(),
            xcode_archives: PathBuf::new(),
            simulator_caches: PathBuf::new(),
            fvm_versions: home.join("fvm/versions"),
            fvm_default: home.join("fvm/default"),
            gradle_caches: home.join(".gradle/caches"),
            swiftpm_cache: PathBuf::new(),
            cocoapods_cache: PathBuf::new(),
            cocoapods_repos: PathBuf::new(),
            android_build_cache: home.join(".android/build-cache"),
            pub_cache: home.join(".pub-cache"),
        }
    }

    /// Roots the safety gate must permit for these targets to be removable.
    pub fn guard(&self) -> Guard {
        let mut g = Guard::default();
        if !self.derived_data.as_os_str().is_empty() {
            g = g.with_container(&self.derived_data);
        }
        if !self.ios_device_support.as_os_str().is_empty() {
            g = g.with_container(&self.ios_device_support);
        }
        if !self.xcode_archives.as_os_str().is_empty() {
            g = g.with_container(&self.xcode_archives);
        }
        if !self.simulator_caches.as_os_str().is_empty() {
            g = g.with_exact(&self.simulator_caches);
        }
        if !self.gradle_caches.as_os_str().is_empty() {
            g = g.with_container(&self.gradle_caches);
        }
        if !self.swiftpm_cache.as_os_str().is_empty() {
            g = g.with_exact(&self.swiftpm_cache);
        }
        if !self.cocoapods_repos.as_os_str().is_empty() {
            g = g.with_container(&self.cocoapods_repos);
        }
        if !self.android_build_cache.as_os_str().is_empty() {
            g = g.with_exact(&self.android_build_cache);
        }
        g
    }
}

/// Builds the global cache target list. Nothing is deleted or modified here.
pub fn discover(
    locations: &Locations,
    usage_roots: &[PathBuf],
    include_pub_cache: bool,
    include_xcode_archives: bool,
) -> Vec<Target> {
    let mut targets = Vec::new();
    targets.extend(derived_data(&locations.derived_data));
    targets.extend(ios_device_support(&locations.ios_device_support));
    targets.extend(xcode_archives(
        &locations.xcode_archives,
        include_xcode_archives,
    ));
    targets.extend(fvm(locations, usage_roots));
    targets.extend(gradle(&locations.gradle_caches));
    targets.extend(cocoapods_repos(&locations.cocoapods_repos));
    targets.extend(misc(locations, include_pub_cache));
    targets
}

// -- Xcode ----------------------------------------------------------------

fn derived_data(root: &Path) -> Vec<Target> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };

    let mut targets = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();

        // Shared caches have no owning workspace but are equally disposable.
        if name.ends_with(".noindex") {
            targets.push(Target::new(
                DERIVED_DATA_GROUP,
                format!("{name}  (shared cache)"),
                path,
                Action::Delete,
                Scope::Global,
            ));
            continue;
        }

        let workspace = workspace_of(&path);
        let target = match &workspace {
            Some(w) if !workspace_exists(w) => Target::new(
                DERIVED_DATA_GROUP,
                format!("{}  (project gone)", describe_workspace(w)),
                path,
                Action::Delete,
                Scope::Global,
            )
            .preselected(),
            Some(w) => Target::new(
                DERIVED_DATA_GROUP,
                describe_workspace(w),
                path,
                Action::Delete,
                Scope::Global,
            ),
            None => Target::new(
                DERIVED_DATA_GROUP,
                format!("{name}  (unknown project)"),
                path,
                Action::Delete,
                Scope::Global,
            ),
        };
        targets.push(target);
    }

    targets.sort_by(|a, b| a.label.cmp(&b.label));
    targets
}

fn ios_device_support(root: &Path) -> Vec<Target> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };

    let mut targets: Vec<Target> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            Target::new(
                DEVICE_SUPPORT_GROUP,
                name,
                entry.path(),
                Action::Delete,
                Scope::Global,
            )
        })
        .collect();

    targets.sort_by(|a, b| a.label.cmp(&b.label));
    targets
}

fn xcode_archives(root: &Path, include_archives: bool) -> Vec<Target> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };

    let safety = if include_archives {
        Safety::Safe
    } else {
        Safety::OptIn("--include-xcode-archives")
    };

    let mut targets: Vec<Target> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            Target::new(
                ARCHIVES_GROUP,
                name,
                entry.path(),
                Action::Delete,
                Scope::Global,
            )
            .with_safety(safety.clone())
        })
        .collect();

    targets.sort_by(|a, b| a.label.cmp(&b.label));
    targets
}

fn cocoapods_repos(root: &Path) -> Vec<Target> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };

    let mut targets: Vec<Target> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            Target::new(
                COCOAPODS_REPOS_GROUP,
                name,
                entry.path(),
                Action::Delete,
                Scope::Global,
            )
        })
        .collect();

    targets.sort_by(|a, b| a.label.cmp(&b.label));
    targets
}

/// Reads the workspace a DerivedData folder was built from.
fn workspace_of(dir: &Path) -> Option<PathBuf> {
    let value: plist::Value = plist::from_file(dir.join("info.plist")).ok()?;
    let path = value
        .as_dictionary()?
        .get("WorkspacePath")?
        .as_string()?
        .to_string();
    Some(PathBuf::from(path))
}

fn workspace_exists(workspace: &Path) -> bool {
    workspace.exists()
}

/// Turns `/a/b/myapp/ios/Runner.xcworkspace` into `myapp`, which is what a
/// person recognises. Flutter names every iOS workspace `Runner`.
fn describe_workspace(workspace: &Path) -> String {
    let mut parts: Vec<String> = workspace
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.pop();

    while let Some(last) = parts.last() {
        if matches!(last.as_str(), "ios" | "macos" | "Runner") {
            parts.pop();
        } else {
            break;
        }
    }

    parts
        .pop()
        .unwrap_or_else(|| workspace.display().to_string())
}

// -- fvm ------------------------------------------------------------------

fn fvm(locations: &Locations, usage_roots: &[PathBuf]) -> Vec<Target> {
    let Ok(entries) = std::fs::read_dir(&locations.fvm_versions) else {
        return Vec::new();
    };

    let in_use = referenced_versions(usage_roots, &locations.fvm_default);

    let mut targets: Vec<Target> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|entry| {
            let version = entry.file_name().to_string_lossy().into_owned();
            let safety = if in_use.contains(&version) {
                Safety::InUse("pinned by a project".into())
            } else {
                Safety::Safe
            };

            Target::new(
                FVM_GROUP,
                version.clone(),
                entry.path(),
                Action::FvmRemove { version },
                Scope::Global,
            )
            .with_safety(safety)
        })
        .collect();

    targets.sort_by(|a, b| a.label.cmp(&b.label));
    targets
}

/// Every SDK version some project pins, plus whatever `fvm default` points at.
pub fn referenced_versions(usage_roots: &[PathBuf], fvm_default: &Path) -> HashSet<String> {
    let mut used = HashSet::new();

    if let Ok(target) = std::fs::read_link(fvm_default)
        && let Some(name) = target.file_name()
    {
        used.insert(name.to_string_lossy().into_owned());
    }

    for root in usage_roots {
        for entry in WalkDir::new(root)
            .max_depth(6)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                !matches!(name.as_str(), ".git" | "build" | "node_modules" | "Pods")
            })
            .filter_map(Result::ok)
        {
            if entry.file_name() != ".fvmrc" {
                continue;
            }
            if let Some(version) = pinned_version(entry.path()) {
                used.insert(version);
            }
        }
    }

    used
}

fn pinned_version(fvmrc: &Path) -> Option<String> {
    let text = std::fs::read_to_string(fvmrc).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    Some(value.get("flutter")?.as_str()?.to_string())
}

// -- Gradle ---------------------------------------------------------------

fn gradle(caches: &Path) -> Vec<Target> {
    let Ok(entries) = std::fs::read_dir(caches) else {
        return Vec::new();
    };

    let mut targets: Vec<Target> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let label = match name.as_str() {
                "modules-2" => "modules-2  (downloaded dependencies)".to_string(),
                _ if name.chars().next().is_some_and(|c| c.is_ascii_digit()) => {
                    format!("{name}  (Gradle {name} cache)")
                }
                _ => name.clone(),
            };
            Target::new(
                GRADLE_GROUP,
                label,
                entry.path(),
                Action::Delete,
                Scope::Global,
            )
        })
        .collect();

    targets.sort_by(|a, b| a.label.cmp(&b.label));
    targets
}

// -- Everything else ------------------------------------------------------

fn misc(locations: &Locations, include_pub_cache: bool) -> Vec<Target> {
    let mut targets = Vec::new();

    if locations.simulator_caches.is_dir() {
        targets.push(Target::new(
            MISC_GROUP,
            "CoreSimulator cache",
            locations.simulator_caches.clone(),
            Action::Delete,
            Scope::Global,
        ));
    }

    if locations.swiftpm_cache.is_dir() {
        targets.push(Target::new(
            MISC_GROUP,
            "Swift Package Manager cache",
            locations.swiftpm_cache.clone(),
            Action::Delete,
            Scope::Global,
        ));
    }

    if locations.cocoapods_cache.is_dir() {
        targets.push(Target::new(
            MISC_GROUP,
            "CocoaPods cache",
            locations.cocoapods_cache.clone(),
            Action::Command {
                program: "pod".into(),
                args: vec!["cache".into(), "clean".into(), "--all".into()],
                cwd: home_dir(),
            },
            Scope::Global,
        ));
    }

    if locations.android_build_cache.is_dir() {
        targets.push(Target::new(
            MISC_GROUP,
            "Android build-cache",
            locations.android_build_cache.clone(),
            Action::Delete,
            Scope::Global,
        ));
    }

    if locations.pub_cache.is_dir() {
        let safety = if include_pub_cache {
            Safety::Safe
        } else {
            Safety::OptIn("--include-pub-cache")
        };
        targets.push(
            Target::new(
                MISC_GROUP,
                "Dart pub cache  (forces a re-download for every project)",
                locations.pub_cache.clone(),
                Action::Command {
                    program: "dart".into(),
                    args: vec![
                        "pub".into(),
                        "cache".into(),
                        "clean".into(),
                        "--force".into(),
                    ],
                    cwd: home_dir(),
                },
                Scope::Global,
            )
            .with_safety(safety),
        );
    }

    #[cfg(target_os = "macos")]
    if locations.simulator_caches.is_dir() || locations.derived_data.is_dir() {
        targets.push(Target::new(
            MISC_GROUP,
            "Unavailable iOS Simulators (xcrun simctl)",
            home_dir(),
            Action::Command {
                program: "xcrun".into(),
                args: vec!["simctl".into(), "delete".into(), "unavailable".into()],
                cwd: home_dir(),
            },
            Scope::Global,
        ));
    }

    targets
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn locations_in(tmp: &Path) -> Locations {
        Locations {
            derived_data: tmp.join("DerivedData"),
            ios_device_support: tmp.join("iOS DeviceSupport"),
            xcode_archives: tmp.join("Archives"),
            simulator_caches: tmp.join("SimulatorCaches"),
            fvm_versions: tmp.join("fvm/versions"),
            fvm_default: tmp.join("fvm/default"),
            gradle_caches: tmp.join("gradle/caches"),
            swiftpm_cache: tmp.join("Caches/org.swift.swiftpm"),
            cocoapods_cache: tmp.join("Caches/CocoaPods"),
            cocoapods_repos: tmp.join("CocoaPods/repos"),
            android_build_cache: tmp.join("android/build-cache"),
            pub_cache: tmp.join(".pub-cache"),
        }
    }

    fn derived_entry(root: &Path, name: &str, workspace: Option<&str>) {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        if let Some(workspace) = workspace {
            let mut dict = plist::Dictionary::new();
            dict.insert(
                "WorkspacePath".into(),
                plist::Value::String(workspace.into()),
            );
            plist::to_file_xml(dir.join("info.plist"), &plist::Value::Dictionary(dict)).unwrap();
        }
    }

    #[test]
    fn names_derived_data_after_the_owning_project() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("DerivedData");
        let workspace = tmp.path().join("code/myapp/ios/Runner.xcworkspace");
        fs::create_dir_all(&workspace).unwrap();
        derived_entry(&root, "Runner-abc", Some(workspace.to_str().unwrap()));

        let targets = derived_data(&root);

        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].label, "myapp");
        assert!(!targets[0].default_selected);
    }

    #[test]
    fn preselects_derived_data_whose_project_is_gone() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("DerivedData");
        derived_entry(
            &root,
            "Runner-abc",
            Some("/gone/myapp/ios/Runner.xcworkspace"),
        );

        let targets = derived_data(&root);

        assert!(targets[0].label.contains("project gone"));
        assert!(targets[0].default_selected);
    }

    #[test]
    fn keeps_derived_data_without_a_readable_plist() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("DerivedData");
        derived_entry(&root, "Runner-abc", None);

        let targets = derived_data(&root);

        assert!(targets[0].label.contains("unknown project"));
        assert!(
            !targets[0].default_selected,
            "never guess when we cannot tell"
        );
    }

    #[test]
    fn labels_shared_caches_separately() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("DerivedData");
        derived_entry(&root, "ModuleCache.noindex", None);

        let targets = derived_data(&root);

        assert!(targets[0].label.contains("shared cache"));
    }

    #[test]
    fn finds_ios_device_support_versions() {
        let tmp = TempDir::new().unwrap();
        let locations = locations_in(tmp.path());
        fs::create_dir_all(locations.ios_device_support.join("17.4 (21E219)")).unwrap();

        let targets = ios_device_support(&locations.ios_device_support);
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].group, DEVICE_SUPPORT_GROUP);
        assert_eq!(targets[0].label, "17.4 (21E219)");
        assert_eq!(targets[0].safety, Safety::Safe);
    }

    #[test]
    fn xcode_archives_require_opt_in_flag() {
        let tmp = TempDir::new().unwrap();
        let locations = locations_in(tmp.path());
        fs::create_dir_all(locations.xcode_archives.join("2024-01-15")).unwrap();

        let locked = xcode_archives(&locations.xcode_archives, false);
        let unlocked = xcode_archives(&locations.xcode_archives, true);

        assert_eq!(locked[0].safety, Safety::OptIn("--include-xcode-archives"));
        assert_eq!(unlocked[0].safety, Safety::Safe);
    }

    #[test]
    fn finds_cocoapods_spec_repos() {
        let tmp = TempDir::new().unwrap();
        let locations = locations_in(tmp.path());
        fs::create_dir_all(locations.cocoapods_repos.join("trunk")).unwrap();

        let targets = cocoapods_repos(&locations.cocoapods_repos);
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].group, COCOAPODS_REPOS_GROUP);
        assert_eq!(targets[0].label, "trunk");
    }

    #[test]
    fn marks_pinned_sdks_as_in_use() {
        let tmp = TempDir::new().unwrap();
        let locations = locations_in(tmp.path());
        for v in ["3.29.2", "3.10.6", "stable"] {
            fs::create_dir_all(locations.fvm_versions.join(v)).unwrap();
        }
        let project = tmp.path().join("code/app");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join(".fvmrc"), r#"{"flutter":"3.29.2"}"#).unwrap();

        let targets = fvm(&locations, &[tmp.path().join("code")]);

        let by_label = |l: &str| {
            targets
                .iter()
                .find(|t| t.label == l)
                .unwrap()
                .safety
                .clone()
        };
        assert_eq!(
            by_label("3.29.2"),
            Safety::InUse("pinned by a project".into())
        );
        assert_eq!(by_label("3.10.6"), Safety::Safe);
    }

    #[test]
    fn treats_the_default_sdk_as_in_use() {
        let tmp = TempDir::new().unwrap();
        let locations = locations_in(tmp.path());
        fs::create_dir_all(locations.fvm_versions.join("stable")).unwrap();
        std::os::unix::fs::symlink(
            locations.fvm_versions.join("stable"),
            &locations.fvm_default,
        )
        .unwrap();

        let targets = fvm(&locations, &[]);

        assert!(
            !targets[0].safety.selectable(),
            "fvm default must be protected"
        );
    }

    #[test]
    fn ignores_stray_files_among_the_sdks() {
        let tmp = TempDir::new().unwrap();
        let locations = locations_in(tmp.path());
        fs::create_dir_all(&locations.fvm_versions).unwrap();
        fs::write(locations.fvm_versions.join("flutter_sdk.zip"), "x").unwrap();

        assert!(fvm(&locations, &[]).is_empty());
    }

    #[test]
    fn removes_sdks_with_fvm_rather_than_deleting_them() {
        let tmp = TempDir::new().unwrap();
        let locations = locations_in(tmp.path());
        fs::create_dir_all(locations.fvm_versions.join("3.0.0")).unwrap();

        let targets = fvm(&locations, &[]);

        assert_eq!(
            targets[0].action,
            Action::FvmRemove {
                version: "3.0.0".into()
            }
        );
    }

    #[test]
    fn explains_what_each_gradle_cache_is() {
        let tmp = TempDir::new().unwrap();
        let caches = tmp.path().join("caches");
        for name in ["modules-2", "8.12"] {
            fs::create_dir_all(caches.join(name)).unwrap();
        }

        let labels: Vec<String> = gradle(&caches).into_iter().map(|t| t.label).collect();

        assert_eq!(
            labels,
            [
                "8.12  (Gradle 8.12 cache)",
                "modules-2  (downloaded dependencies)"
            ]
        );
    }

    #[test]
    fn hides_the_pub_cache_behind_a_flag() {
        let tmp = TempDir::new().unwrap();
        let locations = locations_in(tmp.path());
        fs::create_dir_all(&locations.pub_cache).unwrap();

        let locked = misc(&locations, false);
        let unlocked = misc(&locations, true);

        assert_eq!(locked[0].safety, Safety::OptIn("--include-pub-cache"));
        assert_eq!(unlocked[0].safety, Safety::Safe);
    }

    #[test]
    fn reports_nothing_when_no_cache_exists() {
        let tmp = TempDir::new().unwrap();
        let locations = locations_in(tmp.path());

        assert!(discover(&locations, &[], false, false).is_empty());
    }

    #[test]
    fn all_detected_locations_are_approved_by_guard() {
        let tmp = TempDir::new().unwrap();
        let locations = locations_in(tmp.path());

        fs::create_dir_all(&locations.derived_data).unwrap();
        fs::create_dir_all(&locations.ios_device_support).unwrap();
        fs::create_dir_all(&locations.xcode_archives).unwrap();
        fs::create_dir_all(&locations.simulator_caches).unwrap();
        fs::create_dir_all(&locations.gradle_caches).unwrap();
        fs::create_dir_all(&locations.swiftpm_cache).unwrap();
        fs::create_dir_all(&locations.cocoapods_repos).unwrap();
        fs::create_dir_all(&locations.android_build_cache).unwrap();

        let guard = locations.guard();

        // Containers
        let dd_child = locations.derived_data.join("App-1234");
        fs::create_dir_all(&dd_child).unwrap();
        assert!(guard.check(&dd_child).is_ok());

        let dev_child = locations.ios_device_support.join("17.4");
        fs::create_dir_all(&dev_child).unwrap();
        assert!(guard.check(&dev_child).is_ok());

        let arc_child = locations.xcode_archives.join("2024-01-01");
        fs::create_dir_all(&arc_child).unwrap();
        assert!(guard.check(&arc_child).is_ok());

        let repo_child = locations.cocoapods_repos.join("trunk");
        fs::create_dir_all(&repo_child).unwrap();
        assert!(guard.check(&repo_child).is_ok());

        // Exact paths
        assert!(guard.check(&locations.simulator_caches).is_ok());
        assert!(guard.check(&locations.swiftpm_cache).is_ok());
        assert!(guard.check(&locations.android_build_cache).is_ok());
    }
}
