# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.3.0] - 2025-02-14

### Added
- Single-walk filesystem discovery (`scan_all_into`) for roughly 2x faster scanning on large project directories.
- `ProjectIndex` for precomputed canonical path lookup and O(1) ancestor resolution.
- New global cache targets:
  - Xcode iOS DeviceSupport versions (`~/Library/Developer/Xcode/iOS DeviceSupport`).
  - Xcode Archives (`~/Library/Developer/Xcode/Archives`, gated behind `--include-xcode-archives`).
  - CoreSimulator caches (`~/Library/Developer/CoreSimulator/Caches`).
  - Unavailable iOS Simulator runtimes cleanup (`xcrun simctl delete unavailable` on macOS).
  - CocoaPods Spec Repositories (`~/.cocoapods/repos`).
  - Android build-cache (`~/.android/build-cache`).
- Opt-in `--trash` flag to move files to system trash instead of permanent deletion.
- Machine-readable `--json` flag for scripting, tooling, and CI automation.
- Size filter `--min-size <SIZE>` (e.g. `100M`, `1.5G`, `500K`) to filter out minor build artifacts.
- `flutter_bin`, `include_xcode_archives`, and `min_size` options in `~/.config/flutter_housekeeper.toml`.
- Concurrency capping for process-spawning actions (`flutter clean`, `fvm`, `pod`, `dart`) to prevent system overload on high-core machines while maintaining full delete concurrency.
- Custom panic hook in TUI to cleanly restore terminal state in case of an unexpected panic.
- Automated Homebrew Tap update workflow in GitHub Actions.
- Dependabot configuration for weekly dependency and GitHub Actions updates.
- End-to-end integration test suites (`tests/discovery.rs` and `tests/cli.rs`).

### Changed
- Replaced `num_cpus` with `std::thread::available_parallelism()` in Rust std.
- Replaced `serde_yml` with pure-Rust `yaml-rust2`.
- Added MSRV `rust-version = "1.85"`.
- Enhanced release profile with binary stripping, LTO, and single codegen unit for smaller binary sizes.
- Hardened CI workflow with `cargo build --release --locked` and `rustsec/audit-check`.

---

## [0.2.0] - 2025-02-14

### Added
- Folder & repository structure hierarchy: targets are now grouped logically by parent project/repo with clear relative subpaths (e.g. `example › build/ + .dart_tool/`, `packages/ui › ios/Pods`).
- Monorepo and nested project discovery: support for packages, example apps, and nested Flutter modules.
- Direct association of orphan build directories (like Gradle/Kotlin multiplatform outputs) with their enclosing project directory.
- GitHub Actions workflows for continuous integration (`ci.yml`) and automated multi-arch release binaries (`release.yml`).
- Homebrew Formula template (`Formula/flutter_housekeeper.rb`) and installation documentation.
- MIT License file.
- Comprehensive `README.md` documentation.

### Changed
- Replaced deprecated `serde_yaml` crate with `serde_yml`.
- Centralized discovery pipeline logic and shared filesystem helpers (`home_dir`, `canon_eq`).
- Optimized CI release workflow to use `macos-latest` for both Apple Silicon and Intel macOS builds.
- Refactored `scan` sorting to use `sort_by_key`.

### Removed
- Removed unused `dirty` and `has_artifacts` logic from `Project`.

---

## [0.1.0] - 2025-02-14

### Added
- Initial release of `flutter_housekeeper`.
- Interactive Ratatui-based TUI for scanning and selecting reclaimable disk targets.
- Headless / automated mode via `--yes` and dry-run preview via `--dry-run`.
- Multi-threaded background sizing with cancellation support.
- Cleanup for Flutter build outputs, CocoaPods, ephemeral directories, and NDK build artifacts.
- Global cache discovery and cleanup: Xcode DerivedData, FVM SDK versions, Gradle caches, CocoaPods, SwiftPM, and Dart pub cache.
- Strict path safety guard preventing symlink escapes and accidental system deletions.
