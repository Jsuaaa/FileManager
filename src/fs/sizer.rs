//! Recursive size of directories, computed in the background.
//!
//! The parallelism is between jobs, not inside one: a small pool of threads
//! (four, `config::SIZE_WORKERS`) computes different directories at the same
//! time, and each thread walks its own one sequentially with [`dir_size`].
//! That way `dir_size` is a pure, testable function, and the external disk is
//! not flooded with random I/O.
//!
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Instant, SystemTime};

use crossbeam_channel::{Receiver, Sender, unbounded};

use crate::event::AppEvent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeState {
    Pending,
    Computing(u64),
    Done { bytes: u64, approx: bool },
    Partial(u64),
    // A failed computation with no usable partial result. `format.rs` already
    // knows how to paint it ("—"), but nobody builds it today: `dir_size`
    // degrades to `Done { approx: true }` instead of giving up.
    Failed,
}

impl SizeState {
    /// Only `Done`.
    pub fn bytes(self) -> Option<u64> {
        match self {
            SizeState::Done { bytes, .. } => Some(bytes),
            _ => None,
        }
    }
}

struct Job {
    path: PathBuf,
    generation: u64,
}

struct CacheEntry {
    state: SizeState,
    mtime: Option<SystemTime>,
}

pub struct SizeService {
    tx_job: Sender<Job>,
    cache: Arc<Mutex<HashMap<PathBuf, CacheEntry>>>,
    queued: Arc<Mutex<HashSet<PathBuf>>>,
    generation: Arc<AtomicU64>,
    active: Arc<AtomicUsize>,
}

fn mtime_of(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok().and_then(|m| m.modified().ok())
}

/// Stores `state` in the cache except when doing so would mean losing
/// information: a state with no definitive bytes —`Partial`, `Computing`…— does
/// not replace a `Done` that is still good. Returns whether it did write.
///
/// It is the only thing standing between a lagging worker and the size already
/// computed for a directory. After `bump_generation` the queue is emptied, so
/// the same path can be requested again and finish on another thread while the
/// first one is still walking it; the first one would then wake up, see itself
/// cancelled and leave its partial on top of the good result, and the directory
/// was left showing ">890 MB" until something invalidated it.
///
/// The condition looks at the mtime as well, on purpose: the rule protects what
/// is still valid, not what has gone stale. If the directory changed since it
/// was computed, the progress of its recomputation does have to be visible.
fn store(cache: &Mutex<HashMap<PathBuf, CacheEntry>>, path: &Path, state: SizeState) -> bool {
    let mtime = mtime_of(path);
    let mut cache = cache.lock().unwrap();
    if state.bytes().is_none()
        && let Some(previous) = cache.get(path)
        && previous.state.bytes().is_some()
        && previous.mtime == mtime
    {
        return false;
    }
    cache.insert(path.to_path_buf(), CacheEntry { state, mtime });
    true
}

impl SizeService {
    pub fn new(threads: usize, tx: Sender<AppEvent>) -> SizeService {
        let (tx_job, rx_job): (Sender<Job>, Receiver<Job>) = unbounded();
        let cache = Arc::new(Mutex::new(HashMap::new()));
        let queued = Arc::new(Mutex::new(HashSet::new()));
        let generation = Arc::new(AtomicU64::new(0));
        let active = Arc::new(AtomicUsize::new(0));

        for _ in 0..threads.max(1) {
            let rx_job = rx_job.clone();
            let tx = tx.clone();
            let cache = Arc::clone(&cache);
            let queued = Arc::clone(&queued);
            let generation = Arc::clone(&generation);
            let active = Arc::clone(&active);

            thread::spawn(move || {
                while let Ok(job) = rx_job.recv() {
                    // The job may have gone stale while it waited in the queue.
                    if generation.load(Ordering::Relaxed) != job.generation {
                        queued.lock().unwrap().remove(&job.path);
                        continue;
                    }
                    active.fetch_add(1, Ordering::Relaxed);

                    let cancel = {
                        let generation = Arc::clone(&generation);
                        let mine = job.generation;
                        move || generation.load(Ordering::Relaxed) != mine
                    };

                    let mut last_report = 0u64;
                    let (bytes, approx) = {
                        let tx = tx.clone();
                        let path = job.path.clone();
                        let mut progress = |partial: u64| {
                            if partial != last_report {
                                last_report = partial;
                                let _ = tx.send(AppEvent::Size {
                                    path: path.clone(),
                                    state: SizeState::Computing(partial),
                                });
                            }
                        };
                        dir_size(&job.path, &cancel, &mut progress)
                    };

                    let cancelled = generation.load(Ordering::Relaxed) != job.generation;
                    let state = if cancelled {
                        SizeState::Partial(bytes)
                    } else {
                        SizeState::Done { bytes, approx }
                    };

                    let written = store(&cache, &job.path, state);
                    queued.lock().unwrap().remove(&job.path);
                    active.fetch_sub(1, Ordering::Relaxed);
                    // What is not stored is not announced either: `App` mirrors
                    // in the cache every `AppEvent::Size` it receives, so
                    // sending it would let back in through the back door the
                    // very partial that has just been discarded.
                    if written {
                        let _ = tx.send(AppEvent::Size { path: job.path, state });
                    }
                }
            });
        }

        SizeService { tx_job, cache, queued, generation, active }
    }

    /// Queues only what is needed: whatever is already computed and still valid
    /// is skipped, and whatever is already queued is not duplicated.
    pub fn request(&self, paths: &[PathBuf]) {
        let generation = self.generation.load(Ordering::Relaxed);
        for path in paths {
            {
                let cache = self.cache.lock().unwrap();
                if let Some(entry) = cache.get(path) {
                    let fresh = entry.mtime == mtime_of(path);
                    if fresh && matches!(entry.state, SizeState::Done { .. }) {
                        continue;
                    }
                }
            }
            if !self.queued.lock().unwrap().insert(path.clone()) {
                continue;
            }
            let _ = self.tx_job.send(Job { path: path.clone(), generation });
        }
    }

    /// Invalidates all the work in flight. It is called when changing directory
    /// so that a huge scan does not keep hammering the disk.
    pub fn bump_generation(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.queued.lock().unwrap().clear();
    }

    pub fn get(&self, path: &Path) -> SizeState {
        self.cache
            .lock()
            .unwrap()
            .get(path)
            .map(|e| e.state)
            .unwrap_or(SizeState::Pending)
    }

    /// The workers only cache the final result; the partial progress that
    /// arrives through `AppEvent::Size` is stored here by the application loop.
    /// The same rule as for the workers applies (see [`store`]): a state with no
    /// definitive bytes does not replace a `Done` that is still good.
    pub fn set(&self, path: &Path, state: SizeState) {
        store(&self.cache, path, state);
    }

    /// Called by `R` (refresh) and, after moving/deleting/copying, by the file
    /// operations (task 14), so that the size of the affected directories is
    /// recomputed instead of staying at a stale value.
    pub fn invalidate(&self, path: &Path) {
        let mut cache = self.cache.lock().unwrap();
        cache.remove(path);
        // The size of the ancestors is no longer valid if a descendant changed.
        let mut cursor = path.parent();
        while let Some(p) = cursor {
            cache.remove(p);
            cursor = p.parent();
        }
    }

    /// No caller yet: the status bar (task 11) will read it to show how many
    /// computations are still in flight.
    pub fn active_jobs(&self) -> usize {
        self.active.load(Ordering::Relaxed)
    }
}

/// Walks `root` adding up the logical size of the files.
/// Returns `(bytes, approx)`; `approx` is true if something was unreadable.
/// Checks `cancel()` periodically and aborts, returning what it has added up.
pub fn dir_size(
    root: &Path,
    cancel: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(u64),
) -> (u64, bool) {
    let mut total = 0u64;
    let mut approx = false;
    let mut stack = vec![root.to_path_buf()];
    let mut counter = 0usize;
    let mut last = Instant::now();

    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            // No read permission: it is skipped and the total is marked.
            approx = true;
            continue;
        };

        for e in rd {
            let Ok(e) = e else {
                approx = true;
                continue;
            };
            // DirEntry::metadata does not follow links: no cycles that way.
            let Ok(md) = e.metadata() else {
                approx = true;
                continue;
            };
            if md.file_type().is_symlink() {
                continue;
            }
            if md.is_dir() {
                stack.push(e.path());
            } else {
                total += md.len();
            }

            counter += 1;
            if counter.is_multiple_of(512) {
                if cancel() {
                    return (total, approx);
                }
                if last.elapsed().as_millis() >= 100 {
                    progress(total);
                    last = Instant::now();
                }
            }
        }
    }

    progress(total);
    (total, approx)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use tempfile::TempDir;
    use super::*;

    fn tree() -> TempDir {
        let d = TempDir::new().unwrap();
        fs::create_dir_all(d.path().join("a/b")).unwrap();
        fs::write(d.path().join("root.bin"), vec![0u8; 1000]).unwrap();
        fs::write(d.path().join("a/one.bin"), vec![0u8; 2000]).unwrap();
        fs::write(d.path().join("a/b/two.bin"), vec![0u8; 3000]).unwrap();
        d
    }

    #[test]
    fn adds_up_the_whole_tree() {
        let d = tree();
        let (bytes, approx) = dir_size(d.path(), &|| false, &mut |_| {});
        assert_eq!(bytes, 6000);
        assert!(!approx);
    }

    #[test]
    fn does_not_follow_symlinks_and_avoids_cycles() {
        let d = tree();
        // A link to the directory itself would hang a walk that followed it.
        std::os::unix::fs::symlink(d.path(), d.path().join("loop")).unwrap();
        let (bytes, _) = dir_size(d.path(), &|| false, &mut |_| {});
        assert_eq!(bytes, 6000);
    }

    #[test]
    fn cancelling_really_does_abort_the_walk() {
        // The cancellation check happens every 512 entries, so a small tree
        // never reaches it and the test would pass without exercising anything.
        let d = TempDir::new().unwrap();
        for i in 0..1200 {
            fs::write(d.path().join(format!("f{i:04}.bin")), vec![0u8; 1000]).unwrap();
        }

        let (full, _) = dir_size(d.path(), &|| false, &mut |_| {});
        assert_eq!(full, 1_200_000);

        let (partial, _) = dir_size(d.path(), &|| true, &mut |_| {});
        assert!(partial < full, "cancelling has to cut the walk short");
        assert_eq!(partial, 512_000, "it aborts at the first check, at 512 entries");
    }

    #[test]
    fn reports_progress_at_least_once() {
        let d = tree();
        let mut reports = 0;
        dir_size(d.path(), &|| false, &mut |_| reports += 1);
        assert!(reports >= 1);
    }

    #[test]
    // The nested if-let / if is the one from the task, exactly as given; clippy
    // would rather merge them with an `&&`, but that would rewrite the test
    // handed down in the brief.
    #[allow(clippy::collapsible_if)]
    fn the_service_computes_and_caches() {
        let d = tree();
        let (tx, rx) = crossbeam_channel::unbounded();
        let svc = SizeService::new(2, tx);
        svc.request(&[d.path().join("a")]);

        // We wait for the Done without sleeping blindly.
        let expected = d.path().join("a");
        let mut seen = None;
        for _ in 0..200 {
            if let Ok(crate::event::AppEvent::Size { path, state }) =
                rx.recv_timeout(std::time::Duration::from_millis(50))
            {
                if path == expected && matches!(state, SizeState::Done { .. }) {
                    seen = Some(state);
                    break;
                }
            }
        }
        assert_eq!(seen, Some(SizeState::Done { bytes: 5000, approx: false }));
        assert_eq!(svc.get(&expected), SizeState::Done { bytes: 5000, approx: false });
    }

    /// A worker whose generation was changed underneath it finishes its walk
    /// half done and gets ready to store a `Partial`. By then the same directory
    /// may have been queued again and finished on another thread: its partial
    /// must not step on the good result, or the directory is left showing
    /// ">890 MB" until something invalidates it.
    #[test]
    fn a_cancelled_worker_does_not_step_on_the_already_finished_result() {
        // Enough files for the walk to still be running while the test does its
        // part: with a small tree it would finish first and there would be no
        // race to exercise.
        let d = TempDir::new().unwrap();
        for i in 0..20_000 {
            fs::write(d.path().join(format!("f{i:05}")), b"x").unwrap();
        }
        let (tx, _rx) = crossbeam_channel::unbounded();
        let svc = SizeService::new(1, tx);
        let root = d.path().to_path_buf();

        svc.request(std::slice::from_ref(&root));
        // Until the worker is inside the walk there is nothing to get ahead of:
        // `active_jobs` goes up right before the walking begins.
        let started = Instant::now();
        while svc.active_jobs() == 0 {
            assert!(started.elapsed() < std::time::Duration::from_secs(5), "the worker never started");
            thread::sleep(std::time::Duration::from_millis(1));
        }

        // What the application would do with the fresh `Done` of a second
        // worker, while the first one is still walking…
        svc.set(&root, SizeState::Done { bytes: 4_242, approx: false });
        // …and what leaves the first one stale.
        svc.bump_generation();

        let end = Instant::now();
        while svc.active_jobs() > 0 {
            assert!(end.elapsed() < std::time::Duration::from_secs(10), "the worker never finished");
            thread::sleep(std::time::Duration::from_millis(1));
        }

        assert_eq!(
            svc.get(&root),
            SizeState::Done { bytes: 4_242, approx: false },
            "the partial of the cancelled worker must not step on the good result"
        );
    }

    /// The same rule, without the race: what carries no definitive bytes does
    /// not replace what does. It holds for the partial of a lagging worker and
    /// for the progress that `App` mirrors in the cache.
    #[test]
    fn neither_a_partial_nor_a_progress_replaces_a_valid_result() {
        let d = TempDir::new().unwrap();
        let (tx, _rx) = crossbeam_channel::unbounded();
        let svc = SizeService::new(1, tx);
        let p = d.path().to_path_buf();

        svc.set(&p, SizeState::Done { bytes: 1_000, approx: false });
        svc.set(&p, SizeState::Partial(7));
        assert_eq!(svc.get(&p), SizeState::Done { bytes: 1_000, approx: false });
        svc.set(&p, SizeState::Computing(7));
        assert_eq!(svc.get(&p), SizeState::Done { bytes: 1_000, approx: false });

        // But a new result does win over the old one.
        svc.set(&p, SizeState::Done { bytes: 2_000, approx: false });
        assert_eq!(svc.get(&p), SizeState::Done { bytes: 2_000, approx: false });
    }

    /// The counterweight: the rule protects what is valid, not what has gone
    /// stale. If the directory changed since it was computed, the progress of
    /// the recomputation has to be visible.
    #[test]
    fn a_progress_does_replace_an_already_stale_result() {
        let d = TempDir::new().unwrap();
        let (tx, _rx) = crossbeam_channel::unbounded();
        let svc = SizeService::new(1, tx);
        let p = d.path().to_path_buf();

        svc.set(&p, SizeState::Done { bytes: 1_000, approx: false });
        // Touching the directory moves its mtime: what is cached stops being good.
        thread::sleep(std::time::Duration::from_millis(20));
        fs::write(p.join("new.bin"), b"x").unwrap();
        assert_ne!(mtime_of(&p), None);

        svc.set(&p, SizeState::Computing(7));
        assert_eq!(
            svc.get(&p),
            SizeState::Computing(7),
            "a stale size must not be able to shield itself from the recomputation"
        );
    }

    #[test]
    fn invalidating_removes_the_entry_and_its_ancestors() {
        let (tx, _rx) = crossbeam_channel::unbounded();
        let svc = SizeService::new(1, tx);
        let root = std::path::PathBuf::from("/tmp/x");
        let leaf = std::path::PathBuf::from("/tmp/x/y/z");
        svc.set(&root, SizeState::Done { bytes: 1, approx: false });
        svc.set(&leaf, SizeState::Done { bytes: 2, approx: false });
        svc.invalidate(&leaf);
        assert_eq!(svc.get(&leaf), SizeState::Pending);
        assert_eq!(svc.get(&root), SizeState::Pending, "the ancestor is invalidated too");
    }
}
