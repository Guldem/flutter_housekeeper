use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc;

use anyhow::{Context, Result, bail};
use clap::Parser;

use flutter_housekeeper::cli::Cli;
use flutter_housekeeper::config::{self, Config};
use flutter_housekeeper::discover::{self, Locations};
use flutter_housekeeper::execute::{self, Event, Executor, FsDeleter, ProcessRunner};
use flutter_housekeeper::size;
use flutter_housekeeper::target::{Safety, SizeState, Target, human_bytes};
use flutter_housekeeper::tui;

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

    let min_size_str = cli.min_size.or(file.min_size);
    let min_size = match min_size_str {
        Some(s) => Some(config::parse_size(&s).map_err(anyhow::Error::msg)?),
        None => None,
    };

    let flutter_bin = cli
        .flutter_bin
        .or(file.flutter_bin)
        .unwrap_or_else(|| "flutter".to_string());

    let config = Config {
        scan_root,
        usage_roots,
        usage_roots_guessed: usage_roots_guessed && cli.global,
        exclude,
        concurrency: cli
            .concurrency
            .or(file.concurrency)
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
            .max(1),
        include_pub_cache: cli.include_pub_cache || file.include_pub_cache.unwrap_or(false),
        include_xcode_archives: cli.include_xcode_archives
            || file.include_xcode_archives.unwrap_or(false),
        min_size,
    };

    let locations = Locations::detect();
    let guard = locations.guard().with_scan_root(&config.scan_root);

    if cli.json {
        return print_json(&config, cli.global, &locations);
    }

    if cli.dry_run {
        return dry_run(&config, cli.global, &locations, cli.verbose);
    }

    ensure_flutter(&flutter_bin)?;

    let deleter: Arc<dyn execute::Deleter> = if cli.trash {
        Arc::new(execute::TrashDeleter)
    } else {
        Arc::new(FsDeleter)
    };

    let executor = Executor {
        runner: Arc::new(ProcessRunner),
        deleter,
        guard,
        flutter_bin,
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

fn print_json(config: &Config, global: bool, locations: &Locations) -> Result<usize> {
    let (mut targets, errors) = discover::collect(config, global, locations);
    measure(&mut targets);
    if let Some(min) = config.min_size {
        targets.retain(|t| t.size.bytes() >= min);
    }
    let json = serde_json::to_string_pretty(&serde_json::json!({
        "targets": targets,
        "errors": errors,
    }))?;
    println!("{json}");
    Ok(0)
}

const PREVIEW_ROWS: usize = 8;

fn dry_run(config: &Config, global: bool, locations: &Locations, verbose: bool) -> Result<usize> {
    let (mut targets, errors) = discover::collect(config, global, locations);
    measure(&mut targets);
    report(&errors);

    if let Some(min) = config.min_size {
        targets.retain(|t| t.size.bytes() >= min);
    }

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
    let (mut targets, errors) = discover::collect(config, global, locations);
    report(&errors);

    targets.retain(|t| t.safety == Safety::Safe);
    if targets.is_empty() {
        println!("Nothing to clean. Everything is already tidy.");
        return Ok(0);
    }

    measure(&mut targets);

    if let Some(min) = config.min_size {
        targets.retain(|t| t.size.bytes() >= min);
    }

    if targets.is_empty() {
        println!("Nothing to clean. Everything is already tidy.");
        return Ok(0);
    }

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
