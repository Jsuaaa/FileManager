// --- Navigation -------------------------------------------------------------
//
// Where the cursor is and what is shown in the middle column: moving around,
// entering and leaving folders, rereading the listing and resorting it. The
// cursor is always anchored to the path and not to the index, which is what
// lets it survive the list being resorted underneath it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::config::SIZE_MARGIN;
use crate::fs::entry::Entry;
use crate::fs::format;
use crate::fs::listing;

use super::App;
use super::state::{Mode, Severity};
use super::text::{name_of, reason_for};

// The cursor, changing folders and rereading the listing.
impl App {
    pub fn selected(&self) -> Option<&Entry> {
        self.filtered.get(self.cursor).and_then(|i| self.entries.get(*i))
    }

    /// The path that has to be previewed. Almost always it is `selected()`,
    /// but a recursive search highlights a result from `results.ranked` with a
    /// cursor of its own that does not touch `filtered`/`cursor`: without this
    /// detour, the preview would keep reading the normal listing —frozen on
    /// whatever there was before opening the search— while the results are
    /// being navigated.
    pub fn focused_path(&self) -> Option<PathBuf> {
        if let Mode::Search { query, results, cursor } = &self.mode
            && query.is_recursive()
        {
            return results.ranked.get(*cursor).cloned();
        }
        self.selected().map(|e| e.path.clone())
    }

    /// The marked ones, or the one under the cursor if there are no marks.
    pub fn targets(&self) -> Vec<PathBuf> {
        if self.marks.is_empty() {
            self.selected().map(|e| vec![e.path.clone()]).unwrap_or_default()
        } else {
            let mut v: Vec<PathBuf> = self.marks.iter().cloned().collect();
            v.sort();
            v
        }
    }

    pub fn move_cursor(&mut self, delta: isize) {
        if self.filtered.is_empty() {
            self.cursor = 0;
            return;
        }
        let last = (self.filtered.len() - 1) as isize;
        let target = (self.cursor as isize).saturating_add(delta).clamp(0, last);
        self.set_cursor(target as usize);
    }

    pub fn enter(&mut self) {
        let Some(e) = self.selected() else { return };
        let (path, name, is_dir) = (e.path.clone(), e.name.clone(), e.is_dir());
        if is_dir {
            // The marks are cleared by `goto`: changing directory is the only
            // thing that invalidates them. Opening a file with the macOS
            // application does not change directory, so the branch below does
            // not touch them.
            self.goto(path);
        } else if self.open_files
            && let Err(err) = open::that(&path)
        {
            self.toast(format!("Could not open \"{name}\": {err}"), Severity::Warn);
        }
    }

    pub fn leave(&mut self) {
        // The parent of a single-component relative path (`fm .`) is the empty
        // path, which is not a directory: without the filter, leaving would
        // strand the application on an empty listing it can no longer come
        // back from.
        let parent = self.cwd.parent().filter(|p| !p.as_os_str().is_empty());
        let Some(parent) = parent.map(PathBuf::from) else { return };
        let from = self.cwd.clone();
        self.goto(parent);
        // The cursor lands on the folder that has just been left.
        if self.select_path(&from) {
            self.update_preview();
            self.request_visible_sizes();
        }
    }

    pub fn goto(&mut self, dir: PathBuf) {
        // Cancels the in-flight scans of the directory we are leaving behind.
        self.sizes.bump_generation();
        self.marks.clear();
        self.last_query = None;
        self.cwd = dir;
        self.reload();
    }

    /// The automatic ascent of spec §11: if `cwd` no longer exists, it goes up
    /// to the first ancestor that does, and says so. Without this, a folder
    /// deleted from outside left an empty column, with no message, and the
    /// only way out was to guess that `h` had to be pressed.
    fn ascend_if_gone(&mut self) {
        if self.cwd.is_dir() {
            return;
        }
        let gone = name_of(&self.cwd);
        let mut cursor = self.cwd.parent().map(Path::to_path_buf);
        while let Some(p) = cursor {
            // The parent of a single-component relative path is the empty
            // path: there is nowhere left to go up to (same case as in
            // `leave`).
            if p.as_os_str().is_empty() {
                return;
            }
            if p.is_dir() {
                // The directory changes, with everything that implies: the
                // marks and the query belonged to a folder that is no longer
                // there, and the in-flight scans are of no use either.
                self.sizes.bump_generation();
                self.marks.clear();
                self.last_query = None;
                self.cwd = p;
                self.toast(
                    format!(
                        "\"{gone}\" no longer exists · moving up to {}",
                        format::tilde(&self.cwd)
                    ),
                    Severity::Warn,
                );
                return;
            }
            cursor = p.parent().map(Path::to_path_buf);
        }
    }

    /// Rereads `cwd` and the parent, rebuilds the filter and requests the
    /// sizes of what is visible.
    pub fn reload(&mut self) {
        let previous = self.selected().map(|e| e.path.clone());
        // Spec §11: if `cwd` has stopped existing under our feet —it is
        // deleted from another terminal, the volume is unmounted— it moves up
        // on its own to the first ancestor still there. Before reading, so
        // that the one read is already the right one.
        self.ascend_if_gone();
        // An unreadable directory is a normal case, not a failure. But it is
        // not an empty folder either, and that is how it looked: the reason is
        // kept so that the middle column can say it (spec §11).
        let listed = listing::read_dir(&self.cwd, &self.opts);
        self.listing_error = listed.as_ref().err().map(reason_for);
        self.entries = listed.unwrap_or_default();
        self.filtered = (0..self.entries.len()).collect();
        // `read_dir` sorts without knowing about sizes —it is handed
        // `|_| None`, because it does not know the cache—, so with sorting by
        // size on it leaves the listing in alphabetical order even when the
        // sizes are already computed. And nobody fixed it afterwards:
        // `SizeService::request` skips whatever is already cached, so no
        // `AppEvent::Size` that would trigger a resort arrived either. It is
        // resorted here, against the cache, as soon as it is reread.
        // `filtered` is the identity at this point, so its indices still hold;
        // the cursor is anchored by path again a few lines below.
        listing::sort_entries(&mut self.entries, &self.opts, |p| self.sizes.get(p).bytes());

        self.parent_entries = match self.cwd.parent() {
            Some(p) => listing::read_dir(p, &self.opts).unwrap_or_default(),
            None => Vec::new(),
        };
        // The parent column is sorted by the same criterion and against the
        // same cache: otherwise it would show an order different from the one
        // that very folder will have as soon as it is entered.
        listing::sort_entries(&mut self.parent_entries, &self.opts, |p| self.sizes.get(p).bytes());
        self.parent_cursor = self
            .parent_entries
            .iter()
            .position(|e| e.path == self.cwd)
            .unwrap_or(0);

        // The cursor is anchored to the path, not to the index: that way
        // resorting by size does not make it jump to another item.
        self.cursor = previous
            .and_then(|p| self.filtered.iter().position(|i| self.entries[*i].path == p))
            .unwrap_or(0);
        self.clamp_cursor();
        self.update_preview();
        self.request_visible_sizes();
    }

    /// Only the sizes of what is on screen are requested, plus a margin.
    /// Entering a folder with five hundred subfolders must not fire five
    /// hundred scans.
    pub fn request_visible_sizes(&mut self) {
        let start = self.cursor.saturating_sub(SIZE_MARGIN);
        let end = (self.cursor + self.viewport + SIZE_MARGIN).min(self.filtered.len());
        let pending: Vec<PathBuf> = self.filtered[start.min(end)..end]
            .iter()
            .map(|i| &self.entries[*i])
            .filter(|e| e.is_dir())
            .map(|e| e.path.clone())
            .collect();
        self.sizes.request(&pending);
    }

    /// Resorts with the current criterion leaving the cursor on the same item:
    /// the list reorganizes under the cursor, not the other way round.
    pub(super) fn resort(&mut self) {
        let previous = self.selected().map(|e| e.path.clone());
        // With a search filter on, `filtered` is a subset: it is saved by
        // path, because resorting `entries` invalidates the indices, and it is
        // laid over the new order again. Without it, `s` with a filter on
        // would wipe it out, and it is enough for a size to arrive late —the
        // `Size` event resorts— to lose it without a single key having been
        // pressed.
        let visible: Option<HashSet<PathBuf>> =
            self.filter_active().then(|| self.visible_paths().into_iter().collect());

        listing::sort_entries(&mut self.entries, &self.opts, |p| self.sizes.get(p).bytes());

        let all = 0..self.entries.len();
        self.filtered = match &visible {
            Some(paths) => all.filter(|i| paths.contains(&self.entries[*i].path)).collect(),
            None => all.collect(),
        };
        if let Some(p) = previous {
            self.select_path(&p);
        }
        self.clamp_cursor();
        self.update_preview();
        self.request_visible_sizes();
    }

    /// `true` if the middle column is not the whole listing in its natural
    /// order, that is: there is a search filter on.
    fn filter_active(&self) -> bool {
        self.filtered.iter().copied().ne(0..self.entries.len())
    }

    /// The paths of the middle column, in the order they are seen in. It is
    /// the stable way of saving it: the indices stop being valid as soon as
    /// `entries` is resorted.
    pub(super) fn visible_paths(&self) -> Vec<PathBuf> {
        self.filtered.iter().filter_map(|i| self.entries.get(*i)).map(|e| e.path.clone()).collect()
    }

    /// Puts the cursor on `path` if it is still visible. Returns whether it
    /// was found.
    pub(super) fn select_path(&mut self, path: &Path) -> bool {
        let found = self
            .filtered
            .iter()
            .position(|i| self.entries.get(*i).is_some_and(|e| e.path == path));
        if let Some(i) = found {
            self.cursor = i;
        }
        found.is_some()
    }

    pub(super) fn set_cursor(&mut self, i: usize) {
        self.cursor = i;
        self.clamp_cursor();
        self.update_preview();
        self.request_visible_sizes();
    }

    pub(super) fn clamp_cursor(&mut self) {
        let last = self.filtered.len().saturating_sub(1);
        if self.cursor > last {
            self.cursor = last;
        }
    }

    pub(super) fn mark_all(&mut self) {
        for i in &self.filtered {
            if let Some(e) = self.entries.get(*i) {
                self.marks.insert(e.path.clone());
            }
        }
    }

    /// Requests recomputing the preview of the item under the cursor. It does
    /// not compute it right away: it only marks the moment of the request, and
    /// it is `on_event` that really resolves it after `PREVIEW_DEBOUNCE`
    /// without a more recent request arriving.
    pub(super) fn update_preview(&mut self) {
        self.preview_pending_since = Some(Instant::now());
    }
}
