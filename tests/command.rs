//! Running a command inside a folder and reading back what it wrote.
//!
//! Every test here runs a real command through a real shell, which is the only
//! way any of this can be checked: what is being tested is precisely the part
//! that talks to the operating system —the pipes, the exit status, the signal,
//! the cancellation— and a fake shell would only prove that the fake behaves
//! like itself. Nothing they run touches anything outside its own temporary
//! folder, and none of them opens a window on the desktop of whoever runs the
//! suite, which is what keeps this file honest and cheap at the same time.
//!
//! The commands are written in POSIX on purpose: `shell()` runs whatever
//! `SHELL` says, so a suite written in `zsh` would start failing the day
//! somebody runs it with `SHELL=/bin/sh`, and the failure would look like a bug
//! in `fm`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use tempfile::TempDir;

use fm::command::{Finish, Output, collect, shell, shell_from, spawn};
use fm::config::{COMMAND_LINE_MAX_CHARS, COMMAND_OUTPUT_MAX_LINES};

/// A temporary folder with its symlinks already resolved. `TempDir` hands back
/// `/var/folders/…`, which on macOS is a symlink to `/private/var/…`, and the
/// second one is the spelling a `pwd` inside it gives: without resolving it
/// first, the test that checks where the command ran would be comparing two
/// names for the very same folder.
fn temp_dir() -> (TempDir, PathBuf) {
    let dir = TempDir::new().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    (dir, root)
}

/// Runs `command` in `dir` and waits for it: the whole of what the interface
/// does minus the thread it does it on and the box it draws while it runs.
fn run(dir: &Path, command: &str) -> Output {
    let child = Mutex::new(spawn(dir, command).expect("the shell has to start"));
    collect(&child, &AtomicBool::new(false))
}

/// A command that writes `count` lines, numbered from zero. It goes through
/// `awk` because the shell loops that do this are not the same in every shell,
/// and this file cannot pick which one runs it.
fn lines_of(count: usize) -> String {
    format!("awk 'BEGIN {{ for (i = 0; i < {count}; i++) print i }}'")
}

/// A command that writes one single line of `count` characters.
fn one_line_of(count: usize) -> String {
    format!("awk 'BEGIN {{ for (i = 0; i < {count}; i++) printf \"x\"; print \"\" }}'")
}

// --- Which shell ------------------------------------------------------------

/// The shell of whoever runs `fm`, and a login one: that is where the `PATH`
/// that finds the programs they have installed comes from.
#[test]
fn the_command_runs_in_the_users_own_shell_as_a_login_one() {
    assert_eq!(shell_from(Some("/bin/zsh")), ("/bin/zsh".to_string(), vec!["-lc"]));
    assert_eq!(shell_from(Some("/opt/homebrew/bin/fish")).1, vec!["-lc"]);
}

/// POSIX guarantees `/bin/sh` is there, and a command written in the dialog
/// needs some shell to read it.
#[test]
fn without_a_shell_of_their_own_it_falls_back_to_sh() {
    assert_eq!(shell_from(None), ("/bin/sh".to_string(), vec!["-lc"]));
}

/// `SHELL= fm` is not an override: it would leave the command with nothing to
/// run it and the fallback, which did know what to do, already discarded. It is
/// the same reading `terminal::detect` gives an empty `FM_TERMINAL`.
#[test]
fn an_empty_shell_is_not_an_override() {
    assert_eq!(shell_from(Some("")), ("/bin/sh".to_string(), vec!["-lc"]));
    assert_eq!(shell_from(Some("   ")), ("/bin/sh".to_string(), vec!["-lc"]));
}

/// What `shell()` adds to `shell_from` is one read of the environment, and the
/// one thing to check about it is that it does read it and hands back a shell
/// that can be run.
#[test]
fn the_shell_comes_from_the_environment() {
    let (program, args) = shell();
    assert_eq!(args, vec!["-lc"], "the arguments do not depend on the environment");
    assert!(Path::new(&program).is_absolute(), "a shell that can be run: {program}");
}

// --- What the command wrote -------------------------------------------------

#[test]
fn what_the_command_wrote_comes_back() {
    let (_dir, root) = temp_dir();

    let output = run(&root, "echo one; echo two");

    assert_eq!(output.lines, vec!["one", "two"]);
    assert_eq!(output.status, Finish::Code(0));
    assert!(!output.truncated, "nothing was left out of two lines");
}

/// The half of the output that a command in trouble writes: without this the
/// report of a failure would be an empty box.
#[test]
fn what_the_command_wrote_to_stderr_comes_back_too() {
    let (_dir, root) = temp_dir();

    let output = run(&root, "echo boom >&2");

    assert_eq!(output.lines, vec!["boom"]);
}

/// stdout first and stderr behind it, whatever order they were really written
/// in. Interleaving them for real takes a pty or an `unsafe`, and this is the
/// order the report is read in.
#[test]
fn stdout_comes_first_and_stderr_behind_it() {
    let (_dir, root) = temp_dir();

    let output = run(&root, "echo error >&2; echo output");

    assert_eq!(output.lines, vec!["output", "error"]);
}

/// A command that writes nothing is not a command that failed, and the only
/// thing that tells them apart is the status.
#[test]
fn a_failure_is_told_from_a_success_by_the_status_and_not_by_the_output() {
    let (_dir, root) = temp_dir();

    let good = run(&root, "echo same");
    let bad = run(&root, "echo same; exit 3");

    assert_eq!(good.lines, bad.lines, "the two wrote exactly the same thing");
    assert_eq!(good.status, Finish::Code(0));
    assert_eq!(bad.status, Finish::Code(3), "the status of the shell, not of the echo");
}

/// A process taken down by a signal has no status to show, and nobody had
/// cancelled this one: it is a crash and it has to read as one.
#[test]
fn a_command_taken_down_by_a_signal_is_not_a_status() {
    let (_dir, root) = temp_dir();

    let output = run(&root, "kill -9 $$");

    assert_eq!(output.status, Finish::Signal);
}

/// A command whose output is not text is a command like any other: what it
/// wrote gets shown with the bytes that are not text replaced, and never
/// reported as an empty output.
#[test]
fn output_that_is_not_text_does_not_lose_the_rest_of_the_line() {
    let (_dir, root) = temp_dir();

    let output = run(&root, r"printf 'a\377b\n'");

    assert_eq!(output.lines.len(), 1, "one line: {:?}", output.lines);
    assert!(
        output.lines[0].starts_with('a') && output.lines[0].ends_with('b'),
        "what was text is still there: {:?}",
        output.lines
    );
}

// --- The caps ---------------------------------------------------------------

#[test]
fn an_output_longer_than_the_cap_is_cut_and_says_so() {
    let (_dir, root) = temp_dir();

    let output = run(&root, &lines_of(COMMAND_OUTPUT_MAX_LINES * 4));

    assert_eq!(output.lines.len(), COMMAND_OUTPUT_MAX_LINES, "the report is capped");
    assert!(output.truncated, "an output cut in silence reads like a complete one");
    assert_eq!(output.lines.first().map(String::as_str), Some("0"), "the beginning is kept");
    assert_eq!(output.status, Finish::Code(0), "cutting the output does not touch the command");
}

/// The cap is on the report and not on each pipe: what the box promises holds
/// however the command split its output between the two. Each pipe here writes
/// exactly the cap, so a cap applied one pipe at a time would leave twice as
/// many lines in the report as it says it keeps.
#[test]
fn the_cap_counts_both_pipes_together() {
    let (_dir, root) = temp_dir();
    let each = COMMAND_OUTPUT_MAX_LINES;

    let output = run(&root, &format!("{}; {} >&2", lines_of(each), lines_of(each)));

    assert_eq!(output.lines.len(), COMMAND_OUTPUT_MAX_LINES);
    assert!(output.truncated);
}

#[test]
fn a_line_longer_than_the_cap_is_cut_and_says_so() {
    let (_dir, root) = temp_dir();

    let output = run(&root, &one_line_of(COMMAND_LINE_MAX_CHARS * 4));

    assert_eq!(output.lines.len(), 1);
    assert_eq!(
        output.lines[0].chars().count(),
        COMMAND_LINE_MAX_CHARS,
        "the line is cut at the cap, in characters"
    );
    assert!(output.truncated, "a line cut in silence reads like a complete one");
}

/// The other half of the two tests above, and the one that keeps them meaning
/// something: an output that fits must not be reported as cut, or `truncated`
/// would be a warning nobody can trust.
#[test]
fn an_output_that_fits_is_not_reported_as_cut() {
    let (_dir, root) = temp_dir();

    let lines = run(&root, &lines_of(COMMAND_OUTPUT_MAX_LINES));
    let line = run(&root, &one_line_of(COMMAND_LINE_MAX_CHARS));

    assert_eq!(lines.lines.len(), COMMAND_OUTPUT_MAX_LINES);
    assert!(!lines.truncated, "exactly the cap is not over it");
    assert_eq!(line.lines[0].chars().count(), COMMAND_LINE_MAX_CHARS);
    assert!(!line.truncated, "exactly the cap is not over it");
}

// --- Where it runs, and what it cannot do -----------------------------------

/// The whole point of `t`: the command runs in the folder of the middle column,
/// which is what makes a `git status` there mean what it looks like it means.
#[test]
fn the_command_runs_in_the_folder_it_was_given() {
    let (_dir, root) = temp_dir();
    let inside = root.join("sub");
    fs::create_dir(&inside).unwrap();

    let output = run(&inside, "pwd -P");

    assert_eq!(output.lines, vec![inside.to_string_lossy().to_string()]);
}

/// There is no interactive terminal behind an inline command, so a command that
/// reads has to get an end of file and never a wait: with the stream inherited,
/// a `cat` —or a `git` asking for a password— would sit there forever with the
/// box up and nothing to type into.
///
/// The thread that kills it is a safety net and not the point of the test: with
/// stdin on null the `cat` is over in milliseconds, and the only reason to be
/// able to end it is so that this test cannot hang the whole suite the day
/// somebody changes that line.
#[test]
fn a_command_that_reads_gets_an_end_of_file_and_not_a_wait() {
    let (_dir, root) = temp_dir();
    let child = Mutex::new(spawn(&root, "cat").expect("the shell has to start"));
    let finished = AtomicBool::new(false);

    let output = thread::scope(|scope| {
        scope.spawn(|| {
            for _ in 0..50 {
                thread::sleep(Duration::from_millis(100));
                if finished.load(Ordering::Relaxed) {
                    return;
                }
            }
            let _ = child.lock().unwrap().kill();
        });
        let output = collect(&child, &AtomicBool::new(false));
        finished.store(true, Ordering::Relaxed);
        output
    });

    assert_eq!(output.status, Finish::Code(0), "it read the end of the file and was done");
    assert!(output.lines.is_empty(), "there was nothing to read: {:?}", output.lines);
}

/// A folder that is no longer there is an inconvenience, and a file manager
/// that panics on one is not a file manager. The listing can always be older
/// than the disk.
#[test]
fn a_command_that_cannot_start_is_an_error_and_not_a_panic() {
    let (_dir, root) = temp_dir();
    let gone = root.join("not-here");

    let result = spawn(&gone, "echo never");

    let message = result.expect_err("a folder that does not exist has no command to run in it");
    assert!(
        message.contains("not-here"),
        "the message names the folder, which is what went wrong: {message}"
    );
}

// --- Cancelling -------------------------------------------------------------

/// `Esc` while the command runs. The child is behind a `Mutex` and never owned
/// by the wait precisely so this can happen: the kill has to reach the very
/// same child that `collect` is waiting on.
#[test]
fn killing_the_child_is_reported_as_cancelled() {
    let (_dir, root) = temp_dir();
    let child = Mutex::new(spawn(&root, "sleep 30").expect("the shell has to start"));
    let cancelled = AtomicBool::new(false);

    let output = thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(100));
            // The order the interface uses: the flag first, so that whoever is
            // waiting cannot see the process die before knowing why.
            cancelled.store(true, Ordering::Relaxed);
            let _ = child.lock().unwrap().kill();
        });
        collect(&child, &cancelled)
    });

    assert_eq!(
        output.status,
        Finish::Cancelled,
        "a killed process exits on a signal, and reading only that would report a crash"
    );
}

/// The command a cancellation really has to survive, and it is written the way
/// it is for a measured reason: with something still to do after the `sleep`
/// the shell cannot hand its process over to it —`zsh -c 'a; sleep 30'` execs
/// the `sleep` and *is* the `sleep`, and killing that kills everything—, so it
/// stays alive as its parent. Killing the shell then leaves the `sleep` running
/// and **holding both pipes**, and waiting for them to close would mean sitting
/// the thirty seconds out with the "Running…" box up and `Esc` already spent.
/// `Esc` means stop, and what got here by then is the report.
///
/// The bound is generous on purpose —what is being told apart is a quarter of a
/// second from thirty— so that a loaded machine cannot fail it for the wrong
/// reason.
#[test]
fn a_cancelled_command_does_not_wait_for_what_outlived_it() {
    let (_dir, root) = temp_dir();
    let command = "echo before; sleep 30; echo after";
    let child = Mutex::new(spawn(&root, command).expect("the shell has to start"));
    let cancelled = AtomicBool::new(false);
    let started = Instant::now();

    let output = thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(200));
            cancelled.store(true, Ordering::Relaxed);
            let _ = child.lock().unwrap().kill();
        });
        collect(&child, &cancelled)
    });

    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the report came back in {:?}, so it waited for the sleep that outlived the shell",
        started.elapsed()
    );
    assert_eq!(output.status, Finish::Cancelled);
    // Cancelling ends the wait, not the run: what the command had already
    // written is usually where the reason it was hanging is.
    assert_eq!(output.lines, vec!["before"]);
}
