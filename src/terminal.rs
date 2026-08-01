//! Opening a terminal on a given folder —a tab, or a split of the pane already
//! there— with or without a command running in it.
//!
//! This does not belong in `fs/`: nothing here touches the file system. It is
//! the one place that knows how to ask each terminal emulator for a new
//! terminal, which is a question with a different answer per emulator and per
//! platform, and one that not every emulator can answer in full.
//!
//! The split is deliberate: [`detect`], [`command_for`] and [`outcome_for`]
//! are pure and get tested, and only [`run_here`] spawns anything. A suite
//! must not open windows on the desktop of whoever runs it — the same reason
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

/// The same tab, with a command run in it. Which property does that was
/// measured on a real Ghostty, not deduced from its dictionary, and the answer
/// is not the obvious one:
///
/// - `command:` runs the program **instead of** the shell. It inherits neither
///   the login `PATH` —`command:"claude"` closed the tab without running
///   anything, because that binary lives in `~/.local/bin`— nor the shell's
///   configuration, and when the program exits there is no shell left behind.
/// - `initial input:` runs the very same command **inside the usual shell**:
///   the `PATH`, the prompt and the configuration are those of any other tab,
///   and quitting the program leaves the tab open in the right folder, ready
///   to keep working. That is what "open me a terminal with X" means.
///
/// The `return` that submits the line is put here, by the script, and never by
/// the argument: the command travels as `item 2 of argv` and stays data all
/// the way in, exactly like the folder. The fallback window gets it too —
/// pressing the key with no Ghostty window open still means "run this".
const GHOSTTY_RUN_SCRIPT: &[&str] = &[
    "on run argv",
    "tell application \"Ghostty\"",
    "activate",
    "try",
    "set t to new tab in (front window) with configuration {initial working directory:(item 1 of argv), initial input:((item 2 of argv) & return)}",
    "on error",
    "set w to new window with configuration {initial working directory:(item 1 of argv), initial input:((item 2 of argv) & return)}",
    "end try",
    "end tell",
    "end run",
];

/// Splitting the pane that is already there, which is how one works with
/// Claude Code beside the file manager. Measured on a real Ghostty on
/// 2026-08-01 —the pane came up beside the one in front, in the folder that
/// arrived as an argument, with the command running inside it— and not read out
/// of the dictionary: this file only carries AppleScript somebody has watched
/// work.
///
/// `focused terminal of selected tab of front window` is the long way round on
/// purpose. Every terminal has a stable `id` in the dictionary, but
/// `first terminal whose id is "…"` does not resolve —error -1719— so the only
/// way to name one is to walk down from the window in front, which is anyway
/// the one whoever pressed the key is looking at.
///
/// The direction is written into the script, and that is the whole reason
/// there are four of these instead of one with a hole in it: `right` and `down`
/// are AppleScript keywords —Ghostty declares them as an enumeration of its
/// own— and a keyword cannot arrive as `item 3 of argv`, because an argument is
/// text and text is not a keyword. What keeps that from being the very
/// concatenation the rest of this file goes out of its way to avoid is where
/// those two words come from: [`Placement`], a closed enum of the program that
/// nothing read off the disk can reach. The folder and the command still travel
/// as arguments, exactly as everywhere else.
///
/// The `try` covers the one case where the first line cannot work: with no
/// window open there is no terminal to split, and a new window is the closest
/// thing to what was asked for. Same shape, same reason, as [`GHOSTTY_SCRIPT`].
const GHOSTTY_SPLIT_RIGHT_SCRIPT: &[&str] = &[
    "on run argv",
    "tell application \"Ghostty\"",
    "activate",
    "try",
    "set s to split (focused terminal of selected tab of front window) direction right with configuration {initial working directory:(item 1 of argv)}",
    "on error",
    "set w to new window with configuration {initial working directory:(item 1 of argv)}",
    "end try",
    "end tell",
    "end run",
];

/// The split to the right with something running in it, which is the shape the
/// recipe was verified in. `initial input` and the `return` that submits it are
/// the script's, and the command is `item 2 of argv`: the same arrangement, and
/// for the same measured reasons, as [`GHOSTTY_RUN_SCRIPT`]. The fallback
/// window carries the command too — asking for a split with no Ghostty window
/// open still means "run this".
const GHOSTTY_SPLIT_RIGHT_RUN_SCRIPT: &[&str] = &[
    "on run argv",
    "tell application \"Ghostty\"",
    "activate",
    "try",
    "set s to split (focused terminal of selected tab of front window) direction right with configuration {initial working directory:(item 1 of argv), initial input:((item 2 of argv) & return)}",
    "on error",
    "set w to new window with configuration {initial working directory:(item 1 of argv), initial input:((item 2 of argv) & return)}",
    "end try",
    "end tell",
    "end run",
];

/// The split below, which is what `j` asks for. Word for word
/// [`GHOSTTY_SPLIT_RIGHT_SCRIPT`] with the one keyword that cannot travel as an
/// argument changed.
const GHOSTTY_SPLIT_DOWN_SCRIPT: &[&str] = &[
    "on run argv",
    "tell application \"Ghostty\"",
    "activate",
    "try",
    "set s to split (focused terminal of selected tab of front window) direction down with configuration {initial working directory:(item 1 of argv)}",
    "on error",
    "set w to new window with configuration {initial working directory:(item 1 of argv)}",
    "end try",
    "end tell",
    "end run",
];

/// The split below with something running in it: [`GHOSTTY_SPLIT_RIGHT_RUN_SCRIPT`]
/// with the direction changed, and nothing else.
const GHOSTTY_SPLIT_DOWN_RUN_SCRIPT: &[&str] = &[
    "on run argv",
    "tell application \"Ghostty\"",
    "activate",
    "try",
    "set s to split (focused terminal of selected tab of front window) direction down with configuration {initial working directory:(item 1 of argv), initial input:((item 2 of argv) & return)}",
    "on error",
    "set w to new window with configuration {initial working directory:(item 1 of argv), initial input:((item 2 of argv) & return)}",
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

/// iTerm2 with a command: the same `cd`, and the command behind it on the same
/// line. Here the command *is* concatenated into what the shell will
/// interpret, and there is no way around it: a shell runs what it reads, so
/// asking it to run something means writing it a line.
///
/// That is not the folder's case, and the difference is the point. The folder
/// is a name found on disk —anyone can create one— so it stays behind
/// `quoted form of` and inert. The command is a constant of the program or the
/// value of `FM_CLAUDE`: something whoever runs `fm` wrote for their own
/// shell, exactly like `FM_TERMINAL` already is. Neither of the two is written
/// into the text of the script; both arrive as arguments, which is what keeps
/// AppleScript itself from ever being the one that runs them.
const ITERM2_RUN_SCRIPT: &[&str] = &[
    "on run argv",
    "tell application \"iTerm\"",
    "activate",
    "tell current window to create tab with default profile",
    "tell current session of current window to write text (\"cd \" & quoted form of (item 1 of argv) & \"; \" & (item 2 of argv))",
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

/// Terminal.app with a command: the `cd` it already does and the command
/// behind it, on the same line and for the same reasons as [`ITERM2_RUN_SCRIPT`].
const APPLE_TERMINAL_RUN_SCRIPT: &[&str] = &[
    "on run argv",
    "tell application \"Terminal\"",
    "activate",
    "do script (\"cd \" & quoted form of (item 1 of argv) & \"; \" & (item 2 of argv))",
    "end tell",
    "end run",
];

/// Where the folder goes in an `FM_TERMINAL` command.
const FOLDER_PLACEHOLDER: &str = "{}";

/// Where the command goes in an `FM_TERMINAL` command, when it says. It is
/// optional on purpose: a template written before any of this existed keeps
/// opening tabs exactly as it did. What it cannot do is swallow a command in
/// silence, hence [`Opened::WithoutCommand`].
const COMMAND_PLACEHOLDER: &str = "{cmd}";

/// Where the terminal opens. It is what the dialog `T` and `C` put up asks,
/// and the reason it is asked at all: working with Claude Code beside the file
/// manager means a split of the tab that is already open, not a tab that
/// covers it.
///
/// The two directions are the ones the program navigates with —`l` goes right
/// and `j` goes down everywhere else in it— so there is no second vocabulary
/// to learn. Left and up are not here because nobody asked for them: the
/// window manager is Ghostty's, not this one's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Tab,
    SplitRight,
    SplitDown,
}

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
    /// folder and `{cmd}`, if it is there, for the command. It overrides the
    /// detection, and it is what makes any other emulator work without this
    /// file having to know about it.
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

/// The command that opens a terminal on `dir` where `at` says, with `run` going
/// in it, as program plus arguments and without running any of it. It is a
/// separate function because it is the part worth testing: that the path
/// travels as an argument and never concatenated into the script is what keeps
/// a folder named `a" & (do shell script "…") & "b` from executing anything.
///
/// Each emulator has one script per case rather than one script with holes in
/// it: what gets sent is then readable in full, right here, and nothing about
/// the tab that `t` has always opened changes when `run` is `None`.
pub fn command_for(
    launcher: &Launcher,
    dir: &Path,
    run: Option<&str>,
    at: Placement,
) -> (String, Vec<String>) {
    let folder = dir.to_string_lossy().to_string();
    match (launcher, run) {
        (Launcher::Ghostty, run) => osascript(ghostty_script(at, run), folder, run),
        // The other three take no notice of `at` and open the tab they have
        // always opened. iTerm2 does announce `split vertically` in its
        // dictionary, but there is no iTerm2 on this machine to watch it work,
        // and this file does not carry a recipe nobody has seen run: it was by
        // measuring, and not by reading, that Ghostty's `command:` turned out
        // to close the tab without running anything. A tab is not what was
        // asked for, so `outcome_for` answers `as_placed: false` and the toast
        // says so, which is the same way of not keeping quiet that an
        // `FM_TERMINAL` with no `{cmd}` already gets. The day someone can
        // verify iTerm2, the hole is right here.
        (Launcher::ITerm2, None) => osascript(ITERM2_SCRIPT, folder, None),
        (Launcher::ITerm2, Some(command)) => osascript(ITERM2_RUN_SCRIPT, folder, Some(command)),
        (Launcher::AppleTerminal, None) => osascript(APPLE_TERMINAL_SCRIPT, folder, None),
        (Launcher::AppleTerminal, Some(command)) => {
            osascript(APPLE_TERMINAL_RUN_SCRIPT, folder, Some(command))
        }
        (Launcher::Custom(template), run) => custom(template, folder, run),
    }
}

/// Which of Ghostty's six scripts to send: where the terminal goes, and whether
/// there is anything to run in it. Six texts and not one assembled here for the
/// reason written on [`GHOSTTY_SPLIT_RIGHT_SCRIPT`] —the direction is a keyword
/// and cannot be an argument— and the choice is a `match` over a closed enum so
/// that adding a placement without writing its script does not compile.
fn ghostty_script(at: Placement, run: Option<&str>) -> &'static [&'static str] {
    match (at, run) {
        (Placement::Tab, None) => GHOSTTY_SCRIPT,
        (Placement::Tab, Some(_)) => GHOSTTY_RUN_SCRIPT,
        (Placement::SplitRight, None) => GHOSTTY_SPLIT_RIGHT_SCRIPT,
        (Placement::SplitRight, Some(_)) => GHOSTTY_SPLIT_RIGHT_RUN_SCRIPT,
        (Placement::SplitDown, None) => GHOSTTY_SPLIT_DOWN_SCRIPT,
        (Placement::SplitDown, Some(_)) => GHOSTTY_SPLIT_DOWN_RUN_SCRIPT,
    }
}

/// `osascript -e <line> -e <line> … <folder> [<command>]`: the script in as
/// many `-e` as it has lines, and behind them the folder and, when there is
/// one, the command. They are what `on run argv` collects as items 1 and 2.
fn osascript(script: &[&str], folder: String, run: Option<&str>) -> (String, Vec<String>) {
    let mut args = Vec::with_capacity(script.len() * 2 + 2);
    for line in script {
        args.push("-e".to_string());
        args.push((*line).to_string());
    }
    args.push(folder);
    if let Some(command) = run {
        args.push(command.to_string());
    }
    ("osascript".to_string(), args)
}

/// The `FM_TERMINAL` command, split into program and arguments. There is no
/// shell in between —nothing is expanded, nothing is quoted— so it is split on
/// whitespace and every `{}` becomes the folder and every `{cmd}` the command,
/// each as one single argument: even `--cwd={}` stays a single one, and a
/// folder with spaces, quotes or `&` arrives whole and inert. A command with
/// no `{}` gets the folder at the end, because opening a terminal somewhere
/// else is not what was asked for.
///
/// With nothing to run, the words carrying `{cmd}` leave with the command they
/// were carrying: an empty argument is not the same as no argument, and `-e ""`
/// asks the emulator to run a program whose name is the empty string. Which is
/// why a template that hangs the command off a flag —`… -e {cmd}`— is better
/// written with the command last: the flag itself cannot be guessed away, and
/// `t`, which runs nothing, would leave it there with nothing behind it.
fn custom(command: &str, folder: String, run: Option<&str>) -> (String, Vec<String>) {
    let mut words = command.split_whitespace();
    let program = words.next().unwrap_or_default().to_string();
    let kept: Vec<&str> = words
        .filter(|w| run.is_some() || !w.contains(COMMAND_PLACEHOLDER))
        .collect();
    // Asked of what survives, not of the template: a `{}` that left with the
    // command is a folder that never arrives, and the tab has to open
    // somewhere.
    let placed = kept.iter().any(|w| w.contains(FOLDER_PLACEHOLDER));
    let mut args: Vec<String> = kept
        .iter()
        .map(|w| expand(w, &folder, run.unwrap_or_default()))
        .collect();
    if !placed {
        args.push(folder);
    }
    (program, args)
}

/// Both placeholders replaced in a single pass over the word, which is not the
/// same as two `replace` calls one after the other: those would look for the
/// second placeholder inside what the first one just wrote, so a folder
/// actually named `{cmd}` would end up with the command spliced into its path.
/// What goes in is data and stays data.
fn expand(word: &str, folder: &str, command: &str) -> String {
    let mut out = String::with_capacity(word.len());
    let mut rest = word;
    while let Some(brace) = rest.find('{') {
        out.push_str(&rest[..brace]);
        rest = &rest[brace..];
        if let Some(tail) = rest.strip_prefix(FOLDER_PLACEHOLDER) {
            out.push_str(folder);
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix(COMMAND_PLACEHOLDER) {
            out.push_str(command);
            rest = tail;
        } else {
            // A brace that opens nothing is part of the name of something.
            out.push('{');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// What came of asking for a terminal. Two answers and not one, because two
/// independent things can come out half right and neither of them may be the
/// one that gets swallowed: an `FM_TERMINAL` with no `{cmd}` that is asked for
/// a split fails at both at once, and an enum would have had to pick which one
/// to keep quiet about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opened {
    /// The command went with it, or there was none to lose. `false` is an
    /// `FM_TERMINAL` that says where the folder goes and nothing else: the tab
    /// is there, so it is not a failure, but staying quiet would leave whoever
    /// pressed the key waiting for a session that never started.
    pub ran_command: bool,
    /// It opened where it was asked to. `false` is a split that came out a
    /// tab, which is what every launcher that cannot split answers.
    pub as_placed: bool,
}

/// What [`run_here`] will report if the terminal opens, worked out without
/// spawning anything so that it can be tested. The three known emulators always
/// have somewhere to put a command; an `FM_TERMINAL` only has one if it says
/// where with `{cmd}`.
///
/// The two answers are worked out apart because they fail apart: an
/// `FM_TERMINAL` with no `{cmd}` asked for a split loses the command *and*
/// comes out a tab, and whoever pressed the key needs to be told both.
pub fn outcome_for(launcher: &Launcher, run: Option<&str>, at: Placement) -> Opened {
    let ran_command = match launcher {
        Launcher::Custom(template) => run.is_none() || takes_command(template),
        _ => true,
    };
    // A tab always lands where it was asked for; a split only does in Ghostty,
    // which is the one emulator whose recipe could be verified on this machine.
    // Anywhere else the split comes out a tab, and saying it opened as asked
    // would be a lie the toast then repeats.
    let as_placed = at == Placement::Tab || matches!(launcher, Launcher::Ghostty);
    Opened { ran_command, as_placed }
}

/// Whether an `FM_TERMINAL` template says where the command goes. It asks the
/// arguments only, which are the ones [`custom`] expands: a template whose
/// *program* is `{cmd}` has no emulator left to open the tab with.
fn takes_command(template: &str) -> bool {
    template.split_whitespace().skip(1).any(|w| w.contains(COMMAND_PLACEHOLDER))
}

/// Opens a terminal on `dir` where `at` says and runs `run` in it, if there is
/// anything to run. Returns the reason on failure so the caller can put it in a
/// toast: not being able to open a terminal is an inconvenience, never a reason
/// to take down a file manager. Succeeding is not always the end of the story
/// either, which is what [`Opened`] is for.
pub fn run_here(dir: &Path, run: Option<&str>, at: Placement) -> Result<Opened, String> {
    let fm_terminal = std::env::var("FM_TERMINAL").ok();
    let term_program = std::env::var("TERM_PROGRAM").ok();
    let launcher = detect(fm_terminal.as_deref(), term_program.as_deref()).ok_or_else(|| {
        format!(
            "unknown terminal ({}): set FM_TERMINAL to the command that opens one, with {FOLDER_PLACEHOLDER} for the folder and {COMMAND_PLACEHOLDER} for what runs in it",
            term_program.as_deref().unwrap_or("TERM_PROGRAM is not set"),
        )
    })?;
    let (program, args) = command_for(&launcher, dir, run, at);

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
    // children are reaped: one entry per press of `t` or `C`, which costs
    // nothing next to an interface that stops answering.
    Command::new(&program)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| outcome_for(&launcher, run, at))
        .map_err(|e| format!("{program}: {e}"))
}

/// Opens a terminal tab on `dir` with nothing running in it, which is what `t`
/// used to do and `T` does now: [`run_here`] with no command and in a tab, down
/// to the last argument. It stays as its own function because there is nothing
/// to report back when there was neither a command to lose nor a split to fail
/// at.
pub fn open_here(dir: &Path) -> Result<(), String> {
    run_here(dir, None, Placement::Tab).map(|_| ())
}
