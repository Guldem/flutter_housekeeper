# flutter_housekeeper

[![CI](https://github.com/Guldem/flutter_housekeeper/actions/workflows/ci.yml/badge.svg)](https://github.com/Guldem/flutter_housekeeper/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Guldem/flutter_housekeeper)](https://github.com/Guldem/flutter_housekeeper/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)

A fast terminal tool and interactive TUI (built in Rust) to find and reclaim the disk space Flutter projects and mobile development caches leave behind.

---

## Overview

Flutter and mobile development environments generate substantial amounts of build artifacts and cache data over time across various locations. A regular `flutter clean` only touches `build/` and `.dart_tool/`, leaving behind gigabytes of Pods, ephemeral build files, NDK build outputs, Gradle caches, orphaned build folders, Xcode DerivedData, and unused Flutter SDKs.

**`flutter_housekeeper`** scans your projects and global caches, calculates disk usage in the background, and gives you a safety-guarded interactive interface (or automated CLI) to reclaim disk space.

---

## Features

- **Repository & Folder Structure Orientation**:
  - Groups targets logically by parent repository or project root folder.
  - Full support for monorepos, nested packages (`packages/*`), and example apps (`example/`), clearly labeling their relative subpaths (e.g., `packages/ui › build/ + .dart_tool/`).
  - Automatically associates orphan build directories (such as Gradle modules or Kotlin Multiplatform code) with their parent project directory.
- **Project Artifact Discovery**:
  - Automatically identifies Flutter projects and cleans `build/` and `.dart_tool/` via `flutter clean` (or `fvm flutter clean` for FVM-pinned projects).
  - Finds leftovers that `flutter clean` ignores: `ios/Pods`, `macos/Pods`, `ios/.symlinks`, `macos/.symlinks`, ephemeral engine files, `.gradle`, and nested `.cxx` NDK build directories.
- **Orphaned Build Artifacts**:
  - Discovers stray `build/`, `.gradle/`, `.dart_tool/`, and `.cxx` directories sitting in non-Flutter or deleted projects while safely ignoring virtualenvs, Cargo caches, and git directories.
- **Global Tooling Caches (`-g` / `--global`)**:
  - **Xcode DerivedData**: Inspects workspaces, maps folders back to project names, and highlights/pre-selects artifacts from projects that no longer exist on disk.
  - **Xcode iOS DeviceSupport**: Discovers and cleans symbol files for older iOS versions (`~/Library/Developer/Xcode/iOS DeviceSupport`).
  - **Xcode Archives**: Safely manages archived builds (`~/Library/Developer/Xcode/Archives`, opt-in via `--include-xcode-archives`).
  - **CoreSimulator & Simulator Runtimes**: Cleans CoreSimulator caches and deletes unavailable simulator runtimes (`xcrun simctl delete unavailable`).
  - **Flutter SDKs (FVM)**: Detects installed FVM SDKs. Automatically locks in-use SDKs (pinned by `.fvmrc` or set as `fvm default`) so you don't accidentally remove active versions.
  - **Gradle Caches**: Identifies `~/.gradle/caches` modules and versioned caches.
  - **CocoaPods & Swift Package Manager**: Cleans CocoaPods caches (`pod cache clean --all`), CocoaPods spec repos (`~/.cocoapods/repos`), and SPM cache directories.
  - **Android Build Cache**: Cleans `~/.android/build-cache`.
  - **Dart Pub Cache**: Optional cleanup for `~/.pub-cache` with `--include-pub-cache`.
- **Flexible Cleaning Options**:
  - **Trash Integration (`--trash`)**: Move files to macOS/Windows system trash instead of immediate permanent deletion.
  - **JSON Output (`--json`)**: Output structured target data in JSON format for scripting and tooling.
  - **Min Size Threshold (`--min-size`)**: Filter targets by minimum size (e.g. `100M`, `1G`, `500K`).
- **Interactive TUI**:
  - Real-time disk usage calculation in the background.
  - Search and filter items instantly.
  - Group folding and bulk selection.
  - Confirmation modals before executing destructive actions.
  - Detailed error popups for inspection if any step fails.
- **Safety First**:
  - Strict path safety guard prevents symlink escapes, restricts deletions to allowlisted directories, and enforces path depth boundaries so system and home directories can never be deleted.

---

## Installation

### Homebrew (macOS & Linux)

You can install `flutter_housekeeper` via Homebrew using the custom tap:

```bash
brew tap Guldem/tap
brew install flutter_housekeeper
```

Or install directly from the Formula in this repository:

```bash
brew install Formula/flutter_housekeeper.rb
```

### Pre-built Binaries (GitHub Releases)

Download pre-compiled standalone binaries for macOS (Apple Silicon & Intel) and Linux from the [Releases page](https://github.com/Guldem/flutter_housekeeper/releases).

```bash
# Example for macOS Apple Silicon (ARM64)
curl -LO https://github.com/Guldem/flutter_housekeeper/releases/latest/download/flutter_housekeeper-aarch64-apple-darwin.tar.gz
tar -xzf flutter_housekeeper-aarch64-apple-darwin.tar.gz
sudo mv flutter_housekeeper /usr/local/bin/
```

### Via Cargo / Building from Source

```bash
# Direct install from git repository
cargo install --git https://github.com/Guldem/flutter_housekeeper.git

# Or build locally from clone
git clone https://github.com/Guldem/flutter_housekeeper.git
cd flutter_housekeeper
cargo install --path .
```

---

## Usage

### Interactive TUI

Scan the current directory:
```bash
flutter_housekeeper
```

Scan a specific projects folder and include global caches:
```bash
flutter_housekeeper ~/Projects --global
```

### Headless & Non-Interactive

Preview what would be reclaimed without deleting anything:
```bash
flutter_housekeeper --dry-run
flutter_housekeeper --dry-run --verbose --global
```

Reclaim all safe targets automatically without opening the TUI:
```bash
flutter_housekeeper ~/Projects --yes --global
```

---

## CLI Options

```text
Usage: flutter_housekeeper [OPTIONS] [PATH]

Arguments:
  [PATH]  Root directory to scan for projects [default: .]

Options:
  -g, --global                     Also inspect global caches: Xcode, FVM, Gradle, CocoaPods, SwiftPM
  -y, --yes                        Reclaim everything safe without opening the TUI
      --dry-run                    List what would be reclaimed, then exit
      --json                       Output targets in JSON format
      --trash                      Move deleted targets to system trash instead of permanent deletion
  -v, --verbose                    List every target instead of a per-group preview in dry-run
      --min-size <SIZE>            Minimum target size to include (e.g. 100M, 1.5G, 500K)
  -j, --concurrency <N>            Number of targets to process at once [default: available parallelism]
  -e, --exclude <DIR>              Directory names to skip (can be repeated)
      --include-pub-cache          Allow wiping ~/.pub-cache (forces a re-download for every project)
      --include-xcode-archives     Allow deleting Xcode Archives (~/Library/Developer/Xcode/Archives)
      --root <DIR>                 Extra roots searched for .fvmrc when deciding which SDKs are in use
      --flutter-bin <PATH>         Path to the `flutter` executable [default: flutter]
  -h, --help                       Print help
  -V, --version                    Print version
```

---

## TUI Keybindings

| Key | Action |
| --- | --- |
| `↑` / `k`, `↓` / `j` | Move cursor up / down |
| `Space` | Toggle selection for the current target or group |
| `←` / `→` | Collapse / expand current group |
| `a` | Select all visible targets |
| `n` | Deselect all visible targets |
| `/` | Enter filter / search mode (`Enter` to finish, `Esc` to clear) |
| `Enter` | Proceed to confirmation modal (in selection mode) / View error details (in done mode) |
| `y` | Confirm and start cleanup (in confirmation modal) |
| `q` / `Esc` | Quit the application |

---

## Supported Platforms

| Platform | Project Artifacts | Global Caches | Trash Support |
|---|---|---|---|
| **macOS** (Apple Silicon & Intel) | Full support | Full support (Xcode, Simulator, FVM, Gradle, Pods, SPM, Android) | Yes (`--trash`) |
| **Linux** (x86_64) | Full support | Gradle, FVM, Pub Cache, Android Build Cache | Permanent delete |

---

## Configuration File

You can configure persistent defaults by creating a config file at `~/.config/flutter_housekeeper.toml`:

```toml
# Additional project roots to search for .fvmrc files when checking FVM SDK usage
roots = ["~/Projects", "~/Work"]

# Directory names to skip when scanning
exclude = ["archive", "third_party", "vendor"]

# Maximum concurrent cleanup jobs
concurrency = 8

# Whether to enable pub-cache deletion
include_pub_cache = false

# Whether to enable Xcode archives deletion
include_xcode_archives = false

# Minimum size threshold for targets (e.g. "50M", "100M", "1G")
min_size = "10M"

# Path to custom flutter binary
flutter_bin = "flutter"
```

*Note: Command-line arguments always take precedence over configuration file settings.*

---

## Safety Guarantees

- **No Blind Deletions**: Deletions are re-validated by an internal safety guard right before removal.
- **Allowlisted Artifacts Only**: Direct file removals only allow known directories (`build`, `.dart_tool`, `Pods`, `.symlinks`, `.gradle`, `.cxx`, `ephemeral`).
- **Symlink Protection**: Symlinks are never traversed during deletion.
- **SDK Protection**: FVM SDK versions actively referenced in any `.fvmrc` file (or set as `fvm default`) are marked as `[In Use]` and cannot be selected.
