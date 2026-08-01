// --- Search -----------------------------------------------------------------
//
// A single shortcut, `/`; what gets typed decides the scope. Without `*` the
// current folder is filtered in memory; with a leading `*` the whole subtree
// is walked, and that walk is done ONCE per session: the keys that follow
// only score again what has already been collected.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::config::SEARCH_RANK_LIMIT;
use crate::fs::search::{self, Query, RecursiveSearch};

use super::App;
use super::state::{Flow, Mode, SearchResults};

// The keys of the search bar, the local filter and the recursive walk with
// its rescoring.
impl App {
    pub(super) fn on_key_search(&mut self, k: KeyEvent) -> Flow {
        match k.code {
            KeyCode::Esc => self.cancel_search(),
            KeyCode::Enter => self.accept_search(),
            KeyCode::Backspace => {
                if let Mode::Search { query, .. } = &mut self.mode {
                    query.raw.pop();
                }
                self.refresh_search();
            }
            KeyCode::Down => self.move_search_cursor(1),
            KeyCode::Up => self.move_search_cursor(-1),
            // Letters get typed; Ctrl and Alt stay free for shortcuts.
            KeyCode::Char(c)
                if !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                if let Mode::Search { query, .. } = &mut self.mode {
                    query.raw.push(c);
                }
                self.refresh_search();
            }
            _ => {}
        }
        Flow::Continue
    }

    pub(super) fn open_search(&mut self) {
        self.search_backup = Some((self.visible_paths(), self.selected().map(|e| e.path.clone())));
        self.mode = Mode::Search {
            query: Query::default(),
            results: SearchResults::default(),
            cursor: 0,
        };
        // New session: the ranker's throttle must not drag along what the
        // previous search cost nor when it finished.
        self.rank_pending = false;
        self.last_rank = None;
        self.rank_cost = Duration::ZERO;
    }

    /// Recomputes what is on screen after every change of the query.
    fn refresh_search(&mut self) {
        let mut recursive = false;
        {
            let Mode::Search { query, results, cursor } = &mut self.mode else { return };
            *cursor = 0;
            if query.is_recursive() {
                recursive = true;
            } else {
                self.filtered = search::filter_local(&self.entries, query.pattern());
                self.cursor = 0;
                // Going back to the local scope invalidates what was
                // collected: the walk that was filling it is cut off here and
                // would leave it half done. `Drop` raises the cancellation
                // flag: no leaving a walk spinning an external disk that
                // nobody cares about any more.
                *results = SearchResults::default();
            }
        }
        if recursive {
            // In memory and nothing else: `results.paths` is already
            // collected. And this one is scored on the spot, without waiting
            // for the `Tick`: the throttle is for the drip of batches from the
            // walk, which nobody asked for; a key is a new query that the user
            // is looking at.
            self.rerank_now();
            // The rule that holds the whole recursive search up: if the walk
            // is already under way, typing does not touch the disk again.
            if self.search.is_none() {
                self.search = Some(RecursiveSearch::start_with_limit(
                    self.cwd.clone(),
                    self.opts.show_hidden,
                    self.search_limit,
                    self.tx.clone(),
                ));
            }
        } else {
            self.search = None;
        }
        self.update_preview();
        self.request_visible_sizes();
    }

    /// Scores again, against the current query, everything the recursive walk
    /// has collected so far. It is the expensive pass —one `String` and one
    /// fuzzy score per path—, so whoever calls it decides when it is due: a
    /// key asks for it on the spot, and the drip of batches goes through the
    /// throttle in `on_event(Tick)`.
    pub(super) fn rerank_now(&mut self) {
        let start = Instant::now();
        if let Mode::Search { query, results, cursor } = &mut self.mode
            && query.is_recursive()
        {
            results.ranked =
                search::rank_paths(&results.paths, &self.cwd, query.pattern(), SEARCH_RANK_LIMIT);
            *cursor = (*cursor).min(results.ranked.len().saturating_sub(1));
        }
        self.rank_pending = false;
        self.rank_cost = start.elapsed();
        self.last_rank = Some(Instant::now());
    }

    /// `Enter`: the local filter stays on and the query is memorized for
    /// `n` / `N`; a recursive result leads to its containing folder.
    fn accept_search(&mut self) {
        // The `Enter` can arrive before the `Tick` resolves a pending
        // rescoring, and what gets opened has to be what the query of right
        // now picks, not what was left scored from the previous batch.
        if self.rank_pending {
            self.rerank_now();
        }
        let Mode::Search { query, results, cursor } = &self.mode else { return };
        let recursive = query.is_recursive();
        let pattern = query.pattern().to_string();
        let chosen = if recursive { results.ranked.get(*cursor).cloned() } else { None };

        self.mode = Mode::Normal;
        self.search = None;
        self.search_backup = None;

        if !recursive {
            // The filter survives until the folder is changed.
            self.last_query = (!pattern.is_empty()).then_some(pattern);
            return;
        }
        if let Some(target) = chosen
            && let Some(parent) = target.parent()
        {
            self.goto(parent.to_path_buf());
            if self.select_path(&target) {
                self.update_preview();
                self.request_visible_sizes();
            }
        }
    }

    /// `Esc`: the walk is cancelled and the middle column goes back to how it
    /// was.
    fn cancel_search(&mut self) {
        self.mode = Mode::Normal;
        self.search = None;
        // There is nothing left to score: the results go away with the mode.
        self.rank_pending = false;
        self.restore_listing();
        self.update_preview();
        self.request_visible_sizes();
    }

    /// Undoes the search filter from the snapshot of paths.
    fn restore_listing(&mut self) {
        let Some((visible, selected)) = self.search_backup.take() else { return };
        let index: HashMap<&Path, usize> =
            self.entries.iter().enumerate().map(|(i, e)| (e.path.as_path(), i)).collect();
        // Whatever no longer exists drops out on its own; the rest keeps its
        // order.
        self.filtered = visible.iter().filter_map(|p| index.get(p.as_path()).copied()).collect();
        self.cursor = 0;
        if let Some(p) = selected {
            self.select_path(&p);
        }
        self.clamp_cursor();
    }

    /// In a recursive search the cursor walks the results; in the local one,
    /// the column itself, which is already filtered.
    fn move_search_cursor(&mut self, delta: isize) {
        if !matches!(&self.mode, Mode::Search { query, .. } if query.is_recursive()) {
            // `move_cursor` goes through `set_cursor`, which already requests
            // the preview: in local mode the cursor IS the one of the normal
            // column.
            self.move_cursor(delta);
            return;
        }
        if let Mode::Search { results, cursor, .. } = &mut self.mode {
            let last = results.ranked.len().saturating_sub(1) as isize;
            *cursor = (*cursor as isize).saturating_add(delta).clamp(0, last) as usize;
        }
        // The cursor of a recursive result lives apart from the normal one, so
        // nobody else requests the preview on its behalf: without this it
        // stayed frozen on the first result no matter how far down the list
        // one went.
        self.update_preview();
    }

    /// `n` / `N`: the next or previous match of the last accepted query,
    /// without reopening the search bar. The column is walked in its visible
    /// order —"next" is the row below, not the best-scoring one— and it wraps
    /// around on reaching either end.
    pub(super) fn jump_match(&mut self, delta: isize) {
        let Some(query) = self.last_query.clone() else { return };
        if query.is_empty() || self.filtered.is_empty() {
            return;
        }
        let matches: HashSet<usize> =
            search::filter_local(&self.entries, &query).into_iter().collect();
        let total = self.filtered.len() as isize;
        for step in 1..=total {
            let i = (self.cursor as isize + delta * step).rem_euclid(total) as usize;
            if self.filtered.get(i).is_some_and(|e| matches.contains(e)) {
                self.set_cursor(i);
                return;
            }
        }
    }
}
