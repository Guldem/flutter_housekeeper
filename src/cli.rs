use std::path::PathBuf;

use clap::Parser;

/// Find and reclaim the disk space Flutter projects leave behind.
#[derive(Parser, Debug)]
#[command(version, about)]
pub struct Cli {
    /// Root directory to scan for projects.
    #[arg(default_value = ".")]
    pub path: PathBuf,

    /// Also inspect global caches: Xcode, fvm, Gradle, CocoaPods, SwiftPM.
    #[arg(short, long)]
    pub global: bool,

    /// Reclaim everything safe without opening the TUI.
    #[arg(short, long)]
    pub yes: bool,

    /// List what would be reclaimed, then exit.
    #[arg(long)]
    pub dry_run: bool,

    /// List every target instead of a per-group preview.
    #[arg(short, long)]
    pub verbose: bool,

    /// Number of targets to process at once.
    #[arg(short = 'j', long)]
    pub concurrency: Option<usize>,

    /// Directory names to skip. Repeatable.
    #[arg(short, long)]
    pub exclude: Vec<String>,

    /// Allow wiping ~/.pub-cache, forcing a re-download for every project.
    #[arg(long)]
    pub include_pub_cache: bool,

    /// Extra roots searched for .fvmrc when deciding which SDKs are in use.
    #[arg(long)]
    pub root: Vec<String>,

    /// Path to the `flutter` executable.
    #[arg(long, default_value = "flutter")]
    pub flutter_bin: String,
}
