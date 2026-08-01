//! Putting files on the system pasteboard, the way Finder's ⌘C does.
//!
//! It is called `pasteboard` and not `clipboard` because `App::clipboard`
//! already exists and is something else: the cut/paste that `x` fills and `p`
//! empties, which never leaves the application. `pasteboard` is what macOS
//! calls the system one, and the ambiguity goes away without renaming
//! anything.
//!
//! Like [`crate::terminal`], it hangs off the root and not off `fs/`: nothing
//! here modifies the file system, it only reads paths in order to hand them to
//! the operating system.
//!
//! **AppKit is asked directly, not `osascript`.** The three ways were tried
//! before this was written, and the obvious one loses: `set the clipboard to
//! POSIX file …` cannot carry more than one file —a list of furls comes out as
//! an opaque `dyn.…` type nobody knows how to paste—, and the JavaScript
//! bridge of `osascript -l JavaScript` turns `clearContents()` into a property
//! and dies with "is not a function". What AppKit writes is exactly what a ⌘C
//! in Finder writes —`public.file-url`, `NSFilenamesPboardType`, `Apple URL
//! pasteboard type` and the `dyn.…` types derived from them—, which is what
//! makes the paste work in Chrome, in Slack, in Mail and in Finder itself, and
//! it survives the death of the process that wrote it: another process reads
//! the paths back after `fm` is gone, because these are real bytes on the
//! pasteboard server and not lazy promises.
//!
//! And the reason that decides, because it is the one this repository already
//! pays for elsewhere: through AppKit the tests can write to a pasteboard of
//! their own and read it back. With `osascript` there would be no more
//! coverage than building a string and trusting it.

use std::path::PathBuf;

#[cfg(target_os = "macos")]
use {
    objc2::rc::Retained,
    objc2::runtime::ProtocolObject,
    objc2_app_kit::{NSPasteboard, NSPasteboardWriting},
    objc2_foundation::{NSArray, NSString, NSURL},
};

/// Copies these paths to the system pasteboard, exactly as a ⌘C in Finder
/// does, and answers how many made it. Paths that are no longer there are left
/// out —the listing can be out of date, and pasting a file that does not exist
/// is worse than a warning—; if none is left, that is the error.
#[cfg(target_os = "macos")]
pub fn copy_files(paths: &[PathBuf]) -> Result<usize, String> {
    copy_files_to(&NSPasteboard::generalPasteboard(), paths)
}

/// The same, onto the pasteboard it is given. Taking it as a parameter is the
/// whole point of the split: the tests hand it an
/// `NSPasteboard::pasteboardWithUniqueName()` and read back what it wrote —the
/// types, the paths, their order, how many— without stepping on the clipboard
/// of whoever runs the suite. `App::open_files` and `App::spawn_terminal`
/// exist for the same reason.
///
/// It is `#[doc(hidden)]` and not private because `tests/` is a separate crate
/// and would not reach a `pub(crate)`; nothing outside the tests has any
/// business calling it, and the documentation does not offer it.
#[cfg(target_os = "macos")]
#[doc(hidden)]
pub fn copy_files_to(pasteboard: &NSPasteboard, paths: &[PathBuf]) -> Result<usize, String> {
    // `Path::exists` is not the question being asked: it follows symlinks, and
    // a broken one is still an entry that `fm` lists and that Finder copies
    // like any other.
    let present: Vec<&PathBuf> = paths.iter().filter(|p| p.symlink_metadata().is_ok()).collect();
    // Before `clearContents`, and it matters: a copy with nothing to copy must
    // leave what was already on the clipboard where it was.
    if present.is_empty() {
        return Err("no longer on disk".to_string());
    }

    // Not one of these calls needs an `unsafe` block: `generalPasteboard`,
    // `clearContents`, `fileURLWithPath` and `writeObjects` are all marked safe
    // in objc2 0.6, and wrapping them would be an `unused_unsafe` warning,
    // which `clippy -D warnings` turns into an error.
    //
    // `clearContents` is not optional either: without it the write is added on
    // top of what the previous copy left, and the paste would bring both.
    pasteboard.clearContents();
    // Folders go in like files, because Finder copies them too: an `NSURL`
    // does not care which of the two it points at.
    let urls: Vec<Retained<NSURL>> = present
        .iter()
        .map(|p| NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy())))
        .collect();
    let writable: Vec<&ProtocolObject<dyn NSPasteboardWriting>> =
        urls.iter().map(|url| ProtocolObject::from_ref(&**url)).collect();
    if !pasteboard.writeObjects(&NSArray::from_slice(&writable)) {
        return Err("the system pasteboard refused the write".to_string());
    }
    Ok(present.len())
}

/// Outside macOS there is no pasteboard to write to, and saying so is all this
/// can do. The AppKit dependencies are declared per target, so this branch is
/// also what keeps the crate compiling everywhere else.
#[cfg(not(target_os = "macos"))]
pub fn copy_files(paths: &[PathBuf]) -> Result<usize, String> {
    let _ = paths;
    Err("there is no system clipboard outside macOS".to_string())
}
