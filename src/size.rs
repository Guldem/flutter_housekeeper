use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use walkdir::WalkDir;

/// The measured size of one target.
#[derive(Debug, Clone, Copy)]
pub struct SizeEvent {
    pub index: usize,
    pub bytes: Option<u64>,
}

/// Lets the UI abandon in-flight measurements when the user quits.
#[derive(Debug, Default)]
pub struct Cancel(AtomicBool);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    fn cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Measures every job on a small thread pool, reporting each result as it
/// lands. Disk walking is IO-bound, so a few threads is plenty.
pub fn measure_all(
    jobs: Vec<(usize, Vec<PathBuf>)>,
    threads: usize,
    cancel: Arc<Cancel>,
    tx: Sender<SizeEvent>,
) {
    let queue = Arc::new(Mutex::new(jobs.into_iter()));

    std::thread::scope(|scope| {
        for _ in 0..threads.clamp(1, 8) {
            let queue = Arc::clone(&queue);
            let cancel = Arc::clone(&cancel);
            let tx = tx.clone();

            scope.spawn(move || {
                loop {
                    if cancel.cancelled() {
                        break;
                    }
                    let Some((index, paths)) = queue.lock().unwrap().next() else {
                        break;
                    };

                    let bytes = measure(&paths, &cancel);
                    if tx.send(SizeEvent { index, bytes }).is_err() {
                        break;
                    }
                }
            });
        }
    });
}

/// Sums the bytes actually occupied by every file below `paths`. Symlinks are
/// counted as their own size, never followed, so nothing is counted twice.
fn measure(paths: &[PathBuf], cancel: &Cancel) -> Option<u64> {
    let mut total = 0u64;
    let mut saw_anything = false;

    for path in paths {
        for entry in WalkDir::new(path).follow_links(false) {
            if cancel.cancelled() {
                return None;
            }
            let Ok(entry) = entry else { continue };
            saw_anything = true;
            if let Ok(meta) = entry.metadata()
                && meta.is_file()
            {
                total = total.saturating_add(meta.len());
            }
        }
    }

    saw_anything.then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::mpsc;
    use tempfile::TempDir;

    #[test]
    fn sums_files_recursively() {
        let tmp = TempDir::new().unwrap();
        fs::create_dir_all(tmp.path().join("a/b")).unwrap();
        fs::write(tmp.path().join("a/one"), vec![0u8; 100]).unwrap();
        fs::write(tmp.path().join("a/b/two"), vec![0u8; 50]).unwrap();

        let bytes = measure(&[tmp.path().join("a")], &Cancel::default());

        assert_eq!(bytes, Some(150));
    }

    #[test]
    fn sums_several_paths_into_one_number() {
        let tmp = TempDir::new().unwrap();
        for (dir, len) in [("build", 10), (".dart_tool", 20)] {
            fs::create_dir(tmp.path().join(dir)).unwrap();
            fs::write(tmp.path().join(dir).join("f"), vec![0u8; len]).unwrap();
        }

        let bytes = measure(
            &[tmp.path().join("build"), tmp.path().join(".dart_tool")],
            &Cancel::default(),
        );

        assert_eq!(bytes, Some(30));
    }

    #[test]
    fn reports_nothing_for_a_missing_path() {
        let tmp = TempDir::new().unwrap();
        assert_eq!(
            measure(&[tmp.path().join("gone")], &Cancel::default()),
            None
        );
    }

    #[test]
    fn does_not_follow_symlinks_out_of_the_tree() {
        let tmp = TempDir::new().unwrap();
        let outside = tmp.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("big"), vec![0u8; 5000]).unwrap();

        let inside = tmp.path().join("inside");
        fs::create_dir(&inside).unwrap();
        std::os::unix::fs::symlink(&outside, inside.join("link")).unwrap();

        let bytes = measure(&[inside], &Cancel::default()).unwrap();

        assert!(bytes < 5000, "symlinked content must not be counted");
    }

    #[test]
    fn stops_early_when_cancelled() {
        let tmp = TempDir::new().unwrap();
        fs::write(tmp.path().join("f"), vec![0u8; 10]).unwrap();
        let cancel = Cancel::default();
        cancel.cancel();

        assert_eq!(measure(&[tmp.path().to_path_buf()], &cancel), None);
    }

    #[test]
    fn reports_one_event_per_job() {
        let tmp = TempDir::new().unwrap();
        for name in ["a", "b", "c"] {
            fs::create_dir(tmp.path().join(name)).unwrap();
            fs::write(tmp.path().join(name).join("f"), vec![0u8; 7]).unwrap();
        }
        let jobs = ["a", "b", "c"]
            .iter()
            .enumerate()
            .map(|(i, n)| (i, vec![tmp.path().join(n)]))
            .collect();

        let (tx, rx) = mpsc::channel();
        measure_all(jobs, 2, Arc::new(Cancel::default()), tx);
        let mut events: Vec<SizeEvent> = rx.into_iter().collect();
        events.sort_by_key(|e| e.index);

        assert_eq!(events.len(), 3);
        assert!(events.iter().all(|e| e.bytes == Some(7)));
    }
}
