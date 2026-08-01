//! Fuzzy search: filtering the current directory and the recursive walk.
//!
//! A single key, `/`. With no leading `*` it filters the directory that is
//! being looked at (in memory, instantly); with a leading `*` it walks the
//! whole subtree once per search session and re-scores in memory whatever has
//! already been collected as the user keeps typing (the fzf model).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use ignore::{WalkBuilder, WalkState};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use crate::config::SEARCH_PATH_LIMIT;
use crate::event::AppEvent;
use crate::fs::entry::Entry;

#[derive(Debug, Clone, Default)]
pub struct Query {
    pub raw: String,
}

impl Query {
    pub fn new(raw: impl Into<String>) -> Query {
        Query { raw: raw.into() }
    }

    /// The `*` prefix is the agreed rule: without it the current directory is
    /// filtered, with it the whole subtree is walked.
    pub fn is_recursive(&self) -> bool {
        self.raw.starts_with('*')
    }

    pub fn pattern(&self) -> &str {
        self.raw.strip_prefix('*').unwrap_or(&self.raw)
    }

    pub fn is_empty(&self) -> bool {
        self.pattern().is_empty()
    }
}

fn score(candidates: impl Iterator<Item = (usize, String)>, pattern: &str) -> Vec<(usize, u32)> {
    let mut matcher = Matcher::new(Config::DEFAULT);
    let pat = Pattern::parse(pattern, CaseMatching::Smart, Normalization::Smart);
    let mut buf = Vec::new();
    let mut scored: Vec<(usize, u32)> = candidates
        .filter_map(|(i, text)| {
            pat.score(Utf32Str::new(&text, &mut buf), &mut matcher).map(|s| (i, s))
        })
        .collect();
    // On equal scores the original order wins: that way the listing does not dance.
    scored.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    scored
}

pub fn filter_local(entries: &[Entry], pattern: &str) -> Vec<usize> {
    if pattern.is_empty() {
        return (0..entries.len()).collect();
    }
    let candidates = entries.iter().enumerate().map(|(i, e)| (i, e.name.clone()));
    score(candidates, pattern).into_iter().map(|(i, _)| i).collect()
}

pub fn rank_paths(paths: &[PathBuf], root: &Path, pattern: &str, limit: usize) -> Vec<PathBuf> {
    if pattern.is_empty() {
        return paths.iter().take(limit).cloned().collect();
    }
    let candidates = paths.iter().enumerate().map(|(i, p)| {
        let rel = p.strip_prefix(root).unwrap_or(p);
        (i, rel.to_string_lossy().to_string())
    });
    score(candidates, pattern)
        .into_iter()
        .take(limit)
        .map(|(i, _)| paths[i].clone())
        .collect()
}

pub struct RecursiveSearch {
    // The flag the parallel walk checks in order to abort.
    cancelled: Arc<AtomicBool>,
}

impl RecursiveSearch {
    pub fn start(root: PathBuf, show_hidden: bool, tx: Sender<AppEvent>) -> RecursiveSearch {
        RecursiveSearch::start_with_limit(root, show_hidden, SEARCH_PATH_LIMIT, tx)
    }

    /// Same as [`RecursiveSearch::start`] but with the path cap set by hand. It
    /// exists so the cut-off at the cap can actually be exercised: with the
    /// stock 200,000 paths a tree of 200,000 files would be needed, and a
    /// warning that can only be checked by eye is a warning left unchecked
    /// —which is exactly how the defect this closes slipped in—.
    pub fn start_with_limit(
        root: PathBuf,
        show_hidden: bool,
        limit: usize,
        tx: Sender<AppEvent>,
    ) -> RecursiveSearch {
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancelled);

        // The walk raises it when it hits the path cap, and it travels along
        // with every batch: the warning in the header is a fact the walk
        // reports, not something the application can infer by counting what
        // reaches it —stopping *on* reaching the cap means the count never goes
        // past it, and that made the warning unreachable—.
        let truncated = Arc::new(AtomicBool::new(false));

        thread::spawn(move || {
            let counter = Arc::new(AtomicUsize::new(0));
            let (tx_path, rx_path) = crossbeam_channel::unbounded::<PathBuf>();

            let collector = {
                let tx = tx.clone();
                let flag = Arc::clone(&flag);
                let truncated = Arc::clone(&truncated);
                thread::spawn(move || {
                    let mut batch = Vec::with_capacity(2048);
                    let mut last = Instant::now();
                    for p in rx_path.iter() {
                        batch.push(p);
                        if batch.len() >= 2048 || last.elapsed() >= Duration::from_millis(100) {
                            let paths = std::mem::take(&mut batch);
                            last = Instant::now();
                            let event = AppEvent::SearchBatch {
                                paths,
                                done: false,
                                truncated: truncated.load(Ordering::Relaxed),
                            };
                            if tx.send(event).is_err() {
                                return;
                            }
                        }
                    }
                    let _ = tx.send(AppEvent::SearchBatch {
                        paths: batch,
                        done: !flag.load(Ordering::Relaxed),
                        truncated: truncated.load(Ordering::Relaxed),
                    });
                })
            };

            let mut builder = WalkBuilder::new(&root);
            builder
                .hidden(!show_hidden)
                // A file manager must find everything that exists on disk:
                // .gitignore gets no vote here.
                .git_ignore(false)
                .git_exclude(false)
                .git_global(false)
                .ignore(false)
                .parents(false)
                .follow_links(false)
                .filter_entry(|e| e.file_name() != ".git")
                .threads(4);

            builder.build_parallel().run(|| {
                let tx_path = tx_path.clone();
                let flag = Arc::clone(&flag);
                let counter = Arc::clone(&counter);
                let truncated = Arc::clone(&truncated);
                Box::new(move |entry| {
                    if flag.load(Ordering::Relaxed) {
                        return WalkState::Quit;
                    }
                    // What is not sent does not spend quota: counting the root
                    // too —which is never sent, it is the directory the search
                    // starts from— left the cap one path short of what was
                    // asked for.
                    let Ok(entry) = entry else { return WalkState::Continue };
                    if entry.depth() == 0 {
                        return WalkState::Continue;
                    }
                    if counter.fetch_add(1, Ordering::Relaxed) >= limit {
                        truncated.store(true, Ordering::Relaxed);
                        return WalkState::Quit;
                    }
                    if tx_path.send(entry.into_path()).is_err() {
                        return WalkState::Quit;
                    }
                    WalkState::Continue
                })
            });

            drop(tx_path);
            let _ = collector.join();
        });

        RecursiveSearch { cancelled }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Drop for RecursiveSearch {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use tempfile::TempDir;
    use super::*;
    use crate::fs::entry::Entry;
    use crate::fs::listing::{ListOptions, read_dir};

    #[test]
    fn the_leading_asterisk_marks_the_recursive_search() {
        let local = Query::new("carg");
        assert!(!local.is_recursive());
        assert_eq!(local.pattern(), "carg");

        let global = Query::new("*carg");
        assert!(global.is_recursive());
        assert_eq!(global.pattern(), "carg");

        assert!(Query::new("*").is_empty());
        assert!(Query::new("").is_empty());
    }

    fn entries(d: &TempDir) -> Vec<Entry> {
        for n in ["Cargo.toml", "Cargo.lock", "README.md", "cargo.rs"] {
            fs::write(d.path().join(n), b"x").unwrap();
        }
        read_dir(d.path(), &ListOptions::default()).unwrap()
    }

    #[test]
    fn the_local_filter_scores_and_discards() {
        let d = TempDir::new().unwrap();
        let v = entries(&d);
        let idx = filter_local(&v, "carg");
        let names: Vec<&str> = idx.iter().map(|i| v[*i].name.as_str()).collect();
        assert!(names.contains(&"Cargo.toml"));
        assert!(names.contains(&"cargo.rs"));
        assert!(!names.contains(&"README.md"));
    }

    #[test]
    fn the_empty_pattern_filters_nothing() {
        let d = TempDir::new().unwrap();
        let v = entries(&d);
        assert_eq!(filter_local(&v, "").len(), v.len());
    }

    #[test]
    fn rank_paths_sorts_by_score_and_honours_the_limit() {
        let root = PathBuf::from("/r");
        let paths = vec![
            root.join("src/cargo.rs"),
            root.join("README.md"),
            root.join("Cargo.toml"),
        ];
        let out = rank_paths(&paths, &root, "carg", 10);
        assert_eq!(out.len(), 2);
        assert!(!out.contains(&root.join("README.md")));

        let clipped = rank_paths(&paths, &root, "carg", 1);
        assert_eq!(clipped.len(), 1);
    }

    #[test]
    fn the_recursive_walk_finds_what_lives_in_subdirectories() {
        let d = TempDir::new().unwrap();
        fs::create_dir_all(d.path().join("one/two")).unwrap();
        fs::write(d.path().join("one/two/lost.txt"), b"x").unwrap();

        let (tx, rx) = crossbeam_channel::unbounded();
        let _s = RecursiveSearch::start(d.path().to_path_buf(), false, tx);

        let mut all: Vec<PathBuf> = Vec::new();
        loop {
            match rx.recv_timeout(std::time::Duration::from_secs(5)) {
                Ok(crate::event::AppEvent::SearchBatch { paths, done, .. }) => {
                    all.extend(paths);
                    if done {
                        break;
                    }
                }
                Ok(_) => {}
                Err(_) => panic!("the walk never finished"),
            }
        }
        assert!(all.iter().any(|p| p.ends_with("lost.txt")));
    }

    /// Collects everything a walk drops until it declares itself finished,
    /// together with whatever it says about having hit the path cap.
    fn collect_all(rx: &crossbeam_channel::Receiver<AppEvent>) -> (Vec<PathBuf>, bool) {
        let mut all = Vec::new();
        let mut any_truncated = false;
        loop {
            match rx.recv_timeout(std::time::Duration::from_secs(5)) {
                Ok(AppEvent::SearchBatch { paths, done, truncated }) => {
                    all.extend(paths);
                    any_truncated |= truncated;
                    if done {
                        return (all, any_truncated);
                    }
                }
                Ok(_) => {}
                Err(_) => panic!("the walk never finished"),
            }
        }
    }

    /// The path cap is exercised with a small limit injected by hand: with the
    /// stock 200,000 it could not be checked in a test, and a cut-off nobody
    /// checks is exactly where the defect was hiding.
    #[test]
    fn the_walk_stops_on_reaching_the_path_cap() {
        let d = TempDir::new().unwrap();
        for i in 0..10 {
            fs::write(d.path().join(format!("f{i}.txt")), b"x").unwrap();
        }
        let (tx, rx) = crossbeam_channel::unbounded();
        let _s = RecursiveSearch::start_with_limit(d.path().to_path_buf(), false, 4, tx);

        let (all, truncated) = collect_all(&rx);
        assert_eq!(all.len(), 4, "exactly the paths of the cap are delivered: {all:?}");
        assert!(truncated, "and the walk says it was cut short, instead of leaving it to be inferred");
    }

    /// The counterpoint: no cut-off, no warning. Without this, a flag hardwired
    /// to `true` would sail through the test above.
    #[test]
    fn a_walk_that_fits_whole_warns_of_no_cut_off() {
        let d = TempDir::new().unwrap();
        for i in 0..3 {
            fs::write(d.path().join(format!("f{i}.txt")), b"x").unwrap();
        }
        let (tx, rx) = crossbeam_channel::unbounded();
        let _s = RecursiveSearch::start_with_limit(d.path().to_path_buf(), false, 50, tx);

        let (all, truncated) = collect_all(&rx);
        assert_eq!(all.len(), 3);
        assert!(!truncated, "nothing was cut short: there is nothing to warn about");
    }

    #[test]
    fn finds_what_gitignore_would_hide_but_does_not_walk_into_git() {
        let d = TempDir::new().unwrap();
        fs::write(d.path().join(".gitignore"), "target/\nsecret.txt\n").unwrap();
        fs::create_dir_all(d.path().join("target")).unwrap();
        fs::write(d.path().join("target/build.o"), b"x").unwrap();
        fs::create_dir_all(d.path().join("node_modules/pkg")).unwrap();
        fs::write(d.path().join("node_modules/pkg/index.js"), b"x").unwrap();
        fs::write(d.path().join("secret.txt"), b"x").unwrap();
        fs::create_dir_all(d.path().join(".git/objects")).unwrap();
        fs::write(d.path().join(".git/objects/abc"), b"x").unwrap();

        let (tx, rx) = crossbeam_channel::unbounded();
        let _s = RecursiveSearch::start(d.path().to_path_buf(), true, tx);

        let mut all: Vec<PathBuf> = Vec::new();
        loop {
            match rx.recv_timeout(std::time::Duration::from_secs(5)) {
                Ok(crate::event::AppEvent::SearchBatch { paths, done, .. }) => {
                    all.extend(paths);
                    if done {
                        break;
                    }
                }
                Ok(_) => {}
                Err(_) => panic!("the walk never finished"),
            }
        }

        let has = |s: &str| all.iter().any(|p| p.to_string_lossy().contains(s));
        // A file manager shows what is on disk, whatever .gitignore may say.
        assert!(has("target/build.o"), "target/ is in .gitignore and must be found all the same");
        assert!(has("secret.txt"), "a file ignored by git must be found");
        assert!(has("node_modules/pkg/index.js"), "node_modules must be found");
        // The contents of .git are left out on purpose: they are noise.
        assert!(!has(".git/objects"), "the contents of .git are left out");
    }
}
