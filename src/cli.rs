use std::path::PathBuf;

use clap::Parser;

/// Find Flutter projects and reclaim space by running `flutter clean`.
#[derive(Parser, Debug)]
#[command(version, about)]
pub struct Cli {
    /// Root directory to scan.
    #[arg(default_value = ".")]
    pub path: PathBuf,

    /// Clean every dirty project without opening the TUI.
    #[arg(short, long)]
    pub yes: bool,

    /// List what would be cleaned, then exit.
    #[arg(long)]
    pub dry_run: bool,

    /// Number of projects to clean at once.
    #[arg(short = 'j', long)]
    pub concurrency: Option<usize>,

    /// Directory names to skip. Repeatable.
    #[arg(short, long)]
    pub exclude: Vec<String>,

    /// Path to the `flutter` executable.
    #[arg(long, default_value = "flutter")]
    pub flutter_bin: String,
}

impl Cli {
    pub fn concurrency(&self) -> usize {
        self.concurrency.unwrap_or_else(num_cpus::get).max(1)
    }
}
