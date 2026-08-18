use std::path::Path;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use crate::discover::global::home_dir;
use crate::safety::Guard;
use crate::target::{Action, Target};

/// Runs an external command. Injected so tests never spawn a real process.
pub trait Runner: Send + Sync {
    fn run(&self, program: &str, args: &[&str], cwd: &Path) -> Result<(), String>;
}

/// Removes a directory tree. Injected so tests never touch a real filesystem.
pub trait Deleter: Send + Sync {
    fn delete(&self, path: &Path) -> Result<(), String>;
}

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

pub struct FsDeleter;

impl Deleter for FsDeleter {
    fn delete(&self, path: &Path) -> Result<(), String> {
        std::fs::remove_dir_all(path).map_err(|e| e.to_string())
    }
}

pub struct TrashDeleter;

impl Deleter for TrashDeleter {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn delete(&self, path: &Path) -> Result<(), String> {
        trash::delete(path).map_err(|e| e.to_string())
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    fn delete(&self, _path: &Path) -> Result<(), String> {
        Err("trash is only supported on macOS and Windows".into())
    }
}

/// Progress reported while reclaiming. The index identifies the target in the
/// caller's own list.
#[derive(Debug, Clone)]
pub enum Event {
    Started(usize),
    Finished(usize, Result<(), String>),
}

/// Manages concurrency permits for process-heavy actions.
#[derive(Clone)]
struct ProcessPermit(Arc<(Mutex<usize>, std::sync::Condvar)>, usize);

impl ProcessPermit {
    fn new(max: usize) -> Self {
        Self(Arc::new((Mutex::new(0), std::sync::Condvar::new())), max)
    }

    fn acquire(&self) -> ProcessGuard {
        let (lock, cvar) = &*self.0;
        let mut active = lock.lock().unwrap();
        while *active >= self.1 {
            active = cvar.wait(active).unwrap();
        }
        *active += 1;
        ProcessGuard(Arc::clone(&self.0))
    }
}

struct ProcessGuard(Arc<(Mutex<usize>, std::sync::Condvar)>);

impl Drop for ProcessGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.0;
        let mut active = lock.lock().unwrap();
        *active -= 1;
        cvar.notify_one();
    }
}

/// Everything the executor needs, kept together so it can cross thread
/// boundaries as one value.
pub struct Executor {
    pub runner: Arc<dyn Runner>,
    pub deleter: Arc<dyn Deleter>,
    pub guard: Guard,
    pub flutter_bin: String,
}

impl Executor {
    /// Reclaims one target. Direct deletions are re-checked by the safety gate
    /// here, immediately before removal, never earlier.
    pub fn reclaim(&self, target: &Target) -> Result<(), String> {
        match &target.action {
            Action::FlutterClean { uses_fvm } => self.flutter_clean(&target.path, *uses_fvm),
            Action::FvmRemove { version } => {
                self.runner.run("fvm", &["remove", version], &home_dir())
            }
            Action::Command { program, args, cwd } => {
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                self.runner.run(program, &args, cwd)
            }
            Action::Delete => {
                let checked = self
                    .guard
                    .check(&target.path)
                    .map_err(|refusal| format!("refused: {refusal}"))?;
                self.deleter.delete(&checked)
            }
        }
    }

    fn flutter_clean(&self, dir: &Path, uses_fvm: bool) -> Result<(), String> {
        if uses_fvm {
            match self.runner.run("fvm", &["flutter", "clean"], dir) {
                Ok(()) => return Ok(()),
                Err(fvm_error) => {
                    return self
                        .runner
                        .run(&self.flutter_bin, &["clean"], dir)
                        .map_err(|e| {
                            format!(
                                "fvm failed ({fvm_error}); {} failed ({e})",
                                self.flutter_bin
                            )
                        });
                }
            }
        }

        self.runner.run(&self.flutter_bin, &["clean"], dir)
    }
}

/// Reclaims every target across `concurrency` workers, reporting progress on
/// `tx`. Blocks until all workers finish.
pub fn reclaim_all(
    jobs: Vec<(usize, Target)>,
    concurrency: usize,
    executor: &Executor,
    tx: Sender<Event>,
) {
    let queue = Arc::new(Mutex::new(jobs.into_iter()));
    let process_permit = ProcessPermit::new(concurrency.clamp(1, 4));

    std::thread::scope(|scope| {
        for _ in 0..concurrency.max(1) {
            let queue = Arc::clone(&queue);
            let tx = tx.clone();
            let process_permit = process_permit.clone();

            scope.spawn(move || {
                loop {
                    let Some((index, target)) = queue.lock().unwrap().next() else {
                        break;
                    };

                    // A closed receiver means the caller is gone; stop working.
                    if tx.send(Event::Started(index)).is_err() {
                        break;
                    }

                    let result = match &target.action {
                        Action::FlutterClean { .. }
                        | Action::FvmRemove { .. }
                        | Action::Command { .. } => {
                            let _permit = process_permit.acquire();
                            executor.reclaim(&target)
                        }
                        Action::Delete => executor.reclaim(&target),
                    };

                    if tx.send(Event::Finished(index, result)).is_err() {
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

    use crate::target::{Scope, Target};

    #[derive(Default)]
    struct MockRunner {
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
        fn run(&self, program: &str, args: &[&str], _cwd: &Path) -> Result<(), String> {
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
                .push(format!("{program} {}", args.join(" ")));
            *self.active.lock().unwrap() -= 1;

            match self.outcomes.get(program) {
                Some(false) => Err(format!("{program} boom")),
                _ => Ok(()),
            }
        }
    }

    #[derive(Default)]
    struct MockDeleter {
        deleted: Mutex<Vec<PathBuf>>,
    }

    impl Deleter for MockDeleter {
        fn delete(&self, path: &Path) -> Result<(), String> {
            self.deleted.lock().unwrap().push(path.to_path_buf());
            Ok(())
        }
    }

    struct Harness {
        runner: Arc<MockRunner>,
        deleter: Arc<MockDeleter>,
        executor: Executor,
    }

    fn harness(outcomes: &[(&str, bool)], guard: Guard) -> Harness {
        let runner = Arc::new(MockRunner::new(outcomes));
        let deleter = Arc::new(MockDeleter::default());
        Harness {
            executor: Executor {
                runner: Arc::clone(&runner) as Arc<dyn Runner>,
                deleter: Arc::clone(&deleter) as Arc<dyn Deleter>,
                guard,
                flutter_bin: "flutter".into(),
            },
            runner,
            deleter,
        }
    }

    fn target(action: Action, path: PathBuf) -> Target {
        Target::new("g", "l", path, action, Scope::Project)
    }

    #[test]
    fn falls_back_to_flutter_when_fvm_fails() {
        let h = harness(&[("fvm", false)], Guard::default());

        let result = h.executor.reclaim(&target(
            Action::FlutterClean { uses_fvm: true },
            PathBuf::from("/tmp/app"),
        ));

        assert!(result.is_ok());
        assert_eq!(h.runner.calls.lock().unwrap().len(), 2);
    }

    #[test]
    fn does_not_call_flutter_when_fvm_succeeds() {
        let h = harness(&[], Guard::default());

        h.executor
            .reclaim(&target(
                Action::FlutterClean { uses_fvm: true },
                PathBuf::from("/tmp/app"),
            ))
            .unwrap();

        assert_eq!(*h.runner.calls.lock().unwrap(), ["fvm flutter clean"]);
    }

    #[test]
    fn reports_both_errors_when_fvm_and_flutter_fail() {
        let h = harness(&[("fvm", false), ("flutter", false)], Guard::default());

        let error = h
            .executor
            .reclaim(&target(
                Action::FlutterClean { uses_fvm: true },
                PathBuf::from("/tmp/app"),
            ))
            .unwrap_err();

        assert!(
            error.contains("fvm boom") && error.contains("flutter boom"),
            "{error}"
        );
    }

    #[test]
    fn removes_sdks_through_fvm() {
        let h = harness(&[], Guard::default());

        h.executor
            .reclaim(&target(
                Action::FvmRemove {
                    version: "3.0.0".into(),
                },
                PathBuf::from("/fvm/versions/3.0.0"),
            ))
            .unwrap();

        assert_eq!(*h.runner.calls.lock().unwrap(), ["fvm remove 3.0.0"]);
        assert!(
            h.deleter.deleted.lock().unwrap().is_empty(),
            "never delete an SDK directly"
        );
    }

    #[test]
    fn deletes_only_what_the_guard_permits() {
        let tmp = tempfile::TempDir::new().unwrap();
        let build = tmp.path().join("app/build");
        std::fs::create_dir_all(&build).unwrap();
        let h = harness(&[], Guard::default().with_scan_root(tmp.path()));

        h.executor.reclaim(&target(Action::Delete, build)).unwrap();

        assert_eq!(h.deleter.deleted.lock().unwrap().len(), 1);
    }

    #[test]
    fn refuses_a_deletion_the_guard_rejects() {
        let tmp = tempfile::TempDir::new().unwrap();
        let src = tmp.path().join("app/src");
        std::fs::create_dir_all(&src).unwrap();
        let h = harness(&[], Guard::default().with_scan_root(tmp.path()));

        let error = h
            .executor
            .reclaim(&target(Action::Delete, src))
            .unwrap_err();

        assert!(error.starts_with("refused:"), "{error}");
        assert!(
            h.deleter.deleted.lock().unwrap().is_empty(),
            "nothing may be deleted"
        );
    }

    #[test]
    fn one_failure_does_not_stop_the_others() {
        let h = harness(&[("flutter", false)], Guard::default());
        let jobs = vec![
            (
                0,
                target(Action::FlutterClean { uses_fvm: false }, "/a".into()),
            ),
            (
                1,
                target(Action::FlutterClean { uses_fvm: false }, "/b".into()),
            ),
        ];

        let (tx, rx) = mpsc::channel();
        reclaim_all(jobs, 2, &h.executor, tx);
        let events: Vec<Event> = rx.into_iter().collect();

        assert_eq!(events.len(), 4);
    }

    #[test]
    fn never_exceeds_the_concurrency_limit() {
        let h = harness(&[], Guard::default());
        let jobs = (0..8)
            .map(|i| {
                (
                    i,
                    target(
                        Action::FlutterClean { uses_fvm: false },
                        format!("/p{i}").into(),
                    ),
                )
            })
            .collect();

        let (tx, rx) = mpsc::channel();
        reclaim_all(jobs, 2, &h.executor, tx);
        let _: Vec<Event> = rx.into_iter().collect();

        assert!(*h.runner.peak.lock().unwrap() <= 2);
    }
}
