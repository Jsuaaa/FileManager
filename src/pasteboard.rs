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

use std::path::PathBuf;

/// Copies these paths to the system pasteboard, exactly as a ⌘C in Finder
/// does, and answers how many made it. Paths that are no longer there are left
/// out —the listing can be out of date, and pasting a file that does not exist
/// is worse than a warning—; if none is left, that is the error.
pub fn copy_files(paths: &[PathBuf]) -> Result<usize, String> {
    let _ = paths;
    todo!("wave B fills this in")
}
