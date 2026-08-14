mod cli;
mod config;
mod discover;
mod execute;
mod project;
mod safety;
mod size;
mod target;
mod tui;

use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc;

use anyhow::{Context, Result, bail};
use clap::Parser;

use cli::Cli;
use config::Config;
use discover::global::Locations;
use execute::{Event, Executor, FsDeleter, ProcessRunner};
use target::{Safety, SizeState, Target, human_bytes};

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

    let scan_root = cli
        .path
        .canonicalize()
        .with_context(|| format!("cannot read {}", cli.path.display()))?;

    let file = config::load_file().map_err(anyhow::Error::msg)?;
    let mut configured_roots = file.roots.clone();
    configured_roots.extend(cli.root.clone());
    let (usage_roots, usage_roots_guessed) =
        config::resolve_usage_roots(&configured_roots, &scan_root);

    let mut exclude = file.exclude.clone();
    exclude.extend(cli.exclude.clone());

    let config = Config {
        scan_root,
        usage_roots,
        usage_roots_guessed: usage_roots_guessed && cli.global,
        exclude,
        concurrency: cli
            .concurrency
            .or(file.concurrency)
            .unwrap_or_else(num_cpus::get)
            .max(1),
        include_pub_cache: cli.include_pub_cache || file.include_pub_cache.unwrap_or(false),
    };

    let locations = Locations::detect();
    let guard = locations.guard().with_scan_root(&config.scan_root);

    if cli.dry_run {
        return dry_run(&config, cli.global, &locations, cli.verbose);
    }

    ensure_flutter(&cli.flutter_bin)?;

    let executor = Executor {
        runner: Arc::new(ProcessRunner),
        deleter: Arc::new(FsDeleter),
        guard,
        flutter_bin: cli.flutter_bin.clone(),
    };

    if cli.yes {
        return headless(&config, cli.global, &locations, &executor);
    }

    let outcome = tui::App::new(config, executor, cli.global).run()?;
    if outcome.reclaimed > 0 {
        println!("Reclaimed {}.", human_bytes(outcome.reclaimed));
    }
    Ok(outcome.failures)
}

/// Fails before entering the TUI, where an error would be hard to read.
fn ensure_flutter(bin: &str) -> Result<()> {
    let status = std::process::Command::new(bin)
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();

    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => bail!("`{bin} --version` exited with {status}"),
        Err(e) => bail!("cannot run `{bin}`: {e}. Use --flutter-bin to point at it."),
    }
}

/// Collects every target for the current configuration.
fn collect(config: &Config, global: bool, locations: &Locations) -> (Vec<Target>, Vec<String>) {
    let (projects, scan_errors) = discover::scan(&config.scan_root, &config.exclude);

    let mut targets: Vec<Target> = projects
        .iter()
        .flat_map(|p| discover::artifacts::for_project(p, &config.scan_root, &projects))
        .collect();

    targets.extend(discover::artifacts::orphans(
        &config.scan_root,
        &projects,
        &config.exclude,
    ));

    if global {
        targets.extend(discover::global::discover(
            locations,
            &config.usage_roots,
            config.include_pub_cache,
        ));
    }

    let errors = scan_errors
        .into_iter()
        .map(|e| format!("{}: {}", e.path.display(), e.message))
        .collect();

    (targets, errors)
}

/// Measures targets in place, so sizes can be printed outside the TUI.
fn measure(targets: &mut [Target]) {
    let jobs = targets
        .iter()
        .enumerate()
        .map(|(i, t)| (i, t.size_paths.clone()))
        .collect();

    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(size::Cancel::default());
    std::thread::scope(|scope| {
        scope.spawn(|| size::measure_all(jobs, 6, cancel, tx));

        for event in rx {
            targets[event.index].size = match event.bytes {
                Some(bytes) => SizeState::Known(bytes),
                None => SizeState::Failed,
            };
        }
    });
}

/// Rows printed per group before the rest are summarised.
const PREVIEW_ROWS: usize = 8;

fn dry_run(config: &Config, global: bool, locations: &Locations, verbose: bool) -> Result<usize> {
    let (mut targets, errors) = collect(config, global, locations);
    measure(&mut targets);
    report(&errors);

    if targets.is_empty() {
        println!("Nothing to clean. Everything is already tidy.");
        return Ok(0);
    }

    let mut reclaimable = 0u64;
    let mut kept = 0usize;

    for group in group_order(&targets) {
        let mut indices: Vec<usize> = (0..targets.len())
            .filter(|&i| targets[i].group == group)
            .collect();
        // Biggest first, so the interesting rows survive the preview cut.
        indices.sort_by_key(|&i| std::cmp::Reverse(targets[i].size.bytes()));

        let group_bytes: u64 = indices.iter().map(|&i| targets[i].size.bytes()).sum();
        println!("\n{group}  —  {}", human_bytes(group_bytes));

        let shown = if verbose { indices.len() } else { PREVIEW_ROWS };

        for (rank, &i) in indices.iter().enumerate() {
            let target = &targets[i];
            let note = match &target.safety {
                Safety::Safe => {
                    reclaimable += target.size.bytes();
                    String::new()
                }
                Safety::InUse(reason) => {
                    kept += 1;
                    format!("  — kept, {reason}")
                }
                Safety::OptIn(flag) => {
                    kept += 1;
                    format!("  — kept, needs {flag}")
                }
            };

            if rank < shown {
                println!(
                    "  {:>8}  {}{note}",
                    human_bytes(target.size.bytes()),
                    target.label
                );
            }
        }

        if indices.len() > shown {
            let rest: u64 = indices[shown..]
                .iter()
                .map(|&i| targets[i].size.bytes())
                .sum();
            println!(
                "  {:>8}  … and {} more (use -v to list)",
                human_bytes(rest),
                indices.len() - shown
            );
        }
    }

    println!(
        "\n{} reclaimable across {} targets, {kept} kept for safety",
        human_bytes(reclaimable),
        targets.len() - kept
    );
    Ok(0)
}

/// Group names in the order their targets were discovered.
fn group_order(targets: &[Target]) -> Vec<String> {
    let mut seen = Vec::new();
    for target in targets {
        if !seen.contains(&target.group) {
            seen.push(target.group.clone());
        }
    }
    seen
}

fn headless(
    config: &Config,
    global: bool,
    locations: &Locations,
    executor: &Executor,
) -> Result<usize> {
    let (mut targets, errors) = collect(config, global, locations);
    report(&errors);

    targets.retain(|t| t.safety == Safety::Safe);
    if targets.is_empty() {
        println!("Nothing to clean. Everything is already tidy.");
        return Ok(0);
    }

    measure(&mut targets);

    let labels: Vec<String> = targets
        .iter()
        .map(|t| format!("{} · {}", t.group, t.label))
        .collect();
    let sizes: Vec<u64> = targets.iter().map(|t| t.size.bytes()).collect();
    let total = targets.len();
    let jobs: Vec<(usize, Target)> = targets.into_iter().enumerate().collect();

    let (tx, rx) = mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(|| execute::reclaim_all(jobs, config.concurrency, executor, tx));

        let mut failures = 0;
        let mut done = 0;
        let mut reclaimed = 0u64;

        for event in rx {
            let Event::Finished(index, result) = event else {
                continue;
            };
            done += 1;
            match result {
                Ok(()) => {
                    reclaimed += sizes[index];
                    println!(
                        "[{done}/{total}] ✓ {}  {}",
                        labels[index],
                        human_bytes(sizes[index])
                    );
                }
                Err(message) => {
                    failures += 1;
                    println!("[{done}/{total}] ✗ {}: {message}", labels[index]);
                }
            }
        }

        println!("\nReclaimed {}, {failures} failed", human_bytes(reclaimed));
        Ok(failures)
    })
}

fn report(errors: &[String]) {
    for error in errors {
        eprintln!("skipped {error}");
    }
}
