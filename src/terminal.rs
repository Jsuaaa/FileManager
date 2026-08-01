//! Opening a terminal tab on a given folder.
//!
//! This does not belong in `fs/`: nothing here touches the file system. It is
//! the one place that knows how to ask each terminal emulator for a new tab,
//! which is a question with a different answer per emulator and per platform.
//!
//! The split is deliberate: [`detect`] and [`command_for`] are pure and get
//! tested, and only [`open_here`] spawns anything. A suite must not open
//! windows on the desktop of whoever runs it — the same reason
//! `App::open_files` exists.

use std::path::Path;

/// How this machine is asked for a new terminal tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launcher {
    /// Ghostty, driven over AppleScript. It is the only way to get a new
    /// **tab** in the window that is already open: `open -a Ghostty <dir>`
    /// only brings the application to the front, and `ghostty +new-window`
    /// answers "is not supported on this platform" on macOS.
    Ghostty,
    /// iTerm2, also over AppleScript.
    ITerm2,
    /// macOS' own Terminal.app.
    AppleTerminal,
    /// Whatever the user put in `FM_TERMINAL`, with `{}` standing for the
    /// folder. It overrides the detection, and it is what makes any other
    /// emulator work without this file having to know about it.
    Custom(String),
}

/// Which terminal to ask, read from the environment: `FM_TERMINAL` first —it
/// is the override— and `TERM_PROGRAM` after, which every emulator worth the
/// name sets. `None` when neither says anything recognizable: better to say
/// so in a toast than to guess and open the wrong application.
pub fn detect(fm_terminal: Option<&str>, term_program: Option<&str>) -> Option<Launcher> {
    let _ = (fm_terminal, term_program);
    todo!("wave C, task 9")
}

/// The command that opens a tab on `dir`, as program plus arguments, without
/// running it. It is a separate function because it is the part worth
/// testing: that the path travels as an argument and never concatenated into
/// the script is what keeps a folder named `a" & (do shell script "…") & "b`
/// from executing anything.
pub fn command_for(launcher: &Launcher, dir: &Path) -> (String, Vec<String>) {
    let _ = (launcher, dir);
    todo!("wave C, task 9")
}

/// Opens a terminal tab on `dir`. Returns the reason on failure so the caller
/// can put it in a toast: not being able to open a terminal is an
/// inconvenience, never a reason to take down a file manager.
pub fn open_here(dir: &Path) -> Result<(), String> {
    let _ = dir;
    todo!("wave C, task 9")
}
