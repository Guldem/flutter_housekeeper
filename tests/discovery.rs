use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

use flutter_housekeeper::config::Config;
use flutter_housekeeper::discover::{self, Locations};

const FLUTTER_PUBSPEC: &str = "name: test_app\ndependencies:\n  flutter:\n    sdk: flutter\n";

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn create_dir(path: &Path) {
    fs::create_dir_all(path).unwrap();
}

struct Fixture {
    dir: TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let root = dir.path();

        // 1. Monorepo with git root
        let monorepo = root.join("monorepo");
        create_dir(&monorepo.join(".git"));

        // Main app in monorepo
        let main_app = monorepo.join("apps/main");
        write_file(&main_app.join("pubspec.yaml"), FLUTTER_PUBSPEC);
        create_dir(&main_app.join("build"));
        create_dir(&main_app.join(".dart_tool"));
        create_dir(&main_app.join("ios/Pods"));

        // Package in monorepo
        let ui_pkg = monorepo.join("packages/ui");
        write_file(&ui_pkg.join("pubspec.yaml"), FLUTTER_PUBSPEC);
        create_dir(&ui_pkg.join("build"));

        // Example in monorepo
        let example = monorepo.join("example");
        write_file(&example.join("pubspec.yaml"), FLUTTER_PUBSPEC);
        create_dir(&example.join("build"));

        // Orphan backend in monorepo
        create_dir(&monorepo.join("backend/build"));

        // 2. Standalone app (no .git)
        let standalone = root.join("standalone_app");
        write_file(&standalone.join("pubspec.yaml"), FLUTTER_PUBSPEC);
        create_dir(&standalone.join("android/app/.cxx"));
        create_dir(&standalone.join("android/.gradle"));

        // 3. Kotlin orphan outside Flutter
        create_dir(&root.join("kotlin_only/build"));

        // 4. Rust target with CACHEDIR.TAG (must be ignored)
        let rust_target = root.join("rust_app/target");
        create_dir(&rust_target.join("debug/build"));
        write_file(
            &rust_target.join("CACHEDIR.TAG"),
            "Signature: 8a477f597d28d172",
        );

        // 5. Virtualenv (must be ignored)
        create_dir(&root.join("tool/.venv/lib/site-packages/build"));

        // 6. Archive (will be excluded)
        create_dir(&root.join("archive/old/build"));

        Self { dir }
    }

    fn path(&self) -> PathBuf {
        self.dir.path().to_path_buf()
    }
}

#[test]
fn discovery_finds_all_targets_with_correct_hierarchy() {
    let fixture = Fixture::new();
    let root = fixture.path();

    let config = Config {
        scan_root: root.clone(),
        usage_roots: vec![root.clone()],
        usage_roots_guessed: false,
        exclude: vec!["archive".to_string()],
        concurrency: 4,
        include_pub_cache: false,
        include_xcode_archives: false,
        min_size: None,
    };

    let locations = Locations {
        derived_data: root.join("nonexistent_dd"),
        ios_device_support: root.join("nonexistent_dev"),
        xcode_archives: root.join("nonexistent_archives"),
        simulator_caches: root.join("nonexistent_sim"),
        fvm_versions: root.join("nonexistent_fvm"),
        fvm_default: root.join("nonexistent_default"),
        gradle_caches: root.join("nonexistent_gradle"),
        swiftpm_cache: root.join("nonexistent_spm"),
        cocoapods_cache: root.join("nonexistent_cocoapods"),
        cocoapods_repos: root.join("nonexistent_repos"),
        android_build_cache: root.join("nonexistent_android"),
        pub_cache: root.join("nonexistent_pub"),
    };

    let (targets, errors) = discover::collect(&config, false, &locations);
    assert!(errors.is_empty(), "unexpected scan errors: {errors:?}");

    let mut found: Vec<(String, String)> = targets
        .iter()
        .map(|t| (t.group.clone(), t.label.clone()))
        .collect();
    found.sort();

    let mut expected = vec![
        (
            "monorepo".to_string(),
            "apps/main › build/ + .dart_tool/".to_string(),
        ),
        ("monorepo".to_string(), "apps/main › ios/Pods".to_string()),
        (
            "monorepo".to_string(),
            "packages/ui › build/ + .dart_tool/".to_string(),
        ),
        (
            "monorepo".to_string(),
            "example › build/ + .dart_tool/".to_string(),
        ),
        ("monorepo".to_string(), "backend/build".to_string()),
        ("standalone_app".to_string(), "android/app/.cxx".to_string()),
        ("standalone_app".to_string(), "android/.gradle".to_string()),
        ("kotlin_only".to_string(), "build".to_string()),
    ];
    expected.sort();

    assert_eq!(found, expected);
}
