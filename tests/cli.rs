use std::fs;
use std::process::Command;
use tempfile::TempDir;

const FLUTTER_PUBSPEC: &str = "name: test_app\ndependencies:\n  flutter:\n    sdk: flutter\n";

#[test]
fn cli_dry_run_executes_and_reports_targets() {
    let tmp = TempDir::new().unwrap();
    let app_dir = tmp.path().join("my_app");
    fs::create_dir_all(app_dir.join("build")).unwrap();
    fs::create_dir_all(app_dir.join(".dart_tool")).unwrap();
    fs::write(app_dir.join("pubspec.yaml"), FLUTTER_PUBSPEC).unwrap();

    let exe = env!("CARGO_BIN_EXE_flutter_housekeeper");
    let output = Command::new(exe)
        .arg("--dry-run")
        .arg(tmp.path())
        .output()
        .expect("failed to execute binary");

    assert!(output.status.success(), "command failed: {:?}", output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("my_app"),
        "expected my_app in stdout: {stdout}"
    );
    assert!(
        stdout.contains("reclaimable"),
        "expected summary in stdout: {stdout}"
    );
}

#[test]
fn cli_clean_dir_reports_already_tidy() {
    let tmp = TempDir::new().unwrap();
    let app_dir = tmp.path().join("clean_app");
    fs::create_dir_all(&app_dir).unwrap();
    fs::write(app_dir.join("pubspec.yaml"), FLUTTER_PUBSPEC).unwrap();

    let exe = env!("CARGO_BIN_EXE_flutter_housekeeper");
    let output = Command::new(exe)
        .arg("--dry-run")
        .arg(tmp.path())
        .output()
        .expect("failed to execute binary");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Nothing to clean. Everything is already tidy."));
}

#[test]
fn cli_json_output_outputs_valid_json() {
    let tmp = TempDir::new().unwrap();
    let app_dir = tmp.path().join("json_app");
    fs::create_dir_all(app_dir.join("build")).unwrap();
    fs::write(app_dir.join("build/artifact.bin"), vec![0u8; 100]).unwrap();
    fs::write(app_dir.join("pubspec.yaml"), FLUTTER_PUBSPEC).unwrap();

    let exe = env!("CARGO_BIN_EXE_flutter_housekeeper");
    let output = Command::new(exe)
        .arg("--json")
        .arg(tmp.path())
        .output()
        .expect("failed to execute binary");

    assert!(output.status.success(), "command failed: {:?}", output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout).expect("invalid json output");
    assert!(json.get("targets").is_some());
    assert!(!json["targets"].as_array().unwrap().is_empty());
}

#[test]
fn cli_min_size_filters_small_targets() {
    let tmp = TempDir::new().unwrap();
    let app_dir = tmp.path().join("small_app");
    fs::create_dir_all(app_dir.join("build")).unwrap();
    fs::write(app_dir.join("build/small.bin"), vec![0u8; 50]).unwrap();
    fs::write(app_dir.join("pubspec.yaml"), FLUTTER_PUBSPEC).unwrap();

    let exe = env!("CARGO_BIN_EXE_flutter_housekeeper");
    let output = Command::new(exe)
        .arg("--dry-run")
        .arg("--min-size")
        .arg("10M")
        .arg(tmp.path())
        .output()
        .expect("failed to execute binary");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Nothing to clean. Everything is already tidy."));
}
