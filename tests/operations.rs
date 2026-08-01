//! The operations that change the disk, and the dialogs that guard them.
//!
//! The property this suite watches over above any other: **nothing touches the
//! disk without the user having confirmed it first**. That is why each one of
//! the five operations —create, rename, paste, Trash and permanent deletion—
//! has its own `Esc` test here, checking that cancelling leaves the disk
//! exactly as it was.
//!
//! No test sends anything to the Trash for real: `trash::delete` moves the
//! file to `~/.Trash`, that is, OUTSIDE the `TempDir`, and a suite must not
//! leave leftovers in the trash of whoever runs it. What is checked of `d` is
//! that it opens the right dialog, with the names and sizes in sight and with
//! the exact pending action; that the Trash really works was checked by hand.
//! Everything else happens strictly inside a `TempDir`.
//!
//! `y` gets the same treatment, because the pasteboard is also outside the
//! `TempDir`: the tests of `y` are built so that `copy_files` refuses before
//! it clears anything, and the single one that does write says so on its own
//! doc comment and leaves a path inside a `TempDir` there. What ends up on the
//! pasteboard —the types, the paths, their order— is checked in
//! `tests/pasteboard.rs`, on a pasteboard of its own.
//!
//! `t` is the one key here that does run something for real, and on purpose:
//! what it runs is a shell line, and a stubbed shell would only prove that the
//! stub behaves like itself. It is not behind `spawn_terminal` for the same
//! reason —an `echo` opens no window on the desktop of whoever runs the suite—
//! and everything it writes lands inside its own `TempDir`. `T` and `C`, which
//! do open windows, stay behind the flag: what is checked of them is the
//! dialog, and that picking a destination with the flag off opens nothing.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, unbounded};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tempfile::TempDir;

use fm::app::{App, Flow, Modal, Mode, PendingAction, Severity};
use fm::event::AppEvent;

fn key(c: char) -> AppEvent {
    AppEvent::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
}
fn special(k: KeyCode) -> AppEvent {
    AppEvent::Key(KeyEvent::new(k, KeyModifiers::NONE))
}
/// An uppercase key as the terminal really delivers it, with the shift that
/// produced it: the key map has to go on reading nothing but the character.
fn shift(c: char) -> AppEvent {
    AppEvent::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::SHIFT))
}
fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        app.on_event(key(c));
    }
}

/// The receiver is returned next to the app because the operation threads
/// report through it: `complete` needs it.
fn app_in(dir: &Path) -> (App, Receiver<AppEvent>) {
    let (tx, rx) = unbounded();
    let mut app = App::new(dir.to_path_buf(), false, tx).unwrap();
    // The tests do not open system applications.
    app.open_files = false;
    // Nor terminal tabs: a suite must not open windows on the desktop of
    // whoever runs it.
    app.spawn_terminal = false;
    (app, rx)
}

/// Waits for the operation in flight to end and hands the app the events its
/// thread sent, exactly like the main loop in `main.rs` does. Without this
/// waiting point, checking the disk right after confirming would be a race
/// against a half-finished thread.
fn complete(app: &mut App, rx: &Receiver<AppEvent>) {
    app.join_op();
    while let Ok(ev) = rx.try_recv() {
        app.on_event(ev);
    }
}

/// Waits for the command in flight and hands the app the events its thread
/// sent, exactly like the main loop does. It waits on the channel and not on
/// the thread —nobody keeps that handle, because what takes the box down is
/// the event— and it is the point where the "Running" box becomes a report:
/// looking at the disk before it arrived would be racing a command that has
/// not finished.
fn complete_command(app: &mut App, rx: &Receiver<AppEvent>) {
    // A generous ceiling, and there so that a command that never ends fails
    // the test instead of hanging the suite with no explanation.
    while let Ok(ev) = rx.recv_timeout(Duration::from_secs(30)) {
        let done = matches!(ev, AppEvent::CommandDone { .. });
        app.on_event(ev);
        if done {
            return;
        }
    }
    panic!("the command never reported that it had finished");
}

/// The title and the lines of the report on screen, or a failure saying what
/// was there instead.
fn report(app: &App) -> (String, Vec<String>) {
    match &app.mode {
        Mode::Modal(Modal::Report { title, lines, .. }) => (title.clone(), lines.clone()),
        other => panic!("it should have opened the report: {other:?}"),
    }
}

fn toast_text(app: &App) -> String {
    app.toast.as_ref().map(|t| t.text.clone()).unwrap_or_default()
}

// --- Rename -----------------------------------------------------------------

#[test]
fn renaming_asks_for_confirmation_before_touching_the_disk() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("viejo.txt"), b"x").unwrap();

    let (mut app, _rx) = app_in(d.path());

    app.on_event(key('r'));
    match &app.mode {
        Mode::Modal(Modal::Input { buffer, cursor, .. }) => {
            assert_eq!(buffer, "viejo.txt");
            assert_eq!(*cursor, 5, "the cursor goes right before the extension");
        }
        _ => panic!("it should have opened the input modal"),
    }
    assert!(d.path().join("viejo.txt").exists(), "nothing has been touched yet");

    // From where the cursor starts, `Backspace` eats the name and leaves the
    // extension in place: that is what it is put there for. (The brief asked
    // for nine deletions and retyping the whole of "nuevo.txt"; with a
    // `Backspace` that respects the cursor —what the brief itself asks for in
    // its rule 6— the last four would have nothing to delete, so the right
    // gesture is five of them and typing just the name.)
    for _ in 0..5 {
        app.on_event(special(KeyCode::Backspace));
    }
    match &app.mode {
        Mode::Modal(Modal::Input { buffer, cursor, .. }) => {
            assert_eq!(buffer, ".txt");
            assert_eq!(*cursor, 0);
        }
        other => panic!("{other:?}"),
    }
    // And flush against the left margin it eats nothing forwards.
    app.on_event(special(KeyCode::Backspace));
    assert!(matches!(&app.mode, Mode::Modal(Modal::Input { buffer, .. }) if buffer == ".txt"));

    type_text(&mut app, "nuevo");
    app.on_event(special(KeyCode::Enter));

    assert!(d.path().join("nuevo.txt").exists());
    assert!(!d.path().join("viejo.txt").exists());
    assert!(matches!(app.mode, Mode::Normal));
}

#[test]
fn the_rename_cursor_respects_names_with_no_extension_and_hidden_ones() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join(".gitignore"), b"x").unwrap();
    fs::write(d.path().join("README"), b"x").unwrap();

    let (mut app, _rx) = app_in(d.path());
    // Show the hidden ones: ".gitignore" becomes the first, but the cursor
    // stays anchored to README, which is where it was. We go up.
    app.on_event(key('.'));
    app.on_event(key('g'));
    assert_eq!(app.selected().unwrap().name, ".gitignore");

    app.on_event(key('r'));
    match &app.mode {
        Mode::Modal(Modal::Input { buffer, cursor, .. }) => {
            assert_eq!(buffer, ".gitignore");
            assert_eq!(*cursor, 10, "the leading dot of a hidden entry is not an extension");
        }
        other => panic!("it should have opened the input modal: {other:?}"),
    }
    app.on_event(special(KeyCode::Esc));

    app.on_event(key('j'));
    assert_eq!(app.selected().unwrap().name, "README");
    app.on_event(key('r'));
    match &app.mode {
        Mode::Modal(Modal::Input { buffer, cursor, .. }) => {
            assert_eq!(buffer, "README");
            assert_eq!(*cursor, 6, "with no extension, the cursor goes to the end");
        }
        other => panic!("it should have opened the input modal: {other:?}"),
    }
}

#[test]
fn escape_cancels_the_rename_without_touching_the_disk() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (mut app, _rx) = app_in(d.path());
    app.on_event(key('r'));
    assert!(matches!(app.mode, Mode::Modal(Modal::Input { .. })), "the dialog opened");
    type_text(&mut app, "otro");
    app.on_event(special(KeyCode::Esc));

    assert!(matches!(app.mode, Mode::Normal));
    assert!(d.path().join("a.txt").exists(), "the file keeps its name");
    let left: Vec<String> = fs::read_dir(d.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(left, vec!["a.txt"], "and no other one has appeared");
}

// --- Creating ---------------------------------------------------------------

#[test]
fn creating_asks_first_and_tab_picks_the_extension() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());

    app.on_event(key('a'));
    match &app.mode {
        Mode::Modal(Modal::Input { title, buffer, cursor, action }) => {
            assert_eq!(title, "New file");
            assert_eq!(buffer, "", "the buffer starts out empty: there is nothing to correct");
            assert_eq!(*cursor, 0);
            match action {
                PendingAction::Create(dir) => assert_eq!(dir.as_path(), d.path()),
                other => panic!("it should be creating inside cwd: {other:?}"),
            }
        }
        other => panic!("it should have opened the input modal: {other:?}"),
    }

    type_text(&mut app, "notes");
    app.on_event(special(KeyCode::Tab));
    match &app.mode {
        Mode::Modal(Modal::Input { buffer, cursor, .. }) => {
            assert_eq!(buffer, "notes.md", "Tab adds the first extension of the list");
            assert_eq!(*cursor, 5, "and leaves the cursor right before the dot");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 0, "nothing has been created yet");

    app.on_event(special(KeyCode::Enter));

    assert!(d.path().join("notes.md").is_file(), "the file is on disk with the chosen extension");
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.selected().unwrap().name, "notes.md", "and the cursor is sitting on it");
    assert_eq!(toast_text(&app), "Created \"notes.md\"");
}

#[test]
fn tab_goes_round_the_list_of_extensions() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());

    app.on_event(key('a'));
    type_text(&mut app, "notes");
    let mut seen = Vec::new();
    for _ in 0..13 {
        app.on_event(special(KeyCode::Tab));
        match &app.mode {
            Mode::Modal(Modal::Input { buffer, .. }) => seen.push(buffer.clone()),
            other => panic!("{other:?}"),
        }
    }

    assert_eq!(&seen[..3], ["notes.md", "notes.txt", "notes.rs"], "each Tab swaps it for the next one");
    assert_eq!(seen[12], "notes.md", "and the list wraps around: {seen:?}");
    assert!(
        seen.iter().all(|b| b.matches('.').count() == 1),
        "the extension is swapped, never piled up: {seen:?}"
    );
}

/// `Tab` belongs to the creation dialog. In the rename one the name already
/// carries the extension of its file, and swapping it for the next one on a
/// list is not what anybody was asking for by pressing Tab.
#[test]
fn tab_does_nothing_in_the_rename_dialog() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (mut app, _rx) = app_in(d.path());
    app.on_event(key('r'));
    app.on_event(special(KeyCode::Tab));

    match &app.mode {
        Mode::Modal(Modal::Input { buffer, cursor, .. }) => {
            assert_eq!(buffer, "a.txt", "the name has not been touched");
            assert_eq!(*cursor, 1, "nor the cursor");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn escape_cancels_the_creation_without_touching_the_disk() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());

    app.on_event(key('a'));
    type_text(&mut app, "notes");
    app.on_event(special(KeyCode::Tab));
    app.on_event(special(KeyCode::Esc));

    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 0, "the folder is still empty");
}

#[test]
fn a_trailing_slash_creates_a_folder() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());

    app.on_event(key('a'));
    type_text(&mut app, "docs/");
    app.on_event(special(KeyCode::Enter));

    assert!(d.path().join("docs").is_dir(), "the trailing slash is what asks for a folder");
    assert_eq!(app.selected().unwrap().name, "docs");
    assert_eq!(toast_text(&app), "Created \"docs/\"");
}

/// `docs/notes.md` creates the two of them, and the cursor lands on the one
/// that the middle column really shows, which is the folder: the file is one
/// `l` away.
#[test]
fn creating_inside_a_folder_that_does_not_exist_makes_it_on_the_way() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());

    app.on_event(key('a'));
    type_text(&mut app, "docs/notes.md");
    app.on_event(special(KeyCode::Enter));

    assert!(d.path().join("docs/notes.md").is_file());
    assert_eq!(app.selected().unwrap().name, "docs", "the cursor lands on what can be seen");
    assert_eq!(toast_text(&app), "Created \"docs/notes.md\"");
}

#[test]
fn creating_over_a_name_that_is_taken_says_so_and_touches_nothing() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("notes.md"), b"content worth keeping").unwrap();

    let (mut app, _rx) = app_in(d.path());
    app.on_event(key('a'));
    type_text(&mut app, "notes.md");
    app.on_event(special(KeyCode::Enter));

    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(
        fs::read(d.path().join("notes.md")).unwrap(),
        b"content worth keeping",
        "what was already there has not been emptied out"
    );
    assert!(
        toast_text(&app).starts_with("Could not create"),
        "and it says why: {}",
        toast_text(&app)
    );
}

// --- Creating a folder ------------------------------------------------------

#[test]
fn the_new_folder_dialog_asks_first_and_creates_nothing() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());

    app.on_event(shift('A'));
    match &app.mode {
        Mode::Modal(Modal::Input { title, buffer, cursor, action }) => {
            assert_eq!(title, "New folder");
            assert_eq!(buffer, "", "the buffer starts out empty: there is nothing to correct");
            assert_eq!(*cursor, 0);
            match action {
                PendingAction::CreateDir(dir) => assert_eq!(dir.as_path(), d.path()),
                other => panic!("it should be creating inside cwd: {other:?}"),
            }
        }
        other => panic!("it should have opened the input modal: {other:?}"),
    }

    type_text(&mut app, "docs");
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 0, "nothing has been created yet");
}

#[test]
fn escape_cancels_the_new_folder_without_touching_the_disk() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());

    app.on_event(shift('A'));
    type_text(&mut app, "docs");
    app.on_event(special(KeyCode::Esc));

    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 0, "the folder is still empty");
}

/// The whole reason `A` exists: the name is typed with no slash and what comes
/// out is a folder, not a file. The rule stops being something to remember.
#[test]
fn the_new_folder_dialog_creates_a_folder_out_of_a_bare_name() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());

    app.on_event(shift('A'));
    type_text(&mut app, "docs");
    app.on_event(special(KeyCode::Enter));

    assert!(d.path().join("docs").is_dir(), "a folder, and not a file called \"docs\"");
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.selected().unwrap().name, "docs", "and the cursor is sitting on it");
    assert_eq!(toast_text(&app), "Created \"docs/\"");
}

/// A slash typed out of habit changes nothing: the dialog already knew it was
/// making a folder, and the toast does not echo back a doubled slash.
#[test]
fn a_slash_typed_in_the_new_folder_dialog_is_not_doubled() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());

    app.on_event(shift('A'));
    type_text(&mut app, "docs/");
    app.on_event(special(KeyCode::Enter));

    assert!(d.path().join("docs").is_dir());
    assert_eq!(toast_text(&app), "Created \"docs/\"");
}

/// What `A` inherits from `ops::create` for free: a whole branch in one
/// keypress. The cursor lands on the outermost one, which is the one the
/// middle column really shows.
#[test]
fn the_new_folder_dialog_makes_the_folders_on_the_way() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());

    app.on_event(shift('A'));
    type_text(&mut app, "docs/2026/january");
    app.on_event(special(KeyCode::Enter));

    assert!(d.path().join("docs/2026/january").is_dir(), "the three of them, in a single keypress");
    assert_eq!(app.selected().unwrap().name, "docs", "the cursor lands on what can be seen");
    assert_eq!(toast_text(&app), "Created \"docs/2026/january/\"");
}

/// `Tab` picks extensions in the dialog that makes files and only in it:
/// offering ".md" where only folders are made is not what anybody was asking
/// for by pressing it. The other half of this is
/// `creating_asks_first_and_tab_picks_the_extension`, which watches that the
/// file dialog goes on doing it.
#[test]
fn tab_adds_no_extension_in_the_new_folder_dialog() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());

    app.on_event(shift('A'));
    type_text(&mut app, "notes");
    app.on_event(special(KeyCode::Tab));
    match &app.mode {
        Mode::Modal(Modal::Input { buffer, cursor, .. }) => {
            assert_eq!(buffer, "notes", "the name has not been touched");
            assert_eq!(*cursor, 5, "nor the cursor");
        }
        other => panic!("{other:?}"),
    }

    app.on_event(special(KeyCode::Enter));
    assert!(d.path().join("notes").is_dir(), "and what gets made is a folder called \"notes\"");
}

/// An empty name creates nothing and says why, in the same words the "New
/// file" dialog uses for the very same gesture: the slash `A` adds is not
/// added to a name that is not there.
#[test]
fn an_empty_name_creates_no_folder_and_says_so() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());

    app.on_event(shift('A'));
    app.on_event(special(KeyCode::Enter));

    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 0, "the folder is still empty");
    assert_eq!(toast_text(&app), "Could not create: invalid name: \"\"");
}

/// `..` is not a way out of the folder being looked at: the same rule that
/// refuses that name when renaming refuses it here, and nothing appears
/// anywhere.
#[test]
fn a_folder_named_dot_dot_creates_nothing() {
    let d = TempDir::new().unwrap();
    let inside = d.path().join("here");
    fs::create_dir(&inside).unwrap();

    let (mut app, _rx) = app_in(&inside);
    app.on_event(shift('A'));
    type_text(&mut app, "..");
    app.on_event(special(KeyCode::Enter));

    assert_eq!(fs::read_dir(&inside).unwrap().count(), 0, "nothing inside");
    assert_eq!(
        fs::read_dir(d.path()).unwrap().count(),
        1,
        "and nothing outside either: only the folder we were standing in"
    );
    assert!(
        toast_text(&app).starts_with("Could not create"),
        "and it says why: {}",
        toast_text(&app)
    );
}

// --- A command here ---------------------------------------------------------

/// The invariant, applied to the key that can do the most: `t` opens the
/// dialog and stops there. A command typed into it is a command that has not
/// run, however complete it looks, because the only thing that sends it off is
/// the `Enter` on the dialog that is showing it.
#[test]
fn the_command_key_asks_first_and_runs_nothing() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());

    app.on_event(key('t'));
    match &app.mode {
        Mode::Modal(Modal::Input { title, buffer, cursor, action }) => {
            assert_eq!(title, "Run command");
            assert_eq!(buffer, "", "the buffer starts out empty: nothing is suggested");
            assert_eq!(*cursor, 0);
            match action {
                PendingAction::RunCommand(dir) => assert_eq!(dir.as_path(), d.path()),
                other => panic!("it should run in cwd: {other:?}"),
            }
        }
        other => panic!("it should have opened the input modal: {other:?}"),
    }

    type_text(&mut app, "touch typed-but-not-run.txt");
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 0, "nothing has been run yet");
}

#[test]
fn escape_cancels_the_command_without_running_it() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());

    app.on_event(key('t'));
    type_text(&mut app, "touch cancelled.txt");
    app.on_event(special(KeyCode::Esc));

    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 0, "the folder is still empty");
    assert!(app.toast.is_none(), "and there is nothing to say: {}", toast_text(&app));
}

/// A real command through a real shell, which is what makes this suite look at
/// anything at all: what it wrote comes back inside `fm`, in the report, and
/// the title says how it went.
#[test]
fn what_a_command_writes_comes_back_in_the_report() {
    let d = TempDir::new().unwrap();
    let (mut app, rx) = app_in(d.path());

    app.on_event(key('t'));
    type_text(&mut app, "echo hello from the shell");
    app.on_event(special(KeyCode::Enter));
    assert!(
        matches!(app.mode, Mode::Modal(Modal::Running { .. })),
        "while it runs there is a box saying so: {:?}",
        app.mode
    );
    complete_command(&mut app, &rx);

    let (title, lines) = report(&app);
    assert_eq!(title, "Done");
    assert_eq!(lines, vec!["hello from the shell".to_string()], "what it wrote, whole");
    app.on_event(special(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Normal), "and esc closes the report");
}

/// A command that fails says so where it can be read without scrolling: in the
/// title. What it wrote —here, nothing— is no help at all, because a build
/// that fails prints the very same errors it prints when it recovers from
/// them.
#[test]
fn a_command_that_fails_says_so_in_the_title() {
    let d = TempDir::new().unwrap();
    let (mut app, rx) = app_in(d.path());

    app.on_event(key('t'));
    type_text(&mut app, "exit 3");
    app.on_event(special(KeyCode::Enter));
    complete_command(&mut app, &rx);

    let (title, lines) = report(&app);
    assert!(title.contains('3'), "the status goes in the title: {title}");
    assert!(
        !title.eq_ignore_ascii_case("done"),
        "and a failure must not read like a success: {title}"
    );
    assert!(lines.is_empty(), "it wrote nothing, and nothing is what the box shows: {lines:?}");
}

/// The other half of the same rule: a command that went well and wrote nothing
/// gets a toast and no box. Opening an empty modal after a `chmod +x` is
/// noise, and a box that has to be dismissed after every command is a box
/// nobody reads.
#[test]
fn a_silent_command_that_went_well_opens_no_box() {
    let d = TempDir::new().unwrap();
    let (mut app, rx) = app_in(d.path());

    app.on_event(key('t'));
    type_text(&mut app, "true");
    app.on_event(special(KeyCode::Enter));
    complete_command(&mut app, &rx);

    assert!(matches!(app.mode, Mode::Normal), "no box: {:?}", app.mode);
    assert_eq!(toast_text(&app), "Done");
}

/// An accepted dialog with nothing in it is not an order to run anything. The
/// shell would take it —`sh -lc ''` exits 0 without a word— and the "Done"
/// that came back would be indistinguishable from a command that really did
/// something.
#[test]
fn an_empty_command_runs_nothing_and_says_so() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());

    app.on_event(key('t'));
    app.on_event(special(KeyCode::Enter));

    assert!(matches!(app.mode, Mode::Normal), "it opens no box: {:?}", app.mode);
    assert_eq!(toast_text(&app), "Nothing to run");

    // And a line of spaces goes the same way: it is not a command either.
    app.on_event(key('t'));
    type_text(&mut app, "   ");
    app.on_event(special(KeyCode::Enter));
    assert_eq!(toast_text(&app), "Nothing to run");
}

/// Where the command runs is the folder of the middle column and not the one
/// `fm` was started in, which is the whole point of running it from here. The
/// file it writes is the proof, and that it turns up in the listing without
/// pressing anything is the other half: the folder it just changed cannot be
/// left on screen as it was before.
#[test]
fn the_command_runs_in_the_folder_of_the_middle_column() {
    let d = TempDir::new().unwrap();
    fs::create_dir(d.path().join("here")).unwrap();
    let (mut app, rx) = app_in(d.path());

    app.on_event(key('l')); // into "here"
    assert_eq!(app.cwd, d.path().join("here"));

    app.on_event(key('t'));
    type_text(&mut app, "printf x > made-here.txt");
    app.on_event(special(KeyCode::Enter));
    complete_command(&mut app, &rx);

    assert!(d.path().join("here/made-here.txt").is_file(), "it ran where the column is");
    assert!(!d.path().join("made-here.txt").exists(), "and not where the process was started");
    assert!(
        app.entries.iter().any(|e| e.name == "made-here.txt"),
        "and the listing is re-read: {:?}",
        app.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>()
    );
}

/// `Esc` over a running command kills it, which is what makes it safe not to
/// have a time limit: a `sleep` of half a minute would otherwise hold `fm`
/// —and this suite— for half a minute. What comes back is a report saying it
/// was cancelled and not one saying it crashed, and that difference is the
/// whole reason `command::collect` is handed a flag.
#[test]
fn escape_kills_a_command_that_is_running() {
    let d = TempDir::new().unwrap();
    let (mut app, rx) = app_in(d.path());

    app.on_event(key('t'));
    type_text(&mut app, "sleep 30");
    let started = Instant::now();
    app.on_event(special(KeyCode::Enter));
    assert!(matches!(app.mode, Mode::Modal(Modal::Running { .. })), "{:?}", app.mode);

    app.on_event(special(KeyCode::Esc));
    assert!(
        matches!(app.mode, Mode::Modal(Modal::Running { .. })),
        "the box stays up until the report arrives: {:?}",
        app.mode
    );
    complete_command(&mut app, &rx);

    assert!(started.elapsed() < Duration::from_secs(20), "it did not wait for the sleep");
    let (title, _) = report(&app);
    assert_eq!(title, "Cancelled", "cancelled, not crashed");
}

/// The spinner turns on the tick, exactly like the toast counts its own frames
/// down: that is what lets the box be drawn with nothing in hand but the modal
/// itself.
#[test]
fn the_running_box_counts_its_frames_on_the_tick() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());
    app.mode = Mode::Modal(Modal::Running { command: "sleep 30".to_string(), frames: 0 });

    app.on_event(AppEvent::Tick);
    app.on_event(AppEvent::Tick);

    match &app.mode {
        Mode::Modal(Modal::Running { frames, .. }) => assert_eq!(*frames, 2),
        other => panic!("the box has to stay up: {other:?}"),
    }
}

// --- A terminal here --------------------------------------------------------

/// `T` opens the dialog that asks where the terminal goes, and opens no
/// terminal: the key that answers is the one that opens it. The three options
/// are the ones the program already navigates with —`l` is right and `j` is
/// down everywhere else in it— so there is no second vocabulary to learn.
#[test]
fn the_terminal_key_asks_where_and_opens_nothing() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());
    assert!(!app.spawn_terminal, "the suite turns it off");

    assert!(matches!(app.on_event(shift('T')), Flow::Continue));
    match &app.mode {
        Mode::Modal(Modal::Choice { title, options, picked, action }) => {
            assert_eq!(title, "Open terminal here");
            assert_eq!(
                options,
                &vec![
                    ('t', "new tab".to_string()),
                    ('l', "split right".to_string()),
                    ('j', "split down".to_string()),
                ]
            );
            assert!(picked.is_none(), "nothing has been picked yet");
            match action {
                PendingAction::OpenTerminal { dir, command } => {
                    assert_eq!(dir.as_path(), d.path());
                    assert!(command.is_none(), "`T` runs nothing in it: {command:?}");
                }
                other => panic!("it should be opening a terminal: {other:?}"),
            }
        }
        other => panic!("it should have opened the choice dialog: {other:?}"),
    }

    // And answering it opens nothing either, because the flag is off. That it
    // really opens a split was checked by hand.
    app.on_event(key('l'));
    assert!(matches!(app.mode, Mode::Normal), "the dialog is answered and closed");
    assert!(app.toast.is_none(), "there is nothing to say: {}", toast_text(&app));
}

/// `C` is that same dialog with Claude Code as the command it carries. What
/// the command says is `claude_command`'s business —`FM_CLAUDE` overrides it,
/// and whoever runs the suite may well have— so what is checked here is that
/// there is one and it is not empty: a `C` that opened a terminal with nothing
/// in it would be a `T` with a different title.
#[test]
fn the_claude_key_asks_where_and_carries_the_command() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();
    let (mut app, _rx) = app_in(d.path());

    assert!(matches!(app.on_event(shift('C')), Flow::Continue));
    match &app.mode {
        Mode::Modal(Modal::Choice {
            title,
            action: PendingAction::OpenTerminal { command, .. },
            ..
        }) => {
            assert_eq!(title, "Claude Code here");
            assert!(
                command.as_deref().is_some_and(|c| !c.is_empty()),
                "it has to carry something to run: {command:?}"
            );
        }
        other => panic!("it should have opened the choice dialog: {other:?}"),
    }

    app.on_event(key('t'));
    assert!(matches!(app.mode, Mode::Normal));
    assert!(app.toast.is_none(), "there is nothing to say: {}", toast_text(&app));
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1, "and the disk is as it was");
}

/// The same rule as `no_stray_key_confirms_a_dialog`, for the dialog that is
/// answered with a single key: only the keys it is offering answer it. Any
/// other one leaves it exactly as it was, because a dialog is not accepted by
/// a stray keypress —and here a stray keypress would open a terminal—.
#[test]
fn no_key_outside_the_options_answers_the_choice_dialog() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());

    app.on_event(shift('T'));
    for c in ['y', 's', 'n', 'k', 'h', 'q', ' ', 'r', 'x', 'p', 'd', 'D', 'T'] {
        assert!(matches!(app.on_event(key(c)), Flow::Continue), "`{c}` must not quit");
    }
    for k in [KeyCode::Enter, KeyCode::Backspace, KeyCode::Tab, KeyCode::Down, KeyCode::Left] {
        app.on_event(special(k));
    }
    match &app.mode {
        Mode::Modal(Modal::Choice { picked, .. }) => {
            assert!(picked.is_none(), "and nothing has been picked: {picked:?}");
        }
        other => panic!("the dialog has to stay open waiting for a real answer: {other:?}"),
    }

    app.on_event(special(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Normal), "esc does close it");
}

// --- Trash ------------------------------------------------------------------

#[test]
fn escape_in_the_modal_runs_nothing() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (mut app, _rx) = app_in(d.path());

    app.on_event(key('d'));
    assert!(matches!(app.mode, Mode::Modal(Modal::Confirm { .. })));
    app.on_event(special(KeyCode::Esc));

    assert!(matches!(app.mode, Mode::Normal));
    assert!(d.path().join("a.txt").exists(), "the file is still there");
}

/// The body of the dialog is what the user reads while deciding: it has to
/// name every item and say how much it weighs. And the pending action has to
/// be exactly the Trash over exactly those targets.
#[test]
fn the_trash_shows_every_name_with_its_size_and_carries_the_exact_action() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"hola!").unwrap();
    fs::write(d.path().join("b.txt"), b"x").unwrap();

    let (mut app, _rx) = app_in(d.path());
    app.on_event(key('d'));

    match &app.mode {
        Mode::Modal(Modal::Confirm {
            title,
            body,
            action: PendingAction::Trash(items),
            severity,
        }) => {
            assert_eq!(title, "Move to Trash");
            assert!(matches!(severity, Severity::Warn));
            assert_eq!(items, &vec![d.path().join("a.txt")]);
            assert!(
                body.iter().any(|l| l.contains("a.txt") && l.contains("5 B")),
                "the body says what is going and how much it weighs: {body:?}"
            );
            assert!(!body.iter().any(|l| l.contains("b.txt")), "and only that: {body:?}");
        }
        other => panic!("it should have opened the Trash confirmation: {other:?}"),
    }

    // Without running it: sending something to the Trash for real would leave
    // it in `~/.Trash`, outside the TempDir.
    app.on_event(special(KeyCode::Esc));
    assert!(d.path().join("a.txt").exists());
    assert!(d.path().join("b.txt").exists());
}

#[test]
fn no_stray_key_confirms_a_dialog() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (mut app, _rx) = app_in(d.path());
    app.on_event(key('d'));

    // Neither the keys that say "yes" in other programs, nor the ones that
    // navigate, nor the one that quits: only `enter` confirms and only `esc`
    // cancels.
    for c in ['y', 's', 'n', 'j', 'k', 'q', ' ', 'r', 'x', 'p', 'd', 'D'] {
        assert!(matches!(app.on_event(key(c)), Flow::Continue), "`{c}` must not quit");
    }
    for k in [KeyCode::Backspace, KeyCode::Tab, KeyCode::Delete, KeyCode::Left, KeyCode::Home] {
        app.on_event(special(k));
    }

    assert!(
        matches!(app.mode, Mode::Modal(Modal::Confirm { .. })),
        "the dialog stays open waiting for a real answer"
    );
    assert!(d.path().join("a.txt").exists(), "and the disk untouched");
}

/// An operation cannot be cancelled —that is still true— but you can always
/// quit the application. With the progress bar up, `q` and Ctrl-C were dead
/// keys: if the thread got stuck (a network volume, a `remove_dir_all` over a
/// huge tree, a `trash::delete` that does not answer) the only way out was to
/// kill the process from another terminal.
#[test]
fn you_can_quit_with_an_operation_in_progress() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());
    app.mode = Mode::Modal(Modal::Progress {
        label: "Moving 3 items…".to_string(),
        done: 1,
        total: 3,
    });

    assert!(matches!(app.on_event(key('q')), Flow::Quit), "`q` has to get you out of the app");
}

#[test]
fn ctrl_c_quits_with_an_operation_in_progress() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());
    app.mode = Mode::Modal(Modal::Progress {
        label: "Moving 3 items…".to_string(),
        done: 1,
        total: 3,
    });

    let ctrl_c = AppEvent::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(matches!(app.on_event(ctrl_c), Flow::Quit), "Ctrl-C has to get you out of the app");
}

/// And from anywhere else: Ctrl-C is the emergency exit, not a shortcut of the
/// normal view.
#[test]
fn ctrl_c_quits_from_any_mode() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();
    let ctrl_c = || AppEvent::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));

    let (mut app, _rx) = app_in(d.path());
    assert!(matches!(app.on_event(ctrl_c()), Flow::Quit), "from the normal view");

    let (mut app, _rx) = app_in(d.path());
    app.on_event(special(KeyCode::Char('/')));
    assert!(matches!(app.on_event(ctrl_c()), Flow::Quit), "from the search box");

    let (mut app, _rx) = app_in(d.path());
    app.on_event(key('d')); // the Trash dialog
    assert!(matches!(app.on_event(ctrl_c()), Flow::Quit), "from a dialog");
    assert!(d.path().join("a.txt").exists(), "quitting does not run the pending action");
}

/// The counterpoint of `q` on the progress bar: in a dialog waiting for an
/// answer, `q` still means nothing (`no_stray_key_confirms_a_dialog` already
/// watches over that), and `esc` still does not close the progress bar
/// —closing it would let a second operation be opened on top of it—.
#[test]
fn escape_does_not_close_the_progress_bar() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());
    app.mode = Mode::Modal(Modal::Progress {
        label: "Moving 3 items…".to_string(),
        done: 1,
        total: 3,
    });

    assert!(matches!(app.on_event(special(KeyCode::Esc)), Flow::Continue));
    assert!(
        matches!(app.mode, Mode::Modal(Modal::Progress { .. })),
        "the bar stays up: there is nothing to cancel yet"
    );
}

// --- Copying to the system pasteboard ---------------------------------------

#[test]
fn copying_with_nothing_to_copy_opens_no_dialog_and_says_so() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_in(d.path());

    assert!(matches!(app.on_event(key('y')), Flow::Continue));

    assert!(matches!(app.mode, Mode::Normal), "copying opens no dialog");
    assert_eq!(toast_text(&app), "Nothing to copy");
}

/// The difference with `x` in one test: cutting consumes what it took and
/// copying consumes nothing, so the marks are still there afterwards. The two
/// marked paths are removed behind the application's back —which is what a
/// stale listing looks like— so that `copy_files` refuses before clearing
/// anything: this test does not touch the pasteboard of whoever runs it.
#[test]
fn copying_keeps_the_marks_and_reports_the_failure_in_a_toast() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();
    fs::write(d.path().join("b.txt"), b"x").unwrap();

    let (mut app, _rx) = app_in(d.path());
    app.on_event(key(' '));
    app.on_event(key(' '));
    assert_eq!(app.marks.len(), 2);
    fs::remove_file(d.path().join("a.txt")).unwrap();
    fs::remove_file(d.path().join("b.txt")).unwrap();

    app.on_event(key('y'));

    assert!(matches!(app.mode, Mode::Normal), "copying opens no dialog");
    assert_eq!(app.marks.len(), 2, "copying consumes nothing: the marks stay where they were");
    assert!(
        toast_text(&app).starts_with("Could not copy"),
        "and a failure is a toast, never a panic: {}",
        toast_text(&app)
    );
}

/// The only test in the suite that writes to the real pasteboard, and it is
/// here because the figure in the toast cannot be seen any other way: what it
/// leaves there is a path inside a `TempDir`, and what gets written —the
/// types, the paths, their order— is checked in `tests/pasteboard.rs` against
/// a pasteboard of its own.
///
/// What is watched here is the count. Two marked, one of them removed behind
/// the application's back, and the toast says one and names the one that was
/// left out: a copy that silently dropped a file must not read exactly like a
/// copy that took everything.
#[cfg(target_os = "macos")]
#[test]
fn the_copy_counts_what_made_it_and_not_what_was_asked_for() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();
    fs::write(d.path().join("b.txt"), b"x").unwrap();

    let (mut app, _rx) = app_in(d.path());
    app.on_event(key(' '));
    app.on_event(key(' '));
    assert_eq!(app.marks.len(), 2);
    fs::remove_file(d.path().join("b.txt")).unwrap();

    app.on_event(key('y'));

    assert_eq!(toast_text(&app), "1 copied to the clipboard, 1 no longer on disk");
    assert_eq!(app.marks.len(), 2, "and the marks are still there");
    assert!(d.path().join("a.txt").exists(), "copying takes nothing away");
}

// --- Cut and paste ----------------------------------------------------------

#[test]
fn cut_and_paste_moves_to_the_destination_folder() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"hola").unwrap();
    fs::create_dir(d.path().join("destino")).unwrap();

    let (mut app, rx) = app_in(d.path());

    // The cursor starts on "destino" (folders come first); we go down to "a.txt".
    app.on_event(key('j'));
    assert_eq!(app.selected().unwrap().name, "a.txt");
    app.on_event(key('x'));
    assert_eq!(app.clipboard.as_ref().unwrap().items.len(), 1);

    app.on_event(key('k'));
    app.on_event(key('l')); // enters "destino"
    app.on_event(key('p'));
    assert!(matches!(app.mode, Mode::Modal(Modal::Confirm { .. })));
    assert!(d.path().join("a.txt").exists(), "nothing has been moved yet");
    app.on_event(special(KeyCode::Enter));
    complete(&mut app, &rx);

    assert_eq!(fs::read(d.path().join("destino/a.txt")).unwrap(), b"hola");
    assert!(!d.path().join("a.txt").exists());
    assert!(app.clipboard.is_none(), "the clipboard is emptied after pasting");
    assert!(matches!(app.mode, Mode::Normal), "with no errors there is no report");
    assert_eq!(toast_text(&app), "1 moved");
}

#[test]
fn escape_cancels_the_paste_and_keeps_the_clipboard() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"hola").unwrap();
    fs::create_dir(d.path().join("destino")).unwrap();

    let (mut app, _rx) = app_in(d.path());
    app.on_event(key('j'));
    app.on_event(key('x'));
    app.on_event(key('k'));
    app.on_event(key('l'));
    app.on_event(key('p'));
    assert!(matches!(app.mode, Mode::Modal(Modal::Confirm { .. })));
    app.on_event(special(KeyCode::Esc));

    assert!(matches!(app.mode, Mode::Normal));
    assert!(d.path().join("a.txt").exists(), "the source is still in its place");
    assert!(!d.path().join("destino/a.txt").exists(), "and the destination is still empty");
    assert!(app.clipboard.is_some(), "cancelling does not discard what was cut");
}

#[test]
fn pasting_with_nothing_on_the_clipboard_opens_no_dialog() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (mut app, _rx) = app_in(d.path());
    app.on_event(key('p'));
    assert!(matches!(app.mode, Mode::Normal));
    assert!(!toast_text(&app).is_empty(), "but it does say so");
}

/// A half-done batch has to say exactly which half failed: `a.txt` moves and
/// `b.txt` collides with one that already exists at the destination.
#[test]
fn a_half_done_batch_says_exactly_which_one_failed() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"aaa").unwrap();
    fs::write(d.path().join("b.txt"), b"bbb").unwrap();
    fs::create_dir(d.path().join("destino")).unwrap();
    fs::write(d.path().join("destino/b.txt"), b"ocupado").unwrap();

    let (mut app, rx) = app_in(d.path());
    app.on_event(key('j')); // on "a.txt"
    app.on_event(key(' '));
    app.on_event(key(' '));
    assert_eq!(app.marks.len(), 2);
    app.on_event(key('x'));
    assert!(app.marks.is_empty(), "cutting consumes the marks");

    app.on_event(key('g'));
    app.on_event(key('l')); // enters "destino"
    app.on_event(key('p'));
    app.on_event(special(KeyCode::Enter));
    complete(&mut app, &rx);

    assert_eq!(fs::read(d.path().join("destino/a.txt")).unwrap(), b"aaa");
    assert!(!d.path().join("a.txt").exists(), "the half that could be done, was done");
    assert!(d.path().join("b.txt").exists(), "the one that could not stays untouched");
    assert_eq!(fs::read(d.path().join("destino/b.txt")).unwrap(), b"ocupado");

    assert_eq!(toast_text(&app), "1 moved, 1 failed");
    match &app.mode {
        Mode::Modal(Modal::Report { lines, .. }) => {
            assert!(
                lines.iter().any(|l| l.contains("b.txt")),
                "it names the one that failed: {lines:?}"
            );
            assert!(!lines.iter().any(|l| l.contains("a.txt")), "and only that one: {lines:?}");
        }
        other => panic!("a half-done batch has to open the report: {other:?}"),
    }
    app.on_event(special(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Normal));
}

#[test]
fn the_summary_of_a_whole_batch_mentions_no_failures() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"aaa").unwrap();
    fs::write(d.path().join("b.txt"), b"bbb").unwrap();
    fs::create_dir(d.path().join("destino")).unwrap();

    let (mut app, rx) = app_in(d.path());
    app.on_event(key('j'));
    app.on_event(key(' '));
    app.on_event(key(' '));
    app.on_event(key('x'));
    app.on_event(key('g'));
    app.on_event(key('l'));
    app.on_event(key('p'));
    app.on_event(special(KeyCode::Enter));
    complete(&mut app, &rx);

    assert_eq!(toast_text(&app), "2 moved");
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.filtered.len(), 2, "both are already in the reloaded destination");
}

// --- Permanent deletion -----------------------------------------------------

#[test]
fn permanent_deletion_demands_typing_the_exact_name() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("importante.txt"), b"x").unwrap();

    let (mut app, rx) = app_in(d.path());

    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT)));
    match &app.mode {
        Mode::Modal(Modal::TypeToConfirm { expected, .. }) => {
            assert_eq!(expected, "importante.txt");
        }
        _ => panic!("it should ask for the name to be typed"),
    }

    // With the name incomplete, enter does nothing.
    type_text(&mut app, "impor");
    app.on_event(special(KeyCode::Enter));
    assert!(d.path().join("importante.txt").exists(), "nothing is deleted without the full name");
    assert!(
        matches!(app.mode, Mode::Modal(Modal::TypeToConfirm { .. })),
        "and the dialog goes on waiting"
    );

    type_text(&mut app, "tante.txt");
    app.on_event(special(KeyCode::Enter));
    complete(&mut app, &rx);
    assert!(!d.path().join("importante.txt").exists());
    assert_eq!(toast_text(&app), "1 deleted");
}

/// A name of the same length but different does not do: the comparison is
/// exact, not "similar".
#[test]
fn a_similar_but_different_name_deletes_nothing() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("importante.txt"), b"x").unwrap();

    let (mut app, _rx) = app_in(d.path());
    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT)));
    type_text(&mut app, "Importante.txt");
    app.on_event(special(KeyCode::Enter));

    assert!(
        d.path().join("importante.txt").exists(),
        "one capital letter too many and nothing is deleted"
    );
    assert!(matches!(app.mode, Mode::Modal(Modal::TypeToConfirm { .. })));

    // And deleting back until it is exact, it does.
    for _ in 0..14 {
        app.on_event(special(KeyCode::Backspace));
    }
    match &app.mode {
        Mode::Modal(Modal::TypeToConfirm { buffer, .. }) => assert_eq!(buffer, ""),
        other => panic!("{other:?}"),
    }
}

#[test]
fn escape_cancels_the_permanent_deletion() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("importante.txt"), b"x").unwrap();

    let (mut app, _rx) = app_in(d.path());
    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT)));
    assert!(
        matches!(app.mode, Mode::Modal(Modal::TypeToConfirm { .. })),
        "the dialog opened"
    );
    type_text(&mut app, "importante.txt"); // typed out whole and correct
    app.on_event(special(KeyCode::Esc));

    assert!(matches!(app.mode, Mode::Normal));
    assert!(d.path().join("importante.txt").exists(), "escaping beats the correct text");
}

/// The same property the Trash already watches over
/// (`the_trash_shows_every_name_with_its_size...`), but for permanent
/// deletion: it is the most destructive action in the application, and with
/// several items marked the dialog had until now a real safety gap —it asked
/// for "delete" to be typed without ever saying what was going to be
/// destroyed—. When `D` fires over several marked items, the dialog has to
/// name each one with its size, just as the Trash one already does.
#[test]
fn permanent_deletion_of_several_names_each_item_with_its_size() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"hola!").unwrap();
    fs::write(d.path().join("b.txt"), b"x").unwrap();

    let (mut app, _rx) = app_in(d.path());
    app.on_event(key(' '));
    app.on_event(key(' '));
    assert_eq!(app.marks.len(), 2);

    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT)));
    match &app.mode {
        Mode::Modal(Modal::TypeToConfirm { body, .. }) => {
            assert!(
                body.iter().any(|l| l.contains("a.txt") && l.contains("5 B")),
                "it names the first one and its size: {body:?}"
            );
            assert!(
                body.iter().any(|l| l.contains("b.txt") && l.contains("1 B")),
                "it names the second one and its size: {body:?}"
            );
        }
        other => panic!("it should open the permanent deletion with the list in sight: {other:?}"),
    }

    // Without running it: no deleting for real just to check the dialog.
    app.on_event(special(KeyCode::Esc));
    assert!(d.path().join("a.txt").exists());
    assert!(d.path().join("b.txt").exists());
}

/// With more items than fit in the dialog, the list gets cut short and says
/// so: never in silence, just as the task 15 brief demands.
#[test]
fn permanent_deletion_of_many_cuts_the_list_and_says_how_many_are_missing() {
    let d = TempDir::new().unwrap();
    for i in 0..20 {
        fs::write(d.path().join(format!("f{i:02}.txt")), b"x").unwrap();
    }

    let (mut app, _rx) = app_in(d.path());
    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL)));
    assert_eq!(app.marks.len(), 20, "all twenty end up marked");

    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT)));
    match &app.mode {
        Mode::Modal(Modal::TypeToConfirm { body, .. }) => {
            assert!(
                body.len() < 20,
                "the list gets cut short: {} lines for 20 items",
                body.len()
            );
            assert!(
                body.last().is_some_and(|l| l.contains("more")),
                "and it says how many are left out: {body:?}"
            );
        }
        other => panic!("it should open the permanent deletion: {other:?}"),
    }

    app.on_event(special(KeyCode::Esc));
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 20, "esc has touched nothing");
}

#[test]
fn deleting_several_at_once_demands_typing_the_word_delete() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"a").unwrap();
    fs::write(d.path().join("b.txt"), b"b").unwrap();

    let (mut app, rx) = app_in(d.path());
    app.on_event(key(' '));
    app.on_event(key(' '));
    assert_eq!(app.marks.len(), 2);

    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT)));
    match &app.mode {
        Mode::Modal(Modal::TypeToConfirm { expected, title, .. }) => {
            assert_eq!(expected, "delete");
            assert!(title.contains('2'), "the title says how many they are: {title}");
        }
        other => panic!("it should ask for the word to be typed: {other:?}"),
    }

    type_text(&mut app, "delet");
    app.on_event(special(KeyCode::Enter));
    assert!(d.path().join("a.txt").exists(), "\"delet\" is not \"delete\"");
    assert!(d.path().join("b.txt").exists());

    type_text(&mut app, "e");
    app.on_event(special(KeyCode::Enter));
    complete(&mut app, &rx);
    assert!(!d.path().join("a.txt").exists());
    assert!(!d.path().join("b.txt").exists());
    assert_eq!(toast_text(&app), "2 deleted");
}
