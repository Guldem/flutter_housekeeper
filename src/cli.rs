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

    /// Output targets in JSON format.
    #[arg(long)]
    pub json: bool,

    /// Move deleted targets to the system trash instead of permanent deletion.
    #[arg(long)]
    pub trash: bool,

    /// List every target instead of a per-group preview.
    #[arg(short, long)]
    pub verbose: bool,

    /// Minimum target size to include (e.g. 100M, 1G, 500K).
    #[arg(long)]
    pub min_size: Option<String>,

    /// Number of targets to process at once.
    #[arg(short = 'j', long)]
    pub concurrency: Option<usize>,

    /// Directory names to skip. Repeatable.
    #[arg(short, long)]
    pub exclude: Vec<String>,

    /// Allow wiping ~/.pub-cache, forcing a re-download for every project.
    #[arg(long)]
    pub include_pub_cache: bool,

    /// Allow deleting Xcode Archives (~/Library/Developer/Xcode/Archives).
    #[arg(long)]
    pub include_xcode_archives: bool,

    /// Extra roots searched for .fvmrc when deciding which SDKs are in use.
    #[arg(long)]
    pub root: Vec<String>,

    /// Path to the `flutter` executable.
    #[arg(long)]
    pub flutter_bin: Option<String>,
}
