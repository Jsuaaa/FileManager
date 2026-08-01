// --- File operations --------------------------------------------------------
//
// This block is the only one in the application that can reach `fs::ops`, and
// it has a single gate: [`App::confirm`], which is only ever reached from
// `on_key_modal` with an accepted `Enter`. The keys of the normal view (`a`,
// `A`, `r`, `p`, `d`, `D`) build the dialog and stop there.
//
// `x` and `y` are here without going through the gate, and they can be because
// neither of them changes anything: cutting only fills `App::clipboard` —what
// moves is `p`, already confirmed— and copying only hands the paths to the
// system pasteboard. They live in this file for being what they are, the two
// that read `targets()` and answer in a toast; what they do not have is
// anything to undo.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::Instant;

use crate::config::{DIALOG_LIST_MAX, PROGRESS_THROTTLE};
use crate::event::AppEvent;
use crate::fs::format;
use crate::fs::ops;
use crate::pasteboard;

use super::App;
use super::state::{Cut, Modal, Mode, PendingAction, Severity};
// `text` also comes in as a whole, not item by item, because `items` has the
// same name as several local variables of this file, and a function and a
// value share a namespace: `text::items(n)` is what avoids the collision.
use super::text::{self, cursor_before_extension, name_of};

/// The work that a separate thread is going to run over a batch of paths. It
/// is what is left of an **already confirmed** `PendingAction`: building one
/// is only possible from [`App::confirm`].
enum Job {
    Move { dest: PathBuf },
    Trash,
    Delete,
}

// The dialogs of the five operations, the gate that authorizes them and the
// thread that runs them.
impl App {
    /// `r`: asks for the new name. The buffer starts out with the current one
    /// and the cursor right before the extension, which is where one writes
    /// almost always.
    pub(super) fn ask_rename(&mut self) {
        let Some(e) = self.selected() else { return };
        let (path, name) = (e.path.clone(), e.name.clone());
        self.mode = Mode::Modal(Modal::Input {
            title: format!("Rename \"{name}\""),
            cursor: cursor_before_extension(&name),
            buffer: name,
            action: PendingAction::Rename(path),
        });
    }

    /// `a`: asks for the name of the new entry. The buffer starts out empty
    /// —unlike renaming there is nothing to correct here— and `Tab` fills in
    /// the extension, which is `on_key_modal`'s job.
    pub(super) fn ask_create(&mut self) {
        self.mode = Mode::Modal(Modal::Input {
            title: "New file".to_string(),
            buffer: String::new(),
            cursor: 0,
            action: PendingAction::Create(self.cwd.clone()),
        });
    }

    /// `A`: asks for the name of the new folder. It is `ask_create`'s twin
    /// except in the action it leaves pending, and that difference is exactly
    /// what it is for: `Tab` cycles extensions over a `Create` and only over a
    /// `Create`, so the folder dialog never offers ".md".
    pub(super) fn ask_create_dir(&mut self) {
        self.mode = Mode::Modal(Modal::Input {
            title: "New folder".to_string(),
            buffer: String::new(),
            cursor: 0,
            action: PendingAction::CreateDir(self.cwd.clone()),
        });
    }

    /// `x`: saves the targets in the clipboard. It does not touch the disk;
    /// what moves is `p`, and only after it has been confirmed.
    pub(super) fn cut(&mut self) {
        let items = self.targets();
        if items.is_empty() {
            self.toast("Nothing to cut", Severity::Warn);
            return;
        }
        let n = items.len();
        self.clipboard = Some(Cut { items, origin: self.cwd.clone() });
        self.marks.clear();
        // "cut" is invariable, so only the figure changes with the count.
        self.toast(format!("{n} cut · p to paste here"), Severity::Info);
    }

    /// `y`: hands the targets to the system pasteboard, the way a ⌘C in
    /// Finder does. It opens no dialog because it changes nothing: the paths
    /// are read and given away, and the disk is left exactly as it was.
    pub(super) fn copy_to_pasteboard(&mut self) {
        let items = self.targets();
        if items.is_empty() {
            self.toast("Nothing to copy", Severity::Warn);
            return;
        }
        // The marks are deliberately NOT cleared, and that is the difference
        // with `cut`: cutting consumes what it took —`p` moves it, and the
        // marks would be left pointing at paths that are no longer there—
        // while copying consumes nothing and leaves the same selection ready
        // for whatever is done with it next.
        match pasteboard::copy_files(&items) {
            Ok(n) => {
                // The figure that goes in the toast is the one that came back,
                // never `items.len()`: `copy_files` leaves out what is no
                // longer on disk, and a copy that quietly dropped one would
                // otherwise look exactly like a copy that took everything.
                let missing = items.len().saturating_sub(n);
                let mut summary = format!("{n} copied to the clipboard");
                if missing > 0 {
                    summary.push_str(&format!(", {missing} no longer on disk"));
                }
                let severity = if missing == 0 { Severity::Info } else { Severity::Warn };
                self.toast(summary, severity);
            }
            // Not being able to copy is an inconvenience and nothing more
            // —nothing was going to change— so it gets said and no more, which
            // is the same treatment `t` gives a terminal that will not open.
            Err(err) => self.toast(format!("Could not copy: {err}"), Severity::Warn),
        }
    }

    /// `p`: the paste confirmation, with source, destination and how many.
    pub(super) fn ask_paste(&mut self) {
        let Some(cut) = self.clipboard.clone() else {
            self.toast("Nothing has been cut", Severity::Warn);
            return;
        };
        if cut.origin == self.cwd {
            // `ops::move_one` would treat this as a success that moves
            // nothing, and the summary would say "3 moved" without a single
            // one having been moved.
            self.toast("Source and destination are the same folder", Severity::Warn);
            return;
        }
        // Both labels are padded up to the same column so that the source and
        // the destination line up one below the other.
        let body = vec![
            format!("From  {}", format::tilde(&cut.origin)),
            format!("To    {}", format::tilde(&self.cwd)),
            String::new(),
            text::items(cut.items.len()),
        ];
        self.mode = Mode::Modal(Modal::Confirm {
            title: "Move here".to_string(),
            body,
            action: PendingAction::Paste { items: cut.items, dest: self.cwd.clone() },
            severity: Severity::Warn,
        });
    }

    /// `d`: the Trash confirmation, listing what is going and how big it is.
    pub(super) fn ask_trash(&mut self) {
        let items = self.targets();
        if items.is_empty() {
            return;
        }
        self.mode = Mode::Modal(Modal::Confirm {
            title: "Move to Trash".to_string(),
            body: self.describe(&items),
            action: PendingAction::Trash(items),
            severity: Severity::Warn,
        });
    }

    /// `D`: permanent deletion. It is the only operation that does not take a
    /// key as consent: the exact name of the item has to be typed, or the word
    /// "delete" when there are several. It is also the most destructive of the
    /// four, so the body names every item with its size exactly like
    /// `ask_trash` does: a count without names is not really asking for
    /// consent.
    pub(super) fn ask_delete_permanent(&mut self) {
        let items = self.targets();
        let Some(first) = items.first() else { return };
        let (title, expected) = if items.len() == 1 {
            ("PERMANENT deletion".to_string(), name_of(first))
        } else {
            (
                format!("PERMANENT deletion of {}", text::items(items.len())),
                "delete".to_string(),
            )
        };
        let body = self.describe(&items);
        self.mode = Mode::Modal(Modal::TypeToConfirm {
            title,
            body,
            expected,
            buffer: String::new(),
            action: PendingAction::DeletePermanent(items),
        });
    }

    /// The only gate towards `fs::ops`. It is reached exclusively from
    /// `on_key_modal`, with an `Enter` already accepted on the dialog that
    /// describes the action.
    pub(super) fn confirm(&mut self) {
        let Mode::Modal(modal) = &self.mode else { return };
        let (action, typed) = match modal {
            Modal::Confirm { action, .. } => (action.clone(), None),
            Modal::Input { action, buffer, .. } => (action.clone(), Some(buffer.clone())),
            Modal::TypeToConfirm { action, .. } => (action.clone(), None),
            // Progress, Report and Help carry no pending action.
            _ => return,
        };
        self.mode = Mode::Normal;

        match (action, typed) {
            // Renaming is instantaneous: no thread and no progress bar.
            (PendingAction::Rename(path), Some(new_name)) => self.rename_now(&path, &new_name),
            // Unreachable: a `Rename` is only built by `ask_rename`, and
            // always inside an `Input`, which does carry text.
            (PendingAction::Rename(_), None) => {}
            (PendingAction::Paste { items, dest }, _) => {
                // What was cut is consumed when pasting it: leaving it in
                // place would invite pasting some paths that no longer exist
                // all over again.
                self.clipboard = None;
                let n = items.len();
                self.spawn_op(
                    Job::Move { dest },
                    items,
                    format!("Moving {}…", text::items(n)),
                    "moved",
                );
            }
            // Creating goes through the same door as the other four: `a`
            // only opens the dialog, and this is the single place that can
            // reach `fs::ops`.
            (PendingAction::Create(dir), Some(name)) => self.create_now(&dir, &name),
            // Unreachable: a `Create` is only built by `ask_create`, and
            // always inside an `Input`, which does carry text.
            (PendingAction::Create(_), None) => {}
            // A folder is that same `create` with the trailing slash that asks
            // for one. `A` exists to keep that rule out of the head of whoever
            // is creating a folder, not to be a second way of creating things:
            // from here on it is the very same code path.
            (PendingAction::CreateDir(dir), Some(name)) => {
                self.create_now(&dir, &as_folder(&name));
            }
            // Unreachable for the same reason as `Create`: a `CreateDir` is
            // only built by `ask_create_dir`, and always inside an `Input`.
            (PendingAction::CreateDir(_), None) => {}
            (PendingAction::Trash(items), _) => {
                let n = items.len();
                self.spawn_op(
                    Job::Trash,
                    items,
                    format!("Moving {} to Trash…", text::items(n)),
                    "moved to Trash",
                );
            }
            // Scaffolding: no key builds either of these two yet. Task 5 wires
            // them, and only then does `t` stop opening a tab.
            (PendingAction::RunCommand(_), _) => todo!("task 5"),
            (PendingAction::OpenTerminal { .. }, _) => todo!("task 5"),
            (PendingAction::DeletePermanent(items), _) => {
                let n = items.len();
                self.spawn_op(
                    Job::Delete,
                    items,
                    format!("Deleting {}…", text::items(n)),
                    "deleted",
                );
            }
        }
    }

    fn rename_now(&mut self, path: &Path, new_name: &str) {
        match ops::rename(path, new_name) {
            Ok(dest) => {
                self.sizes.invalidate(path);
                self.sizes.invalidate(&self.cwd);
                self.marks.remove(path);
                self.reload();
                if self.select_path(&dest) {
                    self.update_preview();
                    self.request_visible_sizes();
                }
                self.toast(format!("Renamed to \"{}\"", name_of(&dest)), Severity::Info);
            }
            Err(err) => self.toast(format!("Could not rename: {err}"), Severity::Danger),
        }
    }

    /// Launches the job on a separate thread and leaves the progress bar up.
    /// The thread reports through the channel (`OpProgress` / `OpDone`) and it
    /// is `on_event` that collects the result, so the interface keeps
    /// responding while a big tree is being copied.
    fn spawn_op(&mut self, job: Job, items: Vec<PathBuf>, running: String, participle: &str) {
        let tx = self.tx.clone();
        let label = participle.to_string();
        self.mode = Mode::Modal(Modal::Progress { label: running, done: 0, total: 0 });
        self.op = Some(thread::spawn(move || {
            let outcomes = match job {
                Job::Move { dest } => {
                    // `copy_tree` reports once per copied file: without this
                    // throttle, moving a tree of thousands would flood the
                    // channel with updates nobody gets to draw. The 100 % one
                    // always goes through, except when there were no bytes to
                    // count and every update would be "0 of 0".
                    let mut last: Option<Instant> = None;
                    let mut sink = |done: u64, total: u64| {
                        let due = last.is_none_or(|t| t.elapsed() >= PROGRESS_THROTTLE);
                        if due || (total > 0 && done >= total) {
                            last = Some(Instant::now());
                            let _ = tx.send(AppEvent::OpProgress { done, total });
                        }
                    };
                    ops::move_items(&items, &dest, &mut sink)
                }
                Job::Trash => ops::trash(&items),
                Job::Delete => ops::delete_permanent(&items),
            };
            let _ = tx.send(AppEvent::OpDone { outcomes, label });
        }));
    }

    /// One line per item —name and size— for the body of a dialog: it is what
    /// the user reads while deciding whether to destroy something. The list is
    /// cut at `DIALOG_LIST_MAX` so that the dialog still fits on the screen.
    fn describe(&self, paths: &[PathBuf]) -> Vec<String> {
        let mut lines: Vec<String> = paths
            .iter()
            .take(DIALOG_LIST_MAX)
            .map(|p| {
                let slash = if self.is_dir(p) { "/" } else { "" };
                format!("{}{slash}  ({})", name_of(p), self.size_of(p))
            })
            .collect();
        if paths.len() > DIALOG_LIST_MAX {
            lines.push(format!("… and {} more", paths.len() - DIALOG_LIST_MAX));
        }
        lines
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.entries.iter().any(|e| e.path == path && e.is_dir())
    }

    /// The size shown next to the name in a dialog. A folder's may not be
    /// computed yet; better to say "folder" than to show the dot with which
    /// the list draws a pending size.
    fn size_of(&self, path: &Path) -> String {
        match self.entries.iter().find(|e| e.path == path) {
            Some(e) if !e.is_dir() => format::size(e.len),
            Some(_) => self
                .sizes
                .get(path)
                .bytes()
                .map_or_else(|| "folder".to_string(), format::size),
            None => "?".to_string(),
        }
    }

    /// Creates the entry the "New file" dialog asked for, puts the cursor on
    /// it and says so. Instantaneous, like renaming: no thread and no progress
    /// bar.
    fn create_now(&mut self, dir: &Path, name: &str) {
        match ops::create(dir, name) {
            Ok(path) => {
                // The folder has one entry more, so its computed size is no
                // longer the right one; `invalidate` takes the ancestors —`cwd`
                // among them— along with it.
                self.sizes.invalidate(&path);
                self.reload();
                if self.select_path(&visible_ancestor(&path, dir)) {
                    self.update_preview();
                    self.request_visible_sizes();
                }
                // What is echoed back is the name as it was typed, not the one
                // of the created entry: with "docs/notes.md" the second one
                // would be "notes.md" and would leave out precisely the part
                // that is worth confirming, which is where it went.
                self.toast(format!("Created \"{name}\""), Severity::Info);
            }
            Err(err) => self.toast(format!("Could not create: {err}"), Severity::Danger),
        }
    }

    /// Waits for the in-flight file operation to finish, if there is one.
    pub fn join_op(&mut self) {
        if let Some(h) = self.op.take() {
            let _ = h.join();
        }
    }
}

/// The name with the trailing slash that asks `ops::create` for a folder,
/// without a second one when it is already there. The doubled slash would work
/// —`create` trims every trailing one before splitting— but the toast echoes
/// back the name it was handed, and `Created "docs//"` is not what anybody
/// typed.
///
/// The empty name is left exactly as it is. It is refused either way, and
/// slashing it would answer `invalid name: "/"` to someone who typed nothing
/// at all, where the "New file" dialog answers `invalid name: ""` for the very
/// same gesture.
fn as_folder(name: &str) -> String {
    if name.is_empty() || name.ends_with('/') { name.to_string() } else { format!("{name}/") }
}

/// What the cursor lands on after creating: the new entry itself, or —when it
/// was made inside folders— the outermost of them, which is the one the middle
/// column shows. "docs/notes.md" leaves the cursor on "docs", which is where
/// the eye is going to look for what has just been created; the file is one
/// `l` away.
fn visible_ancestor(created: &Path, dir: &Path) -> PathBuf {
    match created.strip_prefix(dir).ok().and_then(|rest| rest.components().next()) {
        Some(first) => dir.join(first),
        None => created.to_path_buf(),
    }
}
