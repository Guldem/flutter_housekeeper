use std::path::Path;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use crate::project::Project;

/// Runs an external command. Injected so tests never spawn a real process.
pub trait Runner: Send + Sync {
    fn run(&self, program: &str, args: &[&str], cwd: &Path) -> Result<(), String>;
}

/// Runs commands with `std::process::Command`.
pub struct ProcessRunner;

impl Runner for ProcessRunner {
    fn run(&self, program: &str, args: &[&str], cwd: &Path) -> Result<(), String> {
        let output = std::process::Command::new(program)
            .args(args)
            .current_dir(cwd)
            .output()
            .map_err(|e| format!("{program}: {e}"))?;

        if output.status.success() {
            return Ok(());
        }

        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if stderr.is_empty() { stdout } else { stderr };

        Err(if detail.is_empty() {
            format!("{program} exited with {}", output.status)
        } else {
            detail
        })
    }
}

/// Progress reported while cleaning. The index identifies the project in the
/// caller's own list.
#[derive(Debug, Clone)]
pub enum CleanEvent {
    Started(usize),
    Finished(usize, Result<(), String>),
}

/// Cleans one project, preferring the fvm-pinned SDK and falling back to the
/// plain `flutter` binary when fvm is unavailable or fails.
pub fn clean_one(project: &Project, flutter_bin: &str, runner: &dyn Runner) -> Result<(), String> {
    if project.uses_fvm {
        match runner.run("fvm", &["flutter", "clean"], &project.path) {
            Ok(()) => return Ok(()),
            Err(fvm_error) => {
                return runner
                    .run(flutter_bin, &["clean"], &project.path)
                    .map_err(|e| format!("fvm failed ({fvm_error}); {flutter_bin} failed ({e})"));
            }
        }
    }

    runner.run(flutter_bin, &["clean"], &project.path)
}

/// Cleans every project across `concurrency` worker threads, reporting progress
/// on `tx`. Blocks until all workers finish.
pub fn clean_all(
    jobs: Vec<(usize, Project)>,
    concurrency: usize,
    flutter_bin: &str,
    runner: Arc<dyn Runner>,
    tx: Sender<CleanEvent>,
) {
    let queue = Arc::new(Mutex::new(jobs.into_iter()));
    let workers = concurrency.max(1);

    std::thread::scope(|scope| {
        for _ in 0..workers {
            let queue = Arc::clone(&queue);
            let runner = Arc::clone(&runner);
            let tx = tx.clone();

            scope.spawn(move || {
                loop {
                    let Some((index, project)) = queue.lock().unwrap().next() else {
                        break;
                    };

                    // A closed receiver means the caller is gone; stop working.
                    if tx.send(CleanEvent::Started(index)).is_err() {
                        break;
                    }

                    let result = clean_one(&project, flutter_bin, runner.as_ref());
                    if tx.send(CleanEvent::Finished(index, result)).is_err() {
                        break;
                    }
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::mpsc;

    #[derive(Default)]
    struct MockRunner {
        /// Program name -> whether it should succeed.
        outcomes: HashMap<String, bool>,
        calls: Mutex<Vec<String>>,
        active: Mutex<usize>,
        peak: Mutex<usize>,
    }

    impl MockRunner {
        fn new(outcomes: &[(&str, bool)]) -> Self {
            Self {
                outcomes: outcomes
                    .iter()
                    .map(|(k, v)| ((*k).to_string(), *v))
                    .collect(),
                ..Default::default()
            }
        }
    }

    impl Runner for MockRunner {
        fn run(&self, program: &str, _args: &[&str], cwd: &Path) -> Result<(), String> {
            {
                let mut active = self.active.lock().unwrap();
                *active += 1;
                let mut peak = self.peak.lock().unwrap();
                *peak = (*peak).max(*active);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            self.calls
                .lock()
                .unwrap()
                .push(format!("{program}@{}", cwd.display()));
            *self.active.lock().unwrap() -= 1;

            match self.outcomes.get(program) {
                Some(true) | None => Ok(()),
                Some(false) => Err(format!("{program} boom")),
            }
        }
    }

    fn project(name: &str, uses_fvm: bool) -> Project {
        Project {
            name: name.to_string(),
            path: PathBuf::from("/tmp").join(name),
            dirty: true,
            uses_fvm,
        }
    }

    fn run_all(projects: Vec<Project>, concurrency: usize, runner: Arc<MockRunner>) -> Vec<CleanEvent> {
        let (tx, rx) = mpsc::channel();
        let jobs = projects.into_iter().enumerate().collect();
        clean_all(jobs, concurrency, "flutter", runner, tx);
        rx.into_iter().collect()
    }

    fn failures(events: &[CleanEvent]) -> Vec<(usize, String)> {
        events
            .iter()
            .filter_map(|e| match e {
                CleanEvent::Finished(i, Err(msg)) => Some((*i, msg.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn reports_start_and_finish_for_every_project() {
        let runner = Arc::new(MockRunner::new(&[]));
        let events = run_all(vec![project("a", false), project("b", false)], 2, runner);

        assert_eq!(events.len(), 4);
        assert!(failures(&events).is_empty());
    }

    #[test]
    fn one_failure_does_not_stop_the_others() {
        let runner = Arc::new(MockRunner::new(&[("flutter", false)]));
        let events = run_all(vec![project("a", false), project("b", false)], 2, runner);

        assert_eq!(failures(&events).len(), 2);
        assert_eq!(events.len(), 4);
    }

    #[test]
    fn falls_back_to_flutter_when_fvm_fails() {
        let runner = Arc::new(MockRunner::new(&[("fvm", false), ("flutter", true)]));

        let result = clean_one(&project("a", true), "flutter", runner.as_ref());

        assert!(result.is_ok());
        let calls = runner.calls.lock().unwrap();
        assert_eq!(calls.len(), 2, "should try fvm then flutter");
    }

    #[test]
    fn does_not_call_flutter_when_fvm_succeeds() {
        let runner = Arc::new(MockRunner::new(&[("fvm", true)]));

        clean_one(&project("a", true), "flutter", runner.as_ref()).unwrap();

        assert_eq!(runner.calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn reports_both_errors_when_fvm_and_flutter_fail() {
        let runner = Arc::new(MockRunner::new(&[("fvm", false), ("flutter", false)]));

        let error = clean_one(&project("a", true), "flutter", runner.as_ref()).unwrap_err();

        assert!(error.contains("fvm boom"), "{error}");
        assert!(error.contains("flutter boom"), "{error}");
    }

    #[test]
    fn never_exceeds_the_concurrency_limit() {
        let runner = Arc::new(MockRunner::new(&[]));
        let projects = (0..8).map(|i| project(&format!("p{i}"), false)).collect();

        run_all(projects, 2, Arc::clone(&runner));

        assert!(*runner.peak.lock().unwrap() <= 2);
    }
}
