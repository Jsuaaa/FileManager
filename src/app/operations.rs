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
//
// The command that `t` runs is under the very same gate, and it is worth
// saying why it is not an exception: a shell line can do everything the five
// operations do and a good deal more, so it reaches `command::spawn` from
// [`App::confirm`] and from nowhere else, after an `Enter` on the dialog that
// showed it. What is different is that here the text of the dialog **is** the
// action — there is no summary to read, because what gets read is the command
// exactly as it is going to run.

use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Instant;

use crate::command::{self, Finish, Output};
use crate::config::{DIALOG_LIST_MAX, PROGRESS_THROTTLE};
use crate::event::AppEvent;
use crate::fs::format;
use crate::fs::ops;
use crate::pasteboard;
use crate::terminal::{self, Opened, Placement};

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

/// The three answers of the dialog `T` and `C` open: the key that picks each
/// one, the row it draws, and where the terminal ends up.
///
/// One list and not three: the rows on screen, the keys `on_key_modal` accepts
/// and the placement `confirm` reads all come out of here, so an option cannot
/// end up drawn with nothing behind it —or answer to a key the dialog never
/// offered—. The keys are the ones the program already navigates with: `l` goes
/// right and `j` goes down everywhere else in it, so there is no second
/// vocabulary to learn.
const TERMINAL_PLACEMENTS: [(char, &str, Placement); 3] = [
    ('t', "new tab", Placement::Tab),
    ('l', "split right", Placement::SplitRight),
    ('j', "split down", Placement::SplitDown),
];

/// The command that is running right now, as much of it as `Esc` needs to
/// reach.
///
/// Both halves are shared with the thread waiting in `command::collect` and
/// neither is a copy: killing a `Child` of our own would leave the one that is
/// really being waited on running, and a flag of our own would never be seen by
/// the code that has to tell a kill of ours from a crash of its own.
pub(super) struct RunningCommand {
    child: Arc<Mutex<Child>>,
    cancelled: Arc<AtomicBool>,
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

    /// `t`: asks for the command to run in the folder of the middle column.
    /// The buffer starts out empty —there is nothing to correct, and a command
    /// suggested by the program is one nobody read before pressing Enter— and
    /// what gets typed goes nowhere until [`App::confirm`] sends it off.
    pub(super) fn ask_run_command(&mut self) {
        self.mode = Mode::Modal(Modal::Input {
            title: "Run command".to_string(),
            buffer: String::new(),
            cursor: 0,
            action: PendingAction::RunCommand(self.cwd.clone()),
        });
    }

    /// `T` and `C`: asks where the terminal goes. One question and one key,
    /// which is the whole reason it is asked at all instead of being fixed:
    /// working with Claude Code beside the file manager means a split of the
    /// tab already open, and reading a file in a tab of its own means a tab.
    ///
    /// The command comes in already resolved —`None` for `T`, whatever
    /// `claude_command()` answers for `C`— so that this one dialog serves both
    /// keys and the choice of destination is the only thing it asks about.
    pub(super) fn ask_terminal(&mut self, title: &str, command: Option<String>) {
        self.mode = Mode::Modal(Modal::Choice {
            title: title.to_string(),
            options: TERMINAL_PLACEMENTS
                .iter()
                .map(|(key, action, _)| (*key, (*action).to_string()))
                .collect(),
            picked: None,
            action: PendingAction::OpenTerminal { dir: self.cwd.clone(), command },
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
            // The key that was picked travels as the text an `Input` would
            // have carried, which is exactly what `picked` is for: the answer
            // reaches this gate through a channel that was already here, and
            // the signature of the only door that reaches the disk does not
            // grow a second one.
            Modal::Choice { action, picked, .. } => (action.clone(), picked.map(String::from)),
            // Progress, Running, Report and Help carry no pending action.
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
            // The command goes out from here and from nowhere else, through
            // the very gate the five operations go through: what was read in
            // the dialog is the line that runs.
            (PendingAction::RunCommand(dir), Some(command)) => self.run_command(&dir, &command),
            // Unreachable: a `RunCommand` is only built by `ask_run_command`,
            // and always inside an `Input`, which does carry text.
            (PendingAction::RunCommand(_), None) => {}
            (PendingAction::OpenTerminal { dir, command }, Some(picked)) => {
                self.open_terminal(&dir, command.as_deref(), &picked);
            }
            // Unreachable: an `OpenTerminal` is only built by `ask_terminal`,
            // and always inside a `Choice`, which writes the key it accepted
            // into `picked` before confirming.
            (PendingAction::OpenTerminal { .. }, None) => {}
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

    /// Starts the command the dialog of `t` was accepted with and leaves the
    /// "Running" box up. Like `spawn_op`, the work happens on a thread of its
    /// own and comes back through the channel (`CommandDone`): a build that
    /// takes three minutes must not stop the loop from drawing —or from
    /// answering the `Esc` that kills it—.
    fn run_command(&mut self, dir: &Path, command: &str) {
        // An accepted dialog with nothing written in it is not an order to run
        // anything. The shell would take it: `sh -lc ''` exits 0 without a
        // word, which lands as a "Done" indistinguishable from a command that
        // really did something. Whitespace goes the same way, because a line
        // of spaces is not a command either.
        if command.trim().is_empty() {
            self.toast("Nothing to run", Severity::Warn);
            return;
        }
        let child = match command::spawn(dir, command) {
            Ok(child) => child,
            // A command that will not even start is an inconvenience and
            // nothing more —nothing ran, nothing changed— so it gets said and
            // no more, the same treatment a terminal that will not open gets.
            Err(err) => {
                self.toast(format!("Could not run: {err}"), Severity::Warn);
                return;
            }
        };

        let child = Arc::new(Mutex::new(child));
        let cancelled = Arc::new(AtomicBool::new(false));
        self.command =
            Some(RunningCommand { child: Arc::clone(&child), cancelled: Arc::clone(&cancelled) });
        self.mode = Mode::Modal(Modal::Running { command: command.to_string(), frames: 0 });
        let tx = self.tx.clone();
        // Nobody keeps this handle, unlike `spawn_op`: what takes the box down
        // is the event, and there is no point in the application where waiting
        // for a command to end is the right thing to do. `collect` is called
        // once and only from here —it takes the pipes on the way in and never
        // waits for the child— so a second caller would find neither.
        thread::spawn(move || {
            let output = command::collect(&child, &cancelled);
            let _ = tx.send(AppEvent::CommandDone { output });
        });
    }

    /// `Esc` over the "Running" box: it kills the command that is running.
    ///
    /// What dies is the direct child, which is the shell, and **not
    /// necessarily what the shell had already started**: an `npm install` that
    /// had fanned out leaves grandchildren behind, and `sh -c 'a; b'` leaves
    /// `b` running. Killing the whole group takes `libc::kill(-pgid)` and an
    /// `unsafe` block, and this repository does not have a single one; the
    /// limit is written here and in the README, which is the opposite of being
    /// found out by surprise.
    ///
    /// The box is deliberately left up: it comes down when the report arrives,
    /// which is also what keeps that report from landing on top of whatever
    /// dialog had been opened in the meantime.
    pub(super) fn cancel_command(&mut self) {
        let Some(running) = &self.command else { return };
        // The flag first and the kill second, never the other way round.
        // `collect` comes back as soon as the child has exited and either it
        // was cancelled or both pipes closed, and the flag is what tells the
        // two apart: killing first opens the window where the loop sees a
        // process taken down by a signal with the flag still false, and
        // reports a command that crashed to whoever had just cancelled it.
        running.cancelled.store(true, Ordering::Relaxed);
        // Poisoning is ignored for the same reason `command::collect` ignores
        // it: what the mutex guards is a handle to a process, and a panic
        // somewhere else leaves it exactly as valid as it was. Refusing to
        // lock here would leave the command running with the box up and `Esc`
        // doing nothing at all.
        let mut child = running.child.lock().unwrap_or_else(PoisonError::into_inner);
        // A child that has already been reaped answers `Err` —`try_wait`
        // collects it as soon as it exits— and that is not worth reporting: it
        // means the command ended on its own between the keypress and this
        // line, and its report is already on its way.
        let _ = child.kill();
    }

    /// What `AppEvent::CommandDone` does: the box comes down and what the
    /// command left behind takes its place.
    pub(super) fn report_command(&mut self, output: Output) {
        self.command = None;
        // A command can do to the folder anything the five operations do, and
        // there is no telling which from here: a `mv`, a `rm`, a build that
        // writes into it. So the listing and the computed sizes stop being
        // trustworthy the moment it ends, whatever it was and however it went
        // —a command that failed may well have got halfway—. Without this the
        // column would go on showing what was there before it ran, which is
        // the very defect `OpDone` invalidates against.
        self.sizes.invalidate(&self.cwd);
        self.reload();

        let title = report_title(&output);
        // A command that ended well and wrote nothing gets a toast and no box:
        // opening an empty modal after a `chmod +x` is noise, and a box that
        // has to be dismissed after every command is a box nobody reads.
        if output.lines.is_empty() && output.status == Finish::Code(0) {
            self.mode = Mode::Normal;
            self.toast(title, Severity::Info);
            return;
        }
        self.mode = Mode::Modal(Modal::Report { title, lines: output.lines, scroll: 0 });
    }

    /// `T` and `C` once the destination has been picked, which is the only
    /// thing that was missing: the folder and the command were already decided
    /// when the dialog was opened.
    fn open_terminal(&mut self, dir: &Path, command: Option<&str>, picked: &str) {
        // Unreachable: `on_key_modal` only writes a key of the dialog's own
        // options into `picked`, and every one of them has a placement here.
        let Some(at) = placement_for(picked) else { return };
        // The flag is what keeps the suite from opening tabs on the desktop of
        // whoever runs it, the same reason `open_files` exists. It is checked
        // here and not on the key so that the dialog —which opens nothing— can
        // still be exercised by the tests.
        if !self.spawn_terminal {
            return;
        }
        match terminal::run_here(dir, command, at) {
            Ok(opened) => {
                if let Some(warning) = half_opened(opened) {
                    self.toast(warning, Severity::Warn);
                }
            }
            Err(err) => self.toast(format!("Could not open a terminal: {err}"), Severity::Warn),
        }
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

/// Where the key that was picked opens the terminal. `None` for a key that is
/// not one of the options, which is what makes this a lookup in
/// [`TERMINAL_PLACEMENTS`] and not a `match` written out again: an option can
/// only be drawn, accepted and honoured together.
fn placement_for(picked: &str) -> Option<Placement> {
    let key = picked.chars().next()?;
    TERMINAL_PLACEMENTS.iter().find(|(k, _, _)| *k == key).map(|(_, _, at)| *at)
}

/// The title of the report, which is where the status goes: the lines are what
/// the command wrote and say nothing about how it ended —a build that fails
/// prints the very same errors it prints when it goes on to recover from
/// them—. It doubles as the toast of a command that ended well and wrote
/// nothing, which is the whole of what there is to say about that one.
fn report_title(output: &Output) -> String {
    let mut title = match output.status {
        Finish::Code(0) => "Done".to_string(),
        Finish::Code(code) => format!("Failed · exit {code}"),
        // A signal is not a status, and calling it a failure with no number
        // would leave whoever reads it looking for an exit code that does not
        // exist. It is what a command taken down from outside —an OOM killer,
        // a `kill` from another terminal— leaves behind.
        Finish::Signal => "Killed by a signal".to_string(),
        // Not a failure of the command's: it was doing fine and `Esc` ended
        // it. What it had written by then is still in the report, which is
        // usually where the reason it was hanging is.
        Finish::Cancelled => "Cancelled".to_string(),
    };
    if output.truncated {
        // The cut goes in the title and not at the end of the lines: the
        // report scrolls, and a warning on the last row is one nobody reads
        // until they have gone past everything it was warning them about. A
        // listing cut in silence reads exactly like a complete one.
        title.push_str(" · output cut");
    }
    title
}

/// What has to be said about a terminal that did open, and `None` when it
/// opened exactly as it was asked to —which is when there is nothing to say
/// and a toast would only be one more thing to read—.
///
/// The two answers of [`Opened`] fail apart and are told apart: an
/// `FM_TERMINAL` with no `{cmd}` that is asked for a split loses the command
/// **and** comes out a tab, and keeping quiet about either one leaves whoever
/// pressed the key waiting for something that is not going to happen. Both are
/// kept short for that very case: joined they measure 88 columns, so the two
/// still fit on the toast line of a 90-column terminal instead of the second
/// one being clipped off the end.
///
/// The lost command goes first because it is the one that cannot be seen: a
/// split that came out a tab is on screen for anyone to notice, and a session
/// that never started looks exactly like one that is still loading.
fn half_opened(opened: Opened) -> Option<String> {
    let mut notes = Vec::new();
    if !opened.ran_command {
        notes.push("No {cmd} in FM_TERMINAL: the command did not run");
    }
    if !opened.as_placed {
        notes.push("Only Ghostty splits: it opened a tab");
    }
    if notes.is_empty() {
        return None;
    }
    Some(notes.join(" · "))
}

// What can be checked of the terminal dialog without opening a terminal: the
// integration suite runs with `spawn_terminal` off —a suite must not open
// windows on the desktop of whoever runs it— so the sentence built out of the
// two answers of `Opened` can only be read from in here.
#[cfg(test)]
mod tests {
    use unicode_width::UnicodeWidthStr;

    use super::*;

    #[test]
    fn a_terminal_that_opened_as_asked_says_nothing() {
        let opened = Opened { ran_command: true, as_placed: true };
        assert_eq!(half_opened(opened), None, "there is nothing to warn about");
    }

    #[test]
    fn a_split_that_came_out_a_tab_says_so() {
        let opened = Opened { ran_command: true, as_placed: false };
        let warning = half_opened(opened).expect("a split that came out a tab has to be said");
        assert!(warning.contains("tab"), "it says what it got: {warning}");
        assert!(!warning.contains("{cmd}"), "and not what did go right: {warning}");
    }

    /// The case the two answers exist for. Neither of the two can be swallowed
    /// —one leaves you waiting for a session that never started, the other
    /// leaves you looking for a pane that is not there— and both have to fit
    /// on the one line a toast gets.
    #[test]
    fn a_split_with_no_place_for_the_command_says_both_things() {
        let opened = Opened { ran_command: false, as_placed: false };
        let warning = half_opened(opened).expect("failing at both has to be said");
        assert!(warning.contains("{cmd}"), "the command that never ran: {warning}");
        assert!(warning.contains("tab"), "and the split that came out a tab: {warning}");
        assert!(
            warning.width() <= 89,
            "the two of them have to fit on the toast line of a 90-column terminal: {} columns",
            warning.width()
        );
    }

    #[test]
    fn every_option_of_the_dialog_has_somewhere_to_open() {
        for (key, action, at) in TERMINAL_PLACEMENTS {
            assert_eq!(
                placement_for(&key.to_string()),
                Some(at),
                "\"{key}\" ({action}) has to lead where its row says"
            );
        }
        assert_eq!(placement_for("z"), None, "and a key nobody offered leads nowhere");
    }
}
