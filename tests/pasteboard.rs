//! Copying files to the system pasteboard.
//!
//! Every test here writes to an `NSPasteboard::pasteboardWithUniqueName()` and
//! reads it back, so what is checked is the real effect —the types written,
//! the paths, their order and how many— and not a string this suite built for
//! itself. That is what `copy_files_to` taking the pasteboard as a parameter
//! buys, and it is also what keeps the suite from stepping on the clipboard of
//! whoever runs it: the only test that goes through the public `copy_files` is
//! the one where nothing must be written at all, and it proves as much.
//!
//! The whole file is macOS-only because everything in it talks to AppKit.
//! Elsewhere `copy_files` is one line that returns an error, and the compiler
//! already checks the only thing there is to check about it.
#![cfg(target_os = "macos")]

use std::fs;
use std::path::{Path, PathBuf};
use std::slice;

use objc2::rc::Retained;
use objc2_app_kit::NSPasteboard;
use objc2_foundation::{NSArray, NSString};
use tempfile::TempDir;

use fm::pasteboard::{copy_files, copy_files_to};

/// The modern type: one file URL per item. It is what Chrome, Slack and Mail
/// read when something is pasted into them.
const FILE_URL_TYPE: &str = "public.file-url";

/// The old one, a property list with the POSIX paths in it. Finder still reads
/// this one, so losing it would mean a copy that pastes everywhere except in
/// the file manager the feature was modelled on.
const FILENAMES_TYPE: &str = "NSFilenamesPboardType";

/// A temporary folder whose symlinks are already resolved. `TempDir` hands
/// back `/var/folders/…`, which on macOS is a symlink to `/private/var/…`, and
/// that is the spelling the pasteboard gives back; without resolving it first,
/// the tests would be comparing two names for the very same file.
fn temp_dir() -> (TempDir, PathBuf) {
    let dir = TempDir::new().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    (dir, root)
}

fn file_in(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, b"content").unwrap();
    path
}

fn as_string(path: &Path) -> String {
    path.to_string_lossy().to_string()
}

/// The paths another application would read: the property list under
/// `NSFilenamesPboardType`, which is where the order lives.
fn paths_on(pasteboard: &NSPasteboard) -> Vec<String> {
    let list = pasteboard
        .propertyListForType(&NSString::from_str(FILENAMES_TYPE))
        .expect("nothing under NSFilenamesPboardType: a paste into Finder would bring nothing");
    let list = list.downcast::<NSArray>().expect("NSFilenamesPboardType carries a list of paths");
    (0..list.count())
        .map(|i| {
            list.objectAtIndex(i)
                .downcast::<NSString>()
                .expect("every entry of NSFilenamesPboardType is a path")
                .to_string()
        })
        .collect()
}

fn types_on(pasteboard: &NSPasteboard) -> Vec<String> {
    let types = pasteboard.types().expect("a pasteboard that was written to has types");
    (0..types.count()).map(|i| types.objectAtIndex(i).to_string()).collect()
}

fn unique_pasteboard() -> Retained<NSPasteboard> {
    NSPasteboard::pasteboardWithUniqueName()
}

// --- What ends up on the pasteboard -----------------------------------------

#[test]
fn one_file_lands_on_the_pasteboard_whole() {
    let (_dir, root) = temp_dir();
    let file = file_in(&root, "photo.png");
    let pasteboard = unique_pasteboard();

    let copied = copy_files_to(&pasteboard, slice::from_ref(&file)).unwrap();

    assert_eq!(copied, 1, "one file was asked for");
    assert_eq!(paths_on(&pasteboard), vec![as_string(&file)]);
}

/// The order is not decoration: pasting three files into a chat puts them in
/// the order they come out in, and that has to be the order they were marked
/// in.
#[test]
fn three_files_come_out_in_the_order_they_went_in() {
    let (_dir, root) = temp_dir();
    let first = file_in(&root, "1-first.txt");
    let second = file_in(&root, "2-second.txt");
    let third = file_in(&root, "3-third.txt");
    let pasteboard = unique_pasteboard();

    let marked = [first.clone(), second.clone(), third.clone()];
    let copied = copy_files_to(&pasteboard, &marked).unwrap();

    assert_eq!(copied, 3);
    assert_eq!(
        paths_on(&pasteboard),
        vec![as_string(&first), as_string(&second), as_string(&third)],
        "the three paths come back in the order they were given, not sorted or reversed"
    );
}

/// Finder copies folders too, and a file manager that could only copy files
/// would be the odd one out.
#[test]
fn a_folder_is_copied_like_any_other_entry() {
    let (_dir, root) = temp_dir();
    let folder = root.join("2026");
    fs::create_dir(&folder).unwrap();
    file_in(&folder, "inside.txt");
    let pasteboard = unique_pasteboard();

    let copied = copy_files_to(&pasteboard, slice::from_ref(&folder)).unwrap();

    assert_eq!(copied, 1);
    assert_eq!(paths_on(&pasteboard), vec![as_string(&folder)]);
}

/// A name is bytes on a disk, not a shell word: nothing here goes through a
/// shell, so spaces, quotes and ampersands arrive whole and inert.
#[test]
fn a_name_with_spaces_and_quotes_arrives_untouched() {
    let (_dir, root) = temp_dir();
    let file = file_in(&root, "a \"quoted\" name & more.txt");
    let pasteboard = unique_pasteboard();

    let copied = copy_files_to(&pasteboard, slice::from_ref(&file)).unwrap();

    assert_eq!(copied, 1);
    assert_eq!(paths_on(&pasteboard), vec![as_string(&file)]);
}

// --- Paths that are no longer there -----------------------------------------

/// The listing on screen can be out of date —something else deleted the file a
/// second ago— and putting a path that leads nowhere on the clipboard is worse
/// than copying one file fewer: the paste fails somewhere else, far from here.
#[test]
fn a_path_that_is_gone_is_left_out_and_the_others_still_go() {
    let (_dir, root) = temp_dir();
    let first = file_in(&root, "here.txt");
    let gone = root.join("deleted-a-second-ago.txt");
    let third = file_in(&root, "also-here.txt");
    let pasteboard = unique_pasteboard();

    let copied = copy_files_to(&pasteboard, &[first.clone(), gone, third.clone()]).unwrap();

    assert_eq!(copied, 2, "three were asked for and only two were there");
    assert_eq!(paths_on(&pasteboard), vec![as_string(&first), as_string(&third)]);
}

#[test]
fn with_nothing_left_to_copy_it_is_an_error() {
    let (_dir, root) = temp_dir();
    let pasteboard = unique_pasteboard();

    let result = copy_files_to(&pasteboard, &[root.join("one.txt"), root.join("two.txt")]);

    assert!(result.is_err(), "nothing was copied, so there is nothing to report as copied");
    assert!(
        pasteboard.types().is_none_or(|types| types.count() == 0),
        "an error must not leave a half-written pasteboard behind"
    );
}

/// The one test that touches the real clipboard, on purpose: it is the proof
/// that the paths are filtered *before* `clearContents`. If the order were the
/// other way round, pressing `y` on a file that has just been deleted would
/// wipe whatever the user had copied before.
#[test]
fn a_copy_with_nothing_to_copy_leaves_the_real_clipboard_alone() {
    let (_dir, root) = temp_dir();
    let general = NSPasteboard::generalPasteboard();
    let before = general.changeCount();

    let result = copy_files(&[root.join("gone.txt")]);

    assert!(result.is_err());
    assert_eq!(
        general.changeCount(),
        before,
        "the clipboard of whoever runs the suite was written to"
    );
}

// --- The types, which are what makes a paste work ---------------------------

/// These two types are the whole point of going through AppKit: they are what
/// a ⌘C in Finder leaves behind, and what Chrome, Slack, Mail and Finder read
/// when something gets pasted into them. A pasteboard holding the right paths
/// under the wrong types pastes nowhere.
#[test]
fn the_types_written_are_the_ones_other_applications_paste_from() {
    let (_dir, root) = temp_dir();
    let file = file_in(&root, "photo.png");
    let pasteboard = unique_pasteboard();

    copy_files_to(&pasteboard, &[file]).unwrap();

    let types = types_on(&pasteboard);
    assert!(
        types.iter().any(|t| t == FILE_URL_TYPE),
        "without {FILE_URL_TYPE} nothing pastes into Chrome, Slack or Mail: {types:?}"
    );
    assert!(
        types.iter().any(|t| t == FILENAMES_TYPE),
        "without {FILENAMES_TYPE} nothing pastes into Finder: {types:?}"
    );
}

// --- Surviving the process that wrote it ------------------------------------

/// The variable that turns the test below into the child: the paths to copy,
/// one per line.
const CHILD_PATHS: &str = "FM_TEST_COPY_AND_EXIT";

/// Not a test when the runner reaches it: it does nothing and passes. It is the
/// **child** of the test after this one, re-launched from the same binary with
/// `CHILD_PATHS` set, and its job is to copy and exit immediately — which is
/// the whole point of the exercise.
#[test]
fn copy_and_exit_at_once() {
    let Ok(paths) = std::env::var(CHILD_PATHS) else { return };
    let paths: Vec<PathBuf> = paths.lines().map(PathBuf::from).collect();
    let copied = copy_files(&paths).expect("the child could not copy");
    assert_eq!(copied, paths.len(), "the child did not copy everything it was given");
}

/// What `writeObjects` leaves behind is a promise, and the process that made it
/// is the one that has to honour it: with three files copied and the writer
/// gone, only one of them was still on the pasteboard. `fm` does not exit right
/// after a copy, but a `y` followed by a `q` before pasting is neither rare nor
/// forgivable — the file was copied and it is not there.
///
/// It is `#[ignore]`d, and the reason is the same one that keeps the rest of
/// this file on pasteboards of its own: this one **writes to the clipboard of
/// whoever runs the suite**, and there is no giving it back afterwards. It has
/// to. A pasteboard with a name of its own —shared, so a child process can
/// reach it— does not reproduce the defect at all: the promise is only lazy on
/// the general one, and a test on any other pasteboard passes just as happily
/// with the fix removed. Verified by mutation, which is what turned an earlier
/// version of this very test into the thing this repository does not want:
/// green, and looking at nothing.
///
/// To run it: `cargo test --test pasteboard -- --ignored`.
#[test]
#[ignore = "writes to the clipboard of whoever runs the suite; run it on purpose"]
fn the_whole_list_outlives_the_process_that_copied_it() {
    let (_dir, root) = temp_dir();
    let files = [file_in(&root, "a.txt"), file_in(&root, "b.pdf"), file_in(&root, "c.png")];
    let lines: Vec<String> = files.iter().map(|p| as_string(p)).collect();

    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "copy_and_exit_at_once", "--nocapture"])
        .env(CHILD_PATHS, lines.join("\n"))
        .output()
        .expect("the child process could not be launched");
    assert!(
        child.status.success(),
        "the child failed: {}",
        String::from_utf8_lossy(&child.stdout)
    );

    assert_eq!(
        paths_on(&NSPasteboard::generalPasteboard()),
        lines,
        "the writer is gone and the pasteboard lost files with it"
    );
}
