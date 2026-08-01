//! Application state and the translation of events into mutations.
//!
//! Three modes: normal (navigate, mark, sort), search and modal. The modal
//! mode is the one that guards the operations that change the disk: none of
//! the five —create, rename, move, Trash and permanent deletion— reaches
//! `fs::ops` without the user having first accepted the dialog that
//! describes it, and
//! `Esc` closes any of those dialogs without running anything.

mod editing;
mod keys;
mod navigation;
mod operations;
mod search;
mod state;
mod text;

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use ratatui::widgets::ListState;
use ratatui_image::picker::Picker;

use crate::config::{
    PREVIEW_DEBOUNCE, RANK_DUTY, RANK_THROTTLE, SEARCH_PATH_LIMIT, SIZE_WORKERS, TOAST_FRAMES,
};
use crate::event::AppEvent;
use crate::fs::entry::Entry;
use crate::fs::listing::{ListOptions, SortKey};
use crate::fs::search::RecursiveSearch;
use crate::fs::sizer::SizeService;
use crate::ui::preview::{self, Preview, PreviewCtx};

use text::name_of;

// The state types live in `state`, but from the outside they are seen as if
// they were still here: `ui` and the integration tests import
// `crate::app::Modal` and company, and that is the path that has to keep
// working.
pub use state::{Cut, Flow, Modal, Mode, PendingAction, SearchResults, Severity, Toast};

pub struct App {
    pub cwd: PathBuf,
    pub entries: Vec<Entry>,
    /// Indices of the visible `entries`; with no filter, `0..len`.
    pub filtered: Vec<usize>,
    /// Index within `filtered`.
    pub cursor: usize,
    pub list_state: ListState,
    pub parent_entries: Vec<Entry>,
    pub parent_cursor: usize,
    pub preview: Preview,
    /// Instant of the latest preview request still unresolved; `None` when
    /// `preview` is already up to date. See `PREVIEW_DEBOUNCE`.
    preview_pending_since: Option<Instant>,
    pub marks: HashSet<PathBuf>,
    pub clipboard: Option<Cut>,
    pub mode: Mode,
    pub sizes: SizeService,
    pub opts: ListOptions,
    pub toast: Option<Toast>,
    pub last_query: Option<String>,
    pub search: Option<RecursiveSearch>,
    /// Snapshot of the middle column taken when the search was opened —what
    /// was on screen and what the cursor was sitting on—, so that `Esc` gives
    /// it back exactly as it was. It is kept by path and not by index because
    /// `entries` can be reordered while searching: one size arriving with the
    /// sort by size active is enough.
    search_backup: Option<(Vec<PathBuf>, Option<PathBuf>)>,
    /// Whether what the recursive walk has collected has run ahead of what has
    /// been ranked. `on_event(Tick)` settles it, with the `RANK_THROTTLE`
    /// brake; see the comment on that constant.
    rank_pending: bool,
    /// When the last re-ranking finished and how much it cost, which is what
    /// decides when the next one is allowed.
    last_rank: Option<Instant>,
    rank_cost: Duration,
    pub icons: bool,
    /// If it is `false`, `enter()` does not hand files over to the system's
    /// default application. The tests turn it off: a suite must not open
    /// windows on the desktop of whoever runs it.
    pub open_files: bool,
    /// Cap on the number of paths of a recursive search. It is
    /// `SEARCH_PATH_LIMIT` except in the tests, which lower it so that the
    /// cut-off can really be exercised: a warning that can only be checked
    /// with 200,000 files on disk is a warning nobody checks, and that is how
    /// it came to be unreachable.
    pub search_limit: usize,
    /// Why the middle column is empty, when it is empty because `cwd` refused
    /// to be read: `None` if it was read fine. It is the bare reason
    /// ("permission denied"); the sentence is put together by whoever draws.
    /// Without this, a folder with no permissions looked exactly like an empty
    /// folder.
    pub listing_error: Option<String>,
    /// If `false`, `t` does not spawn a terminal. The tests turn it off for
    /// the same reason as `open_files`: a suite must not open windows on the
    /// desktop of whoever runs it.
    pub spawn_terminal: bool,
    /// How images reach the screen: Kitty's graphics protocol where the
    /// terminal supports it, unicode halfblocks otherwise. It is born as
    /// halfblocks —the only thing a `TestBackend` can show— and `main`
    /// replaces it after asking the real terminal what it can do.
    pub picker: Picker,
    /// Usable size of the preview panel in terminal cells, borders and
    /// padding already discounted. Like `viewport`, it is not configuration:
    /// `ui::panes` measures it from the real layout on every draw, and
    /// rasterizing an image needs to know the box it has to fill.
    pub preview_cells: (u16, u16),
    /// Counter used to animate the spinner.
    pub frame: usize,
    op: Option<std::thread::JoinHandle<()>>,
    /// The command that `t` launched, while it runs: it is what `Esc` needs to
    /// reach in order to kill it. `None` whenever there is none, which is
    /// every moment the "Running" box is not on screen.
    command: Option<operations::RunningCommand>,
    /// Visible rows of the middle column. It is not configuration and that is
    /// why it is not in `config`: `ui::render` measures it from the terminal's
    /// real height on every draw. The value it is born with only has to hold
    /// out until the first render.
    pub viewport: usize,
    pub tx: Sender<AppEvent>,
}

impl App {
    pub fn new(cwd: PathBuf, icons: bool, tx: Sender<AppEvent>) -> anyhow::Result<App> {
        let sizes = SizeService::new(SIZE_WORKERS, tx.clone());
        let mut app = App {
            cwd,
            entries: Vec::new(),
            filtered: Vec::new(),
            cursor: 0,
            list_state: ListState::default(),
            parent_entries: Vec::new(),
            parent_cursor: 0,
            preview: Preview::None,
            preview_pending_since: None,
            marks: HashSet::new(),
            clipboard: None,
            mode: Mode::Normal,
            sizes,
            opts: ListOptions::default(),
            toast: None,
            last_query: None,
            search: None,
            search_backup: None,
            rank_pending: false,
            last_rank: None,
            rank_cost: Duration::ZERO,
            icons,
            open_files: true,
            search_limit: SEARCH_PATH_LIMIT,
            listing_error: None,
            spawn_terminal: true,
            picker: Picker::halfblocks(),
            preview_cells: (40, 20),
            frame: 0,
            op: None,
            command: None,
            viewport: 20,
            tx,
        };
        app.reload();
        Ok(app)
    }

    pub fn on_event(&mut self, ev: AppEvent) -> Flow {
        match ev {
            AppEvent::Key(k) => self.on_key(k),
            // The main loop redraws after each batch of events and
            // `ui::render` recomputes `viewport`, so there is nothing to do.
            AppEvent::Resize(_, _) => Flow::Continue,
            AppEvent::Size { path, state } => {
                // The worker only caches the final result; partial progress
                // has to be stored here or the list would never see it grow.
                let before = self.sizes.get(&path).bytes();
                self.sizes.set(&path, state);
                // Resort only if that path's sort key changed, and the cache
                // is what gets asked instead of looking at the state that came
                // in the notification: `set` may have turned it down as stale
                // (see `sizer::store`), and then nothing that needs resorting
                // has changed. Progress notifications, besides, arrive every
                // 100 ms per worker and bring no bytes, so resorting on each
                // one would mean reordering the whole folder dozens of times
                // per second only to leave it the same.
                let after = self.sizes.get(&path).bytes();
                if self.opts.sort == SortKey::Size && before != after {
                    self.resort();
                }
                Flow::Continue
            }
            AppEvent::SearchBatch { paths, done, truncated } => {
                // Only accumulate while a recursive search is open: the
                // straggling batches of an already cancelled walk —cancelling
                // raises the flag, but the thread may still have a send in
                // flight— must not bring back results that no longer exist.
                let mut recursive = false;
                if let Mode::Search { query, results, .. } = &mut self.mode
                    && query.is_recursive()
                {
                    recursive = true;
                    results.paths.extend(paths);
                    results.done |= done;
                    // It is the walk that says so, not the count of what
                    // arrived: the walk stops *on* reaching the cap, so
                    // `paths.len()` never goes past it and the warning
                    // deduced from there never once lit up.
                    results.truncated |= truncated;
                }
                // Outside the `if let`: what follows asks for the whole
                // `&mut self`, and `query`/`results`/`cursor` above are
                // borrows of `self.mode` that have to have been released by
                // then.
                if recursive {
                    // What was collected is no longer ranked, but ranking it
                    // here —a full pass per batch— is what turned the walk
                    // into O(n²) on the loop's thread. It is noted down as
                    // pending and the `Tick` settles it with its brake; the
                    // last batch does get ranked on the spot, because it is
                    // the final result and nobody is going to send another.
                    self.rank_pending = true;
                    if done {
                        self.rerank_now();
                    }
                    // A batch can change which path falls under the results
                    // cursor without the user having touched a key, so the
                    // preview has to be refreshed here too, not only when the
                    // cursor moves.
                    self.update_preview();
                }
                Flow::Continue
            }
            AppEvent::OpProgress { done, total } => {
                // A straggling notification from an already finished operation
                // must not reopen the bar: it is only heeded if the bar is
                // still on screen.
                if let Mode::Modal(Modal::Progress { done: d, total: t, .. }) = &mut self.mode {
                    *d = done;
                    *t = total;
                }
                Flow::Continue
            }
            AppEvent::OpDone { outcomes, label } => {
                self.op = None;
                let failures: Vec<String> = outcomes
                    .iter()
                    .filter_map(|o| {
                        o.error.as_ref().map(|e| format!("{}: {e}", name_of(&o.path)))
                    })
                    .collect();

                // The cached sizes of what was touched —and those of `cwd`,
                // which contains them— stop being valid: without invalidating
                // them, the freshly re-read list would keep showing the ones
                // from before the operation.
                for o in &outcomes {
                    self.sizes.invalidate(&o.path);
                }
                self.sizes.invalidate(&self.cwd);
                // What was marked is no longer where it was (or is not there).
                self.marks.clear();
                self.reload();

                let succeeded = outcomes.len() - failures.len();
                // The participle of `label` ("moved", "deleted", "moved to
                // Trash") does not agree in number, so the summary is the
                // figure and the label and nothing more; the same goes for
                // "failed", which used to pick between "falló" and "fallaron".
                let mut summary = format!("{succeeded} {label}");
                if !failures.is_empty() {
                    summary.push_str(&format!(", {} failed", failures.len()));
                }
                let severity = if failures.is_empty() { Severity::Info } else { Severity::Warn };
                self.toast(summary, severity);

                // A batch that only half worked has to say which half: the
                // summary gives the number, the report gives the names.
                self.mode = if failures.is_empty() {
                    Mode::Normal
                } else {
                    Mode::Modal(Modal::Report {
                        title: "Could not complete".to_string(),
                        lines: failures,
                        scroll: 0,
                    })
                };
                Flow::Continue
            }
            // The command `t` launched has ended, whichever way. It is the
            // only thing that takes the "Running" box down, `Esc` included:
            // what `Esc` does is kill the command, and the report of what it
            // had written by then still comes through here.
            AppEvent::CommandDone { output } => {
                self.report_command(output);
                Flow::Continue
            }
            AppEvent::Tick => {
                self.frame = self.frame.wrapping_add(1);
                if let Some(t) = &mut self.toast {
                    t.frames = t.frames.saturating_sub(1);
                    if t.frames == 0 {
                        self.toast = None;
                    }
                }
                // The spinner of a command that is running turns on the tick,
                // exactly like the toast counts its own frames down here: that
                // is what lets `render_modal` draw it with nothing in hand but
                // the modal.
                if let Mode::Modal(Modal::Running { frames, .. }) = &mut self.mode {
                    *frames = frames.wrapping_add(1);
                }
                // The re-ranking of the recursive search: the batches only
                // leave a note that what was collected got ahead of what was
                // ranked, and it is here that it catches up —at most once per
                // brake window— instead of once per batch.
                if self.rank_pending {
                    let brake = RANK_THROTTLE.max(self.rank_cost * RANK_DUTY);
                    if self.last_rank.is_none_or(|t| t.elapsed() >= brake) {
                        self.rerank_now();
                    }
                }
                // The preview, with the same idea and its own criterion: it is
                // only recomputed if the debounce has elapsed since the last
                // request. While the cursor keeps moving, each new request
                // resets `preview_pending_since` and this branch does not
                // hold, so a burst of keystrokes does not trigger a single
                // computation until the cursor settles.
                if self.preview_pending_since.is_some_and(|since| since.elapsed() >= PREVIEW_DEBOUNCE) {
                    // `focused_path` instead of `selected()`: during a
                    // recursive search what is highlighted is a result from
                    // `results.ranked`, not the row of the normal listing.
                    // The context is built and dropped inside the block: it
                    // borrows `self` and the assignment right after needs it
                    // mutably.
                    let computed = {
                        let ctx = PreviewCtx {
                            opts: &self.opts,
                            max_lines: self.viewport,
                            cells: self.preview_cells,
                            picker: &self.picker,
                        };
                        match self.focused_path() {
                            Some(p) => preview::compute_path(&p, &ctx),
                            None => Preview::None,
                        }
                    };
                    self.preview = computed;
                    self.preview_pending_since = None;
                }
                Flow::Continue
            }
        }
    }

    pub fn toast(&mut self, text: impl Into<String>, severity: Severity) {
        self.toast = Some(Toast { text: text.into(), severity, frames: TOAST_FRAMES });
    }
}

// The rest of `App`'s behaviour is covered by the integration test
// `tests/navigation.rs`; these are only about the preview debounce, which that
// suite does not exercise because it never sends `AppEvent::Tick`.
#[cfg(test)]
mod tests {
    use std::fs;
    use std::thread;

    use crossbeam_channel::unbounded;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use tempfile::TempDir;

    use super::*;

    fn key(c: char) -> AppEvent {
        AppEvent::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
    }

    #[test]
    fn the_preview_is_not_computed_when_the_app_is_built() {
        // `App::new` leaves the initial preview requested, but computing it —
        // reading a file from disk— is `on_event(Tick)`'s job, not the
        // constructor's.
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("a.txt"), b"content").unwrap();
        let (tx, _rx) = unbounded();
        let app = App::new(d.path().to_path_buf(), false, tx).unwrap();
        assert!(matches!(app.preview, Preview::None));
    }

    #[test]
    fn an_immediate_tick_is_not_enough_to_compute_the_preview() {
        // Without waiting for the debounce, a `Tick` arriving right after
        // moving the cursor must not set off the computation.
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("a.txt"), b"content").unwrap();
        let (tx, _rx) = unbounded();
        let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
        app.on_event(AppEvent::Tick);
        assert!(matches!(app.preview, Preview::None));
    }

    #[test]
    fn moving_the_cursor_fast_does_not_compute_one_preview_per_row() {
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("a.txt"), b"content of a").unwrap();
        fs::write(d.path().join("b.txt"), b"content of b").unwrap();
        let (tx, _rx) = unbounded();
        let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
        app.open_files = false;

        // Simulates holding `j` down: each key resets the debounce before it
        // has time to elapse, so no `Tick` in between should get to compute
        // anything yet.
        for _ in 0..5 {
            app.on_event(key('j'));
            app.on_event(AppEvent::Tick);
            assert!(
                matches!(app.preview, Preview::None),
                "must not be computed while the cursor is still moving"
            );
        }

        // The cursor settles: once the debounce has elapsed, the next Tick
        // does compute, and it does so on the final row, not on some
        // intermediate one the cursor swept past.
        thread::sleep(PREVIEW_DEBOUNCE + Duration::from_millis(40));
        app.on_event(AppEvent::Tick);
        assert!(
            matches!(&app.preview, Preview::Text(v) if v.first().map(String::as_str) == Some("content of b")),
            "once settled it must compute the preview of the final row: {:?}",
            app.preview
        );
    }
}
