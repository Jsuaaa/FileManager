use std::fs;
use std::path::PathBuf;

use crossbeam_channel::unbounded;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tempfile::TempDir;

// The binary is called `fm`; to be able to test it, it has to be exposed as a lib.
use fm::app::{App, Flow};
use fm::event::AppEvent;
use fm::fs::listing::SortKey;
use fm::fs::sizer::SizeState;

fn key(c: char) -> AppEvent {
    AppEvent::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
}

// The signature is the brief's, verbatim; clippy would prefer `&Path`, but
// changing it would rewrite the given test. Same criterion as the `allow` in
// `fs::sizer`.
#[allow(clippy::ptr_arg)]
fn app_in(dir: &PathBuf) -> App {
    let (tx, _rx) = unbounded();
    let mut app = App::new(dir.clone(), false, tx).unwrap();
    // The tests do not open system applications: entering on a file would
    // launch a window on the desktop of whoever runs the suite.
    app.open_files = false;
    app
}

fn tree() -> TempDir {
    let d = TempDir::new().unwrap();
    fs::create_dir(d.path().join("alfa")).unwrap();
    fs::create_dir(d.path().join("beta")).unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();
    fs::write(d.path().join(".oculto"), b"x").unwrap();
    d
}

#[test]
fn the_cursor_does_not_fall_off_either_end() {
    let d = tree();
    let mut app = app_in(&d.path().to_path_buf());
    assert_eq!(app.cursor, 0);
    app.on_event(key('k'));
    assert_eq!(app.cursor, 0, "up on the first row does nothing");
    for _ in 0..50 {
        app.on_event(key('j'));
    }
    assert_eq!(app.cursor, app.filtered.len() - 1);
}

#[test]
fn entering_and_leaving_a_folder_puts_the_cursor_back_where_it_was() {
    let d = tree();
    let mut app = app_in(&d.path().to_path_buf());
    app.on_event(key('j')); // on "beta"
    let name = app.selected().unwrap().name.clone();
    assert_eq!(name, "beta");

    app.on_event(key('l'));
    assert_eq!(app.cwd, d.path().join("beta"));

    app.on_event(key('h'));
    assert_eq!(app.cwd, d.path());
    assert_eq!(app.selected().unwrap().name, "beta", "back onto the folder it came out of");
}

#[test]
fn the_dot_toggles_the_hidden_entries() {
    let d = tree();
    let mut app = app_in(&d.path().to_path_buf());
    let without = app.entries.len();
    app.on_event(key('.'));
    assert_eq!(app.entries.len(), without + 1);
    app.on_event(key('.'));
    assert_eq!(app.entries.len(), without);
}

#[test]
fn marking_and_clearing_changes_the_targets_of_the_operations() {
    let d = tree();
    let mut app = app_in(&d.path().to_path_buf());
    assert_eq!(app.targets().len(), 1, "with no marks, the target is the one under the cursor");

    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE)));
    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE)));
    assert_eq!(app.marks.len(), 2);
    assert_eq!(app.targets().len(), 2);

    // After two spaces the cursor went down to "a.txt", which is a file: we go
    // back up so that the `l` below enters a folder instead of opening a file.
    app.on_event(key('k'));
    assert!(app.selected().unwrap().is_dir(), "the `l` has to land on a folder");

    app.on_event(key('l'));
    assert!(app.marks.is_empty(), "the marks are cleared when changing folder");
}

// The other half of the boundary that the test above watches over: clearing
// marks is `goto()`'s business alone, so opening a file does not touch them.
#[test]
fn opening_a_file_neither_clears_the_marks_nor_changes_folder() {
    let d = tree();
    // `app_in` leaves `open_files` at false: this launches no application.
    let mut app = app_in(&d.path().to_path_buf());

    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE)));
    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE)));
    assert_eq!(app.marks.len(), 2);
    assert!(!app.selected().unwrap().is_dir(), "the cursor ended up on a.txt");

    let cwd_before = app.cwd.clone();
    app.on_event(key('l'));

    assert_eq!(app.marks.len(), 2, "opening a file does NOT clear the marks");
    assert_eq!(app.cwd, cwd_before, "nor does it change directory");
}

// Added on top of the brief's five: anchoring the cursor across a resort is the
// weightiest design point of the task and none of the others touches it.
#[test]
fn the_cursor_anchors_to_the_path_when_the_list_is_resorted_by_size() {
    let d = TempDir::new().unwrap();
    // The real sizes match the ones seeded below, so it makes no difference
    // whether the workers arrive earlier or later: the result is the same.
    for (name, bytes) in [("aaa", 3000usize), ("bbb", 10), ("ccc", 1000)] {
        fs::create_dir(d.path().join(name)).unwrap();
        fs::write(d.path().join(name).join("x.bin"), vec![0u8; bytes]).unwrap();
    }
    let mut app = app_in(&d.path().to_path_buf());
    for (name, bytes) in [("aaa", 3000u64), ("bbb", 10), ("ccc", 1000)] {
        app.sizes
            .set(&d.path().join(name), SizeState::Done { bytes, approx: false });
    }

    app.on_event(key('j'));
    assert_eq!(app.selected().unwrap().name, "bbb", "second by name");
    assert_eq!(app.cursor, 1);

    app.on_event(key('s')); // name → size
    assert_eq!(app.opts.sort, SortKey::Size);

    let order: Vec<&str> = app.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(order, vec!["aaa", "ccc", "bbb"], "the list does get resorted");
    assert_eq!(app.cursor, 2, "the cursor index follows its element");
    assert_eq!(
        app.selected().unwrap().name,
        "bbb",
        "the list rearranges itself under the cursor, not the other way round"
    );
}

/// The other half of the anchoring: rereading the folder —`R`, `.`, or stepping
/// back into it— cannot lose the ordering by size. `listing::read_dir` sorts
/// without knowing anything about sizes (it is handed `|_| None`), so rereading
/// left the listing in alphabetical order even when the sizes were already
/// cached; and since `SizeService::request` skips whatever is already computed,
/// no `AppEvent::Size` arrived either that would have triggered a resort to fix
/// it.
#[test]
fn rereading_the_folder_does_not_lose_the_ordering_by_size() {
    let d = TempDir::new().unwrap();
    // Same as above: the real sizes match the seeded ones, so it makes no
    // difference whether the workers arrive earlier or later.
    for (name, bytes) in [("aaa", 3000usize), ("bbb", 10), ("ccc", 1000)] {
        fs::create_dir(d.path().join(name)).unwrap();
        fs::write(d.path().join(name).join("x.bin"), vec![0u8; bytes]).unwrap();
    }
    let mut app = app_in(&d.path().to_path_buf());
    for (name, bytes) in [("aaa", 3000u64), ("bbb", 10), ("ccc", 1000)] {
        app.sizes
            .set(&d.path().join(name), SizeState::Done { bytes, approx: false });
    }

    app.on_event(key('s')); // name → size
    let order: Vec<&str> = app.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(order, vec!["aaa", "ccc", "bbb"], "starting point: sorted by size");

    app.on_event(key('j')); // the cursor onto "ccc"
    assert_eq!(app.selected().unwrap().name, "ccc");

    app.on_event(key('R')); // reread
    let order: Vec<&str> = app.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(order, vec!["aaa", "ccc", "bbb"], "rereading cannot lose the order by size");
    assert_eq!(app.selected().unwrap().name, "ccc", "and the cursor stays anchored to its element");

    app.on_event(key('.')); // toggle hidden entries: another reread
    let order: Vec<&str> = app.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(order, vec!["aaa", "ccc", "bbb"], "toggling hidden entries does not either");
    assert_eq!(app.selected().unwrap().name, "ccc");
}

/// Stepping back into an already scanned folder is the third road to
/// `reload()`, and the one that goes through no cache invalidation at all.
#[test]
fn stepping_back_into_an_already_scanned_folder_keeps_the_order_by_size() {
    let d = TempDir::new().unwrap();
    fs::create_dir(d.path().join("madre")).unwrap();
    for (name, bytes) in [("aaa", 3000usize), ("bbb", 10), ("ccc", 1000)] {
        fs::create_dir(d.path().join("madre").join(name)).unwrap();
        fs::write(d.path().join("madre").join(name).join("x.bin"), vec![0u8; bytes]).unwrap();
    }
    let mut app = app_in(&d.path().join("madre"));
    for (name, bytes) in [("aaa", 3000u64), ("bbb", 10), ("ccc", 1000)] {
        app.sizes
            .set(&d.path().join("madre").join(name), SizeState::Done { bytes, approx: false });
    }
    app.on_event(key('s')); // name → size

    app.on_event(key('h')); // up to the parent
    app.on_event(key('l')); // and back in again

    assert_eq!(app.cwd, d.path().join("madre"));
    let order: Vec<&str> = app.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(order, vec!["aaa", "ccc", "bbb"], "the order by size survives the round trip");
}

// --- Spec §11: the two cases where the disk changes under our feet ---------

/// "A `cwd` that stops existing while the application is running causes an
/// automatic climb to the first ancestor that does exist" (spec §11). Without
/// it, a folder deleted from outside left an empty column, with no message and
/// no way out other than `h`.
#[test]
fn a_cwd_that_disappears_climbs_to_the_first_ancestor_that_exists() {
    let d = TempDir::new().unwrap();
    let deep = d.path().join("uno/dos/tres");
    fs::create_dir_all(&deep).unwrap();
    let mut app = app_in(&deep);
    assert_eq!(app.cwd, deep, "precondition: it starts up inside");

    // They get wiped out from outside, with the application open: "tres" and
    // "dos" are gone, so the first living ancestor is "uno".
    fs::remove_dir_all(d.path().join("uno/dos")).unwrap();
    app.on_event(key('R'));

    assert_eq!(app.cwd, d.path().join("uno"), "climbs to the first ancestor that still exists");
    assert!(app.listing_error.is_none(), "and whatever is read there is read fine");
    let notice = app.toast.as_ref().map(|t| t.text.clone()).unwrap_or_default();
    assert!(notice.contains("no longer exists"), "and the climb is explained: \"{notice}\"");
}

/// The other half of §11: "Directories that cannot be read during navigation
/// show a panel with the reason, not a panic". Entering a folder without read
/// permission looked exactly the same as entering an empty one.
#[test]
fn an_unreadable_folder_says_why_nothing_is_shown() {
    use std::os::unix::fs::PermissionsExt;

    let d = TempDir::new().unwrap();
    let secret = d.path().join("secreta");
    fs::create_dir(&secret).unwrap();
    fs::write(secret.join("dentro.txt"), b"x").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();

    // As root there is no permission to deny and there would be nothing to
    // exercise. It is said out loud: a test that skips itself in silence reads
    // like coverage without being it.
    if fs::read_dir(&secret).is_ok() {
        fs::set_permissions(&secret, fs::Permissions::from_mode(0o755)).unwrap();
        eprintln!(
            "skipping an_unreadable_folder_says_why_nothing_is_shown: {:?} can \
             still be read with permissions 000, so this is running as root and \
             there is no read to deny",
            secret
        );
        return;
    }

    let mut app = app_in(&d.path().to_path_buf());
    app.on_event(key('l')); // enters "secreta"
    let (cwd, entries, reason) = (app.cwd.clone(), app.entries.len(), app.listing_error.clone());
    // Give the permissions back BEFORE the `TempDir` is removed: without them
    // it cannot be, and the tree would be left behind on disk.
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(cwd, secret, "you get in all the same: it cannot be read, but it exists");
    assert_eq!(entries, 0, "and there is nothing to list");
    assert_eq!(
        reason.as_deref(),
        Some("permission denied"),
        "an unreadable folder cannot look like an empty folder"
    );
}

#[test]
fn q_quits_and_the_other_keys_do_not() {
    let d = tree();
    let mut app = app_in(&d.path().to_path_buf());
    assert!(matches!(app.on_event(key('j')), Flow::Continue));
    assert!(matches!(app.on_event(key('q')), Flow::Quit));
}
