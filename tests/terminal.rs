//! Which terminal gets asked for a tab, with exactly what command, and with
//! what running in it.
//!
//! The three functions this suite exercises are pure on purpose: choosing the
//! launcher, building the command and knowing whether the command has anywhere
//! to land can be checked to the letter, and the only thing that cannot —the
//! `spawn`— is not tested here, because a suite must not open tabs on the
//! desktop of whoever runs it.
//!
//! The property worth more than all the others: **the folder travels as an
//! argument and never inside the text of the AppleScript**. A folder can be
//! called anything, `a" & (do shell script "…") & "b` included, and that is a
//! name AppleScript would run if it were ever concatenated into the script.
//! The command travels the same way even though it does not have to: it comes
//! from whoever runs `fm`, not from a name found on disk.

use std::path::Path;

use fm::terminal::{Launcher, Placement, command_for, detect, outcome_for};

/// A folder name that is a valid AppleScript injection: a double quote closes
/// the string literal, `&` concatenates, and `do shell script` runs whatever
/// comes next. On a file system it is just a name, and `fm` lists it.
const HOSTILE: &str = "/tmp/a\" & (do shell script \"touch /tmp/fm-pwned\") & \"b";

/// What a `C` press would ask to run. It has a space in it, which is how these
/// tests notice a command that got split into two arguments on the way.
const CLAUDE: &str = "claude --continue";

/// A command carrying the two characters that would matter if it were ever
/// written into the script instead of handed over as an argument.
const QUOTED_COMMAND: &str = "claude -p \"one & two\"";

/// The three launchers that go through `osascript`, which are the ones where
/// concatenating the path would be dangerous.
const APPLESCRIPT_LAUNCHERS: [Launcher; 3] =
    [Launcher::Ghostty, Launcher::ITerm2, Launcher::AppleTerminal];

/// Splits what `command_for` built into the script —pairs of `-e` and a line—
/// and the arguments behind it, which are the ones `on run argv` collects.
/// Where the split falls is not assumed: the script ends where the `-e` pairs
/// stop, so the same helper reads a command with a run and one without.
fn script_and_argv(args: &[String]) -> (&[String], &[String]) {
    let end = args.chunks(2).position(|c| c[0] != "-e").map_or(args.len(), |pairs| pairs * 2);
    args.split_at(end)
}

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
    let (program, args) = command_for(&Launcher::Ghostty, Path::new("/tmp/work"), None, Placement::Tab);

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
        let (program, args) = command_for(&launcher, Path::new("/tmp/work"), None, Placement::Tab);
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
/// Having something to run changes the script but not that.
#[test]
fn a_hostile_folder_name_does_not_get_into_the_applescript() {
    for launcher in APPLESCRIPT_LAUNCHERS {
        for run in [None, Some(CLAUDE)] {
            let (_, args) = command_for(&launcher, Path::new(HOSTILE), run, Placement::Tab);
            let (script, argv) = script_and_argv(&args);

            assert_eq!(
                argv.first().map(String::as_str),
                Some(HOSTILE),
                "whole and untouched, as the first argument: {launcher:?} with {run:?}"
            );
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
}

#[test]
fn the_custom_command_puts_the_folder_where_the_braces_are() {
    let launcher = Launcher::Custom("wezterm start --cwd {}".to_string());
    let (program, args) = command_for(&launcher, Path::new("/tmp/work"), None, Placement::Tab);

    assert_eq!(program, "wezterm");
    assert_eq!(args, vec!["start", "--cwd", "/tmp/work"]);
}

/// Whoever gives a command with no `{}` still wants the terminal to open where
/// they are looking, so the folder goes at the end.
#[test]
fn a_custom_command_with_no_braces_gets_the_folder_at_the_end() {
    let launcher = Launcher::Custom("alacritty --working-directory".to_string());
    let (program, args) = command_for(&launcher, Path::new("/tmp/work"), None, Placement::Tab);

    assert_eq!(program, "alacritty");
    assert_eq!(args, vec!["--working-directory", "/tmp/work"]);
}

/// There is no shell in between —nothing gets expanded, nothing gets split
/// again— so a folder with spaces, quotes or `&` in its name arrives as one
/// single argument, glued to the flag if that is how the command asks for it.
#[test]
fn the_folder_of_a_custom_command_is_always_a_single_argument() {
    let launcher = Launcher::Custom("wezterm start --cwd={}".to_string());
    let (program, args) = command_for(&launcher, Path::new(HOSTILE), None, Placement::Tab);

    assert_eq!(program, "wezterm");
    assert_eq!(args, vec!["start".to_string(), format!("--cwd={HOSTILE}")]);

    let (_, args) = command_for(&launcher, Path::new("/tmp/two words"), None, Placement::Tab);
    assert_eq!(args, vec!["start", "--cwd=/tmp/two words"]);
}

// --- And with what running in it --------------------------------------------

/// The recipe that was measured on a real Ghostty: `initial input` runs the
/// command inside the usual shell —`PATH`, prompt and configuration included,
/// and a shell still alive when the program exits— where `command` would have
/// replaced the shell with it.
#[test]
fn ghostty_runs_the_command_through_initial_input_and_gets_it_as_an_argument() {
    let (program, args) = command_for(&Launcher::Ghostty, Path::new("/tmp/work"), Some(CLAUDE), Placement::Tab);

    assert_eq!(program, "osascript");
    let (script, argv) = script_and_argv(&args);
    assert_eq!(argv, ["/tmp/work", CLAUDE], "the folder first and the command second, as argv");
    assert!(
        script.contains(
            &"set t to new tab in (front window) with configuration {initial working directory:(item 1 of argv), initial input:((item 2 of argv) & return)}"
                .to_string()
        ),
        "the `return` that runs the line is the script's, never the argument's: {script:?}"
    );
    assert!(
        script.iter().any(|l| l.starts_with("set w to new window") && l.contains("initial input")),
        "with no window open at all the command still has to run: {script:?}"
    );
    assert!(
        script.iter().all(|line| !line.contains("claude")),
        "the command has no business inside the text of the script: {script:?}"
    );
}

/// A shell runs what it reads, so telling it to run something means writing it
/// a line: that is why the command ends up concatenated here and the folder
/// never does. The folder stays behind `quoted form of`, inert.
#[test]
fn iterm2_and_terminal_app_write_the_command_behind_the_cd() {
    for launcher in [Launcher::ITerm2, Launcher::AppleTerminal] {
        let (_, args) = command_for(&launcher, Path::new("/tmp/work"), Some(CLAUDE), Placement::Tab);
        let (script, argv) = script_and_argv(&args);

        assert_eq!(argv, ["/tmp/work", CLAUDE], "{launcher:?}");
        assert!(
            script
                .iter()
                .any(|l| l.contains("quoted form of (item 1 of argv) & \"; \" & (item 2 of argv)")),
            "the command goes behind the cd, and the folder stays quoted: {script:?}"
        );
        assert!(
            script.iter().all(|line| !line.contains("claude")),
            "neither of the two is written into the script: {script:?}"
        );
    }
}

/// The command is not a name found on disk, but it is handed over as an
/// argument all the same: quotes and `&` in it are characters, not syntax.
#[test]
fn a_command_with_quotes_does_not_get_into_the_applescript_either() {
    for launcher in APPLESCRIPT_LAUNCHERS {
        let (_, args) = command_for(&launcher, Path::new("/tmp/work"), Some(QUOTED_COMMAND), Placement::Tab);
        let (script, argv) = script_and_argv(&args);

        assert_eq!(
            argv.last().map(String::as_str),
            Some(QUOTED_COMMAND),
            "whole and untouched, as an argument: {launcher:?}"
        );
        assert!(
            script.iter().all(|line| !line.contains("one & two")),
            "the command got into the script: {script:?}"
        );
    }
}

#[test]
fn the_custom_command_puts_the_command_where_cmd_is() {
    let launcher = Launcher::Custom("wezterm start --cwd {} -- {cmd}".to_string());
    let (program, args) = command_for(&launcher, Path::new("/tmp/work"), Some(CLAUDE), Placement::Tab);

    assert_eq!(program, "wezterm");
    assert_eq!(args, vec!["start", "--cwd", "/tmp/work", "--", CLAUDE]);
}

/// Same as the folder: there is no shell in between, so a command with spaces
/// or quotes arrives as one single argument, glued to the flag when that is
/// how the emulator asks for it.
#[test]
fn the_command_of_a_custom_command_is_always_a_single_argument() {
    let launcher = Launcher::Custom("emu --cwd={} --command={cmd}".to_string());
    let (program, args) = command_for(&launcher, Path::new("/tmp/work"), Some(QUOTED_COMMAND), Placement::Tab);

    assert_eq!(program, "emu");
    assert_eq!(args, vec!["--cwd=/tmp/work".to_string(), format!("--command={QUOTED_COMMAND}")]);
}

/// An `FM_TERMINAL` written before `{cmd}` existed —or by someone who only
/// ever presses `t`— still opens its tab where it was asked to. What it must
/// not do is swallow the command in silence: whoever pressed the key would sit
/// waiting for a session that never started.
#[test]
fn a_custom_command_with_no_cmd_placeholder_says_so_instead_of_swallowing_it() {
    let launcher = Launcher::Custom("kitty --directory {}".to_string());

    assert!(!outcome_for(&launcher, Some(CLAUDE), Placement::Tab).ran_command);

    let (program, args) = command_for(&launcher, Path::new("/tmp/work"), Some(CLAUDE), Placement::Tab);
    assert_eq!(program, "kitty");
    assert_eq!(args, vec!["--directory", "/tmp/work"], "the tab still opens where it was asked");
    assert!(
        args.iter().all(|a| !a.contains("claude")),
        "and the command is not smuggled in as an argument nobody asked for: {args:?}"
    );
}

/// The other side of the same coin: a command that does land is not reported
/// as lost, and there is nothing to lose when there was no command.
#[test]
fn a_command_that_lands_is_not_reported_as_lost() {
    for launcher in APPLESCRIPT_LAUNCHERS {
        assert!(outcome_for(&launcher, Some(CLAUDE), Placement::Tab).ran_command, "{launcher:?}");
        assert!(outcome_for(&launcher, None, Placement::Tab).ran_command, "{launcher:?}");
    }
    let with_cmd = Launcher::Custom("kitty --directory {} -e {cmd}".to_string());
    assert!(outcome_for(&with_cmd, Some(CLAUDE), Placement::Tab).ran_command);

    let without_cmd = Launcher::Custom("kitty --directory {}".to_string());
    assert!(
        outcome_for(&without_cmd, None, Placement::Tab).ran_command,
        "no command, nothing to warn about"
    );
}

/// `open_here` is `run_here(dir, None)`, so what `t` sends is what this builds
/// with no command: the same tab it has always opened, with no trace of the
/// machinery that carries one.
#[test]
fn with_nothing_to_run_the_tab_is_the_one_t_has_always_opened() {
    let launchers = [
        Launcher::Ghostty,
        Launcher::ITerm2,
        Launcher::AppleTerminal,
        Launcher::Custom("wezterm start --cwd={} {cmd}".to_string()),
    ];
    for launcher in launchers {
        let (_, args) = command_for(&launcher, Path::new("/tmp/work"), None, Placement::Tab);

        assert!(
            args.last().is_some_and(|a| a.ends_with("/tmp/work")),
            "the folder is the last thing sent, with nothing behind it: {launcher:?} sends {args:?}"
        );
        assert!(
            args.iter().all(|a| !a.contains("item 2 of argv")
                && !a.contains("initial input")
                && !a.contains("{cmd}")),
            "nothing of the command machinery belongs here: {args:?}"
        );
    }
}

/// A template that says where the command goes still has to open a plain tab
/// when there is none: the word that carried it leaves with it, because an
/// empty argument is not the same as no argument —`-e ""` asks the emulator to
/// run a program whose name is the empty string—.
#[test]
fn with_nothing_to_run_the_word_that_carried_the_command_goes_with_it() {
    let launcher = Launcher::Custom("wezterm start --cwd={} {cmd}".to_string());
    let (program, args) = command_for(&launcher, Path::new("/tmp/work"), None, Placement::Tab);

    assert_eq!(program, "wezterm");
    assert_eq!(args, vec!["start", "--cwd=/tmp/work"]);
}

/// The folder is data, and it stays data: what it happens to be named is never
/// read again looking for placeholders, which is what two `replace` calls one
/// after the other would do.
#[test]
fn a_folder_named_like_the_placeholders_is_still_just_a_folder() {
    let launcher = Launcher::Custom("wezterm start --cwd={} {cmd}".to_string());
    let (_, args) = command_for(&launcher, Path::new("/tmp/{cmd}"), Some(CLAUDE), Placement::Tab);

    assert_eq!(args, vec!["start".to_string(), "--cwd=/tmp/{cmd}".to_string(), CLAUDE.to_string()]);
}
