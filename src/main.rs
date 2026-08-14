mod clean;
mod cli;
mod project;
mod scan;
mod tui;

use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc;

use anyhow::{Context, Result, bail};
use clap::Parser;

use clean::{CleanEvent, ProcessRunner};
use cli::Cli;
use project::Project;

fn main() -> ExitCode {
    match run() {
        Ok(failures) if failures > 0 => ExitCode::FAILURE,
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<usize> {
    let cli = Cli::parse();

    let root = cli
        .path
        .canonicalize()
        .with_context(|| format!("cannot read {}", cli.path.display()))?;

    if cli.dry_run {
        return dry_run(&cli, &root);
    }

    ensure_flutter(&cli.flutter_bin)?;

    if cli.yes {
        return clean_headless(&cli, &root);
    }

    let concurrency = cli.concurrency();
    let outcome = tui::App::new(root, cli.exclude, cli.flutter_bin, concurrency).run()?;
    Ok(outcome.failures)
}

/// Fails before entering the TUI, where an error would be hard to read.
fn ensure_flutter(bin: &str) -> Result<()> {
    let found = std::process::Command::new(bin)
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();

    match found {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => bail!("`{bin} --version` exited with {status}"),
        Err(e) => bail!("cannot run `{bin}`: {e}. Use --flutter-bin to point at it."),
    }
}

fn dry_run(cli: &Cli, root: &std::path::Path) -> Result<usize> {
    let (projects, errors) = scan::scan(root, &cli.exclude);
    let dirty: Vec<&Project> = projects.iter().filter(|p| p.dirty).collect();

    for project in &dirty {
        println!("would clean  {}", project.display_path(root));
    }

    println!(
        "\n{} projects, {} would be cleaned",
        projects.len(),
        dirty.len()
    );
    report_scan_errors(&errors);
    Ok(0)
}

fn clean_headless(cli: &Cli, root: &std::path::Path) -> Result<usize> {
    let (projects, errors) = scan::scan(root, &cli.exclude);
    report_scan_errors(&errors);

    let jobs: Vec<(usize, Project)> = projects
        .into_iter()
        .filter(|p| p.dirty)
        .enumerate()
        .collect();

    if jobs.is_empty() {
        println!("Nothing to clean.");
        return Ok(0);
    }

    let labels: Vec<String> = jobs
        .iter()
        .map(|(_, p)| p.display_path(root))
        .collect();
    let total = jobs.len();

    let (tx, rx) = mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            clean::clean_all(
                jobs,
                cli.concurrency(),
                &cli.flutter_bin,
                Arc::new(ProcessRunner),
                tx,
            );
        });

        let mut failures = 0;
        let mut done = 0;
        for event in rx {
            let CleanEvent::Finished(index, result) = event else {
                continue;
            };
            done += 1;
            match result {
                Ok(()) => println!("[{done}/{total}] ✓ {}", labels[index]),
                Err(message) => {
                    failures += 1;
                    println!("[{done}/{total}] ✗ {}: {message}", labels[index]);
                }
            }
        }

        println!("\n{} cleaned, {failures} failed", total - failures);
        Ok(failures)
    })
}

fn report_scan_errors(errors: &[scan::ScanError]) {
    for error in errors {
        eprintln!("skipped {}: {}", error.path.display(), error.message);
    }
}
