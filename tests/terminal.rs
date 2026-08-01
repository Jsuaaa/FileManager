//! Which terminal gets asked for a tab, and with exactly what command.
//!
//! The two functions this suite exercises are pure on purpose: choosing the
//! launcher and building the command can be checked to the letter, and the
//! only thing that cannot —the `spawn`— is not tested here, because a suite
//! must not open tabs on the desktop of whoever runs it.
//!
//! The property worth more than all the others: **the folder travels as an
//! argument and never inside the text of the AppleScript**. A folder can be
//! called anything, `a" & (do shell script "…") & "b` included, and that is a
//! name AppleScript would run if it were ever concatenated into the script.

use std::path::Path;

use fm::terminal::{Launcher, command_for, detect};

/// A folder name that is a valid AppleScript injection: a double quote closes
/// the string literal, `&` concatenates, and `do shell script` runs whatever
/// comes next. On a file system it is just a name, and `fm` lists it.
const HOSTILE: &str = "/tmp/a\" & (do shell script \"touch /tmp/fm-pwned\") & \"b";

/// The three launchers that go through `osascript`, which are the ones where
/// concatenating the path would be dangerous.
const APPLESCRIPT_LAUNCHERS: [Launcher; 3] =
    [Launcher::Ghostty, Launcher::ITerm2, Launcher::AppleTerminal];

// --- Which terminal ---------------------------------------------------------

#[test]
fn the_three_known_terminals_are_recognized_by_term_program() {
    assert_eq!(detect(None, Some("ghostty")), Some(Launcher::Ghostty));
    assert_eq!(detect(None, Some("iTerm.app")), Some(Launcher::ITerm2));
    assert_eq!(detect(None, Some("Apple_Terminal")), Some(Launcher::AppleTerminal));
}

/// The value is a brand name and each emulator writes it as it pleases, so the
/// capitalization must not decide whether the terminal is recognized.
#[test]
fn the_capitalization_of_term_program_does_not_matter() {
    assert_eq!(detect(None, Some("Ghostty")), Some(Launcher::Ghostty));
    assert_eq!(detect(None, Some("ITERM.APP")), Some(Launcher::ITerm2));
}

#[test]
fn an_unrecognized_terminal_is_not_guessed() {
    // Better to say so in a toast than to open the wrong application.
    assert_eq!(detect(None, None), None);
    assert_eq!(detect(None, Some("vscode")), None);
    assert_eq!(detect(None, Some("")), None);
}

#[test]
fn fm_terminal_overrides_the_detection() {
    let launcher = detect(Some("wezterm start --cwd {}"), Some("ghostty"));
    assert_eq!(launcher, Some(Launcher::Custom("wezterm start --cwd {}".to_string())));
}

/// It is what makes any other emulator work without `terminal.rs` having to
/// know about it: with nothing recognizable in `TERM_PROGRAM`, `FM_TERMINAL`
/// is still enough.
#[test]
fn fm_terminal_is_enough_on_its_own() {
    assert_eq!(
        detect(Some("kitty --directory {}"), None),
        Some(Launcher::Custom("kitty --directory {}".to_string()))
    );
}

/// `FM_TERMINAL= fm` is not an override: it would leave the launcher with no
/// program to run and the detection, which did know what to do, discarded.
#[test]
fn an_empty_fm_terminal_is_not_an_override() {
    assert_eq!(detect(Some(""), Some("ghostty")), Some(Launcher::Ghostty));
    assert_eq!(detect(Some("   "), Some("ghostty")), Some(Launcher::Ghostty));
}

// --- With what command ------------------------------------------------------

#[test]
fn ghostty_is_asked_over_osascript_with_the_folder_as_the_last_argument() {
    let (program, args) = command_for(&Launcher::Ghostty, Path::new("/tmp/work"));

    assert_eq!(program, "osascript");
    let (folder, script) = args.split_last().expect("the folder goes at the end");
    assert_eq!(folder, "/tmp/work", "the folder is the script's argument");
    assert!(
        script.chunks(2).all(|c| c[0] == "-e"),
        "every line of the script goes in its own -e: {script:?}"
    );
    assert!(
        script.contains(
            &"set t to new tab in (front window) with configuration {initial working directory:(item 1 of argv)}"
                .to_string()
        ),
        "`in (front window)` is not optional: without it AppleScript answers -1708: {script:?}"
    );
    assert!(
        script.first().is_some_and(|e| e == "-e") && script.get(1).is_some_and(|l| l == "on run argv"),
        "the script has to collect the argument: {script:?}"
    );
}

#[test]
fn iterm2_and_terminal_app_are_asked_over_osascript_too() {
    for launcher in [Launcher::ITerm2, Launcher::AppleTerminal] {
        let (program, args) = command_for(&launcher, Path::new("/tmp/work"));
        assert_eq!(program, "osascript", "{launcher:?}");
        assert_eq!(args.last().map(String::as_str), Some("/tmp/work"), "{launcher:?}");
        assert!(
            args.iter().any(|l| l.contains("quoted form of (item 1 of argv)")),
            "the path is quoted for the shell from the argument, not glued into the script: {args:?}"
        );
    }
}

/// The one that matters: a folder whose name is an AppleScript injection has
/// to come out as a loose argument, never inside the text of the script.
#[test]
fn a_hostile_folder_name_does_not_get_into_the_applescript() {
    for launcher in APPLESCRIPT_LAUNCHERS {
        let (_, args) = command_for(&launcher, Path::new(HOSTILE));
        let (folder, script) = args.split_last().expect("the folder goes at the end");

        assert_eq!(folder, HOSTILE, "whole and untouched, as an argument: {launcher:?}");
        assert!(
            script.iter().all(|line| !line.contains("fm-pwned")),
            "the folder name got into the script, where AppleScript would run it: {script:?}"
        );
        assert_eq!(
            args.iter().filter(|a| a.contains("fm-pwned")).count(),
            1,
            "it appears once and only once, and as the argument: {args:?}"
        );
    }
}

#[test]
fn the_custom_command_puts_the_folder_where_the_braces_are() {
    let launcher = Launcher::Custom("wezterm start --cwd {}".to_string());
    let (program, args) = command_for(&launcher, Path::new("/tmp/work"));

    assert_eq!(program, "wezterm");
    assert_eq!(args, vec!["start", "--cwd", "/tmp/work"]);
}

/// Whoever gives a command with no `{}` still wants the terminal to open where
/// they are looking, so the folder goes at the end.
#[test]
fn a_custom_command_with_no_braces_gets_the_folder_at_the_end() {
    let launcher = Launcher::Custom("alacritty --working-directory".to_string());
    let (program, args) = command_for(&launcher, Path::new("/tmp/work"));

    assert_eq!(program, "alacritty");
    assert_eq!(args, vec!["--working-directory", "/tmp/work"]);
}

/// There is no shell in between —nothing gets expanded, nothing gets split
/// again— so a folder with spaces, quotes or `&` in its name arrives as one
/// single argument, glued to the flag if that is how the command asks for it.
#[test]
fn the_folder_of_a_custom_command_is_always_a_single_argument() {
    let launcher = Launcher::Custom("wezterm start --cwd={}".to_string());
    let (program, args) = command_for(&launcher, Path::new(HOSTILE));

    assert_eq!(program, "wezterm");
    assert_eq!(args, vec!["start".to_string(), format!("--cwd={HOSTILE}")]);

    let (_, args) = command_for(&launcher, Path::new("/tmp/two words"));
    assert_eq!(args, vec!["start", "--cwd=/tmp/two words"]);
}
