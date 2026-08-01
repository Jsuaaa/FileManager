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
use std::process::{Command, Stdio};

/// The script that asks Ghostty for a tab, line by line as `osascript -e`
/// wants them. `in (front window)` is not optional: without it AppleScript
/// answers error -1708, "Can't continue new tab". The `try` covers the one
/// case where that line cannot work —no window open at all—, and there a new
/// window is the closest thing to what was asked for.
///
/// The folder is `item 1 of argv`, never written into these lines. That is
/// the whole reason the script is a constant: a folder called
/// `a" & (do shell script "rm -rf ~") & "b` is data here, and data cannot run.
const GHOSTTY_SCRIPT: &[&str] = &[
    "on run argv",
    "tell application \"Ghostty\"",
    "activate",
    "try",
    "set t to new tab in (front window) with configuration {initial working directory:(item 1 of argv)}",
    "on error",
    "set w to new window with configuration {initial working directory:(item 1 of argv)}",
    "end try",
    "end tell",
    "end run",
];

/// iTerm2 takes two steps: a tab with the default profile, and the `cd` typed
/// into its session, which is how its dictionary gets you into a folder.
/// `quoted form of` is what quotes the path for the shell that is going to
/// read it, and it is applied to the argument, not to a path already glued
/// into the script.
const ITERM2_SCRIPT: &[&str] = &[
    "on run argv",
    "tell application \"iTerm\"",
    "activate",
    "tell current window to create tab with default profile",
    "tell current session of current window to write text (\"cd \" & quoted form of (item 1 of argv))",
    "end tell",
    "end run",
];

/// Terminal.app's `do script` opens a window rather than a tab —tabs are only
/// reachable through System Events keystrokes, which need accessibility
/// permission for something nobody asked for—. Same `quoted form of` as
/// iTerm2, and for the same reason.
const APPLE_TERMINAL_SCRIPT: &[&str] = &[
    "on run argv",
    "tell application \"Terminal\"",
    "activate",
    "do script (\"cd \" & quoted form of (item 1 of argv))",
    "end tell",
    "end run",
];

/// Where the folder goes in an `FM_TERMINAL` command.
const PLACEHOLDER: &str = "{}";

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
    // An `FM_TERMINAL` that is there but empty —`FM_TERMINAL= fm`— is not an
    // override: it would leave the launcher with no program to run and the
    // detection, which did know what to do, already discarded.
    if let Some(command) = fm_terminal.map(str::trim).filter(|c| !c.is_empty()) {
        return Some(Launcher::Custom(command.to_string()));
    }
    // The comparison ignores case because this value is a brand name and each
    // emulator writes it as it pleases ("ghostty", "iTerm.app",
    // "Apple_Terminal"); what is being asked is which of the three it is.
    let program = term_program?.trim();
    if program.eq_ignore_ascii_case("ghostty") {
        Some(Launcher::Ghostty)
    } else if program.eq_ignore_ascii_case("iTerm.app") {
        Some(Launcher::ITerm2)
    } else if program.eq_ignore_ascii_case("Apple_Terminal") {
        Some(Launcher::AppleTerminal)
    } else {
        None
    }
}

/// The command that opens a tab on `dir`, as program plus arguments, without
/// running it. It is a separate function because it is the part worth
/// testing: that the path travels as an argument and never concatenated into
/// the script is what keeps a folder named `a" & (do shell script "…") & "b`
/// from executing anything.
pub fn command_for(launcher: &Launcher, dir: &Path) -> (String, Vec<String>) {
    let folder = dir.to_string_lossy().to_string();
    match launcher {
        Launcher::Ghostty => osascript(GHOSTTY_SCRIPT, folder),
        Launcher::ITerm2 => osascript(ITERM2_SCRIPT, folder),
        Launcher::AppleTerminal => osascript(APPLE_TERMINAL_SCRIPT, folder),
        Launcher::Custom(command) => custom(command, folder),
    }
}

/// `osascript -e <line> -e <line> … <folder>`: the script in as many `-e` as
/// it has lines, and the folder after them, which is what `on run argv`
/// collects.
fn osascript(script: &[&str], folder: String) -> (String, Vec<String>) {
    let mut args = Vec::with_capacity(script.len() * 2 + 1);
    for line in script {
        args.push("-e".to_string());
        args.push((*line).to_string());
    }
    args.push(folder);
    ("osascript".to_string(), args)
}

/// The `FM_TERMINAL` command, split into program and arguments. There is no
/// shell in between —nothing is expanded, nothing is quoted— so it is split on
/// whitespace and every `{}` becomes the folder, as one single argument: even
/// `--cwd={}` stays a single one, and a folder with spaces, quotes or `&`
/// arrives whole and inert. A command with no `{}` gets it at the end, because
/// opening a terminal somewhere else is not what was asked for.
fn custom(command: &str, folder: String) -> (String, Vec<String>) {
    let mut words = command.split_whitespace();
    let program = words.next().unwrap_or_default().to_string();
    let rest: Vec<&str> = words.collect();
    let placed = rest.iter().any(|w| w.contains(PLACEHOLDER));
    let mut args: Vec<String> = rest.iter().map(|w| w.replace(PLACEHOLDER, &folder)).collect();
    if !placed {
        args.push(folder);
    }
    (program, args)
}

/// What came of asking for a tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opened {
    /// The tab opened, and the command —if there was one— went with it.
    Ran,
    /// The tab opened, but there was nowhere to put the command: an
    /// `FM_TERMINAL` without `{cmd}` says where the folder goes and nothing
    /// else. It is not a failure —the tab is there— but it cannot be silent
    /// either: whoever pressed the key is waiting for a session that never
    /// started.
    WithoutCommand,
}

/// Opens a terminal tab on `dir` and runs `run` in it, if there is anything to
/// run. Returns the reason on failure so the caller can put it in a toast: not
/// being able to open a terminal is an inconvenience, never a reason to take
/// down a file manager.
pub fn run_here(dir: &Path, run: Option<&str>) -> Result<Opened, String> {
    let _ = (dir, run);
    todo!("wave B fills this in")
}

/// Opens a terminal tab on `dir`. Returns the reason on failure so the caller
/// can put it in a toast: not being able to open a terminal is an
/// inconvenience, never a reason to take down a file manager.
pub fn open_here(dir: &Path) -> Result<(), String> {
    let fm_terminal = std::env::var("FM_TERMINAL").ok();
    let term_program = std::env::var("TERM_PROGRAM").ok();
    let launcher = detect(fm_terminal.as_deref(), term_program.as_deref()).ok_or_else(|| {
        format!(
            "unknown terminal ({}): set FM_TERMINAL to the command that opens one, with {PLACEHOLDER} where the folder goes",
            term_program.as_deref().unwrap_or("TERM_PROGRAM is not set"),
        )
    })?;
    let (program, args) = command_for(&launcher, dir);

    // The three streams go to /dev/null: the child inherits ours, and ours is
    // the alternate screen with the interface drawn on it. One line of
    // AppleScript complaining would be painted on top of the listing, with no
    // one able to say where it came from.
    //
    // And it is spawned without waiting: the first time, macOS asks for
    // permission to control the other application with a dialog of its own,
    // and waiting for the answer would freeze `fm` —keyboard included— for as
    // long as that dialog is up. What can be reported this way is what
    // actually goes wrong in practice: a program that does not exist, which is
    // an `FM_TERMINAL` with a typo in it. The price is that each launcher is
    // left as a zombie entry —nobody waits for it— until `fm` exits and its
    // children are reaped: one entry per press of `t`, which costs nothing
    // next to an interface that stops answering.
    Command::new(&program)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("{program}: {e}"))
}
