# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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
