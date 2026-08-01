//! Running one command in a folder and bringing back what it wrote.
//!
//! This is what `t` does now, and it is the counterpart of [`crate::terminal`]:
//! that one asks another application for a terminal, this one runs the command
//! here and gives the output back to the interface. Nothing in this file
//! touches the file system on its own — what the command does to it is the
//! command's business, and it only gets to run after a dialog was accepted.
//!
//! The split is the same one that governs the rest of the crate: [`shell`] is
//! pure and gets tested to the letter, [`spawn`] is the only thing that starts
//! a process, and [`collect`] waits for it without ever owning it, so that the
//! interface can still kill it while it runs.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use crate::config::{COMMAND_LINE_MAX_CHARS, COMMAND_OUTPUT_MAX_LINES, COMMAND_POLL};

/// The shell used when `SHELL` says nothing. POSIX guarantees it is there,
/// which is what makes it the right answer to "no shell of your own": every
/// command written in the dialog is a shell line, and there has to be a shell
/// left to read it.
const FALLBACK_SHELL: &str = "/bin/sh";

/// How many bytes of one line are read before the rest of it is thrown away.
/// It is [`COMMAND_LINE_MAX_CHARS`] characters at the four bytes a character
/// can measure at most, plus the line break: everything that fits inside the
/// cap arrives whole, and nothing longer is ever held in memory.
///
/// It is derived from the cap rather than being one of its own, which is why it
/// lives here and not in `config`: there is nothing to tune in it. Without it
/// the cap would be a cosmetic cut — `read_until` grows the buffer to whatever
/// the line measures, and a `cat /dev/zero`, bytes and never a line break,
/// would eat the machine's memory long before anyone could press `Esc`.
const LINE_BYTE_BUDGET: u64 = COMMAND_LINE_MAX_CHARS as u64 * 4 + 1;

/// The scratch buffer that swallows the rest of an over-long line. Its size
/// does not matter beyond it being fixed: the point is that it does not grow.
const DRAIN_CHUNK: u64 = 8 * 1024;

/// How a command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finish {
    /// It exited on its own with this status. Zero is the successful one.
    Code(i32),
    /// A signal took it down, which on a command nobody cancelled means it
    /// crashed. There is no status to show, so it is a case of its own.
    Signal,
    /// `Esc`: it was killed from the interface while it was running.
    Cancelled,
}

/// What a command left behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// What it wrote, already capped by the two limits in `config`.
    pub lines: Vec<String>,
    pub status: Finish,
    /// Whether anything had to be left out. It travels with the output because
    /// a listing cut in silence reads exactly like a complete one.
    pub truncated: bool,
}

/// The shell that runs the command, as program and arguments.
pub fn shell() -> (String, Vec<&'static str>) {
    let shell = std::env::var("SHELL").ok();
    shell_from(shell.as_deref())
}

/// The same decision with the environment handed over, which is the only way it
/// can be checked: `std::env::set_var` is unsafe in this edition and this
/// repository has no `unsafe` in it, so a test cannot arrange for a missing
/// `SHELL` from the inside. It is the split `terminal::detect` already has, and
/// for the same reason — what depends on the environment gets read once, at the
/// edge, and the decision itself stays pure.
///
/// `-l` and not `-i`: a login shell reads the files where the `PATH` is built
/// —`/etc/zprofile`, `~/.zprofile`— and not `~/.zshrc`, which is the
/// interactive one and the one that tends to print banners that would land in
/// the report as if the command had written them. That is what lets an `fm`
/// started from the desktop, with the bare `PATH` of a windowed application,
/// find the same programs a terminal finds.
///
/// Measured here, and worth knowing before trusting it further than it goes:
/// what `-l` brings is the `PATH` of `/etc/paths` and `~/.zprofile` —Homebrew,
/// cargo, the system— and not everything an interactive session has. A tool put
/// on the `PATH` by a line of `~/.zshrc` (a `mise activate`, an `nvm`) is not
/// on it, and a command that needs one of those is what `T` and `C` are for:
/// those open a real interactive shell.
pub fn shell_from(shell: Option<&str>) -> (String, Vec<&'static str>) {
    // A `SHELL` that is there but empty is not an override, the same way
    // `terminal::detect` reads an empty `FM_TERMINAL`: it would leave the
    // command with no shell to run it, and the fallback, which did know what to
    // do, already discarded.
    let program = shell.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(FALLBACK_SHELL);
    (program.to_string(), vec!["-lc"])
}

/// Starts `command` inside `dir`. Returns the reason on failure so the caller
/// can put it in a toast: a command that will not start is an inconvenience,
/// never a reason to take down a file manager.
pub fn spawn(dir: &Path, command: &str) -> Result<Child, String> {
    let (program, args) = shell();
    Command::new(&program)
        .args(&args)
        // The whole command is one single argument and never words split into
        // several: `-c` takes one line and the shell is the one that parses it,
        // which is what makes a pipeline, a `&&` or a quoted path written in
        // the dialog mean what whoever wrote it meant.
        .arg(command)
        .current_dir(dir)
        // There is no interactive terminal behind this, so there is nothing to
        // type into it. A command that asks something —`rm -i`, a `git` asking
        // for a password— would wait forever for an answer that can never
        // arrive; with stdin on null the read answers end of file and the
        // command gets to decide what to do about it.
        .stdin(Stdio::null())
        // Both pipes, and never inherited: what the child wrote to a stream of
        // ours would be painted straight onto the alternate screen, on top of
        // the listing and with no one able to say where it came from.
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        // Both names go in the message because the error cannot tell them
        // apart: a missing shell and a folder that is no longer there both
        // arrive here as the same "no such file or directory", and naming only
        // one of the two would send whoever reads the toast after the wrong
        // one.
        .map_err(|e| format!("{program} in {}: {e}", dir.display()))
}

/// Waits for the child, gathering what it wrote to both pipes.
///
/// It takes the child behind a `Mutex` and never owns it, which is the whole
/// point: `Esc` needs to reach the very same child to kill it, and a `wait`
/// would have swallowed it until it exited on its own. `cancelled` is what
/// tells a kill of ours apart from a crash of its own.
pub fn collect(child: &Mutex<Child>, cancelled: &AtomicBool) -> Output {
    let (stdout, stderr) = {
        let mut child = locked(child);
        (child.stdout.take(), child.stderr.take())
    };
    // Each pipe is read by a thread of its own and into a box of its own, which
    // it fills line by line instead of handing everything over at the end. What
    // a cancelled command had already written is worth showing —that is where
    // the reason it was hanging usually is— and the thread that read it may
    // well not be coming back, as the wait below explains.
    let out = Arc::new(Mutex::new(Reading::default()));
    let err = Arc::new(Mutex::new(Reading::default()));
    let reading_out = read_in_thread(stdout, Arc::clone(&out));
    let reading_err = read_in_thread(stderr, Arc::clone(&err));

    // `try_wait` in a loop and never `wait`: `wait` keeps the child to itself
    // until it exits on its own, and `Esc` has to be able to reach it while it
    // runs. The lock is taken for the length of one syscall and given back
    // before the sleep, for that very same reason: a lock held while we wait
    // would turn cancelling into queueing behind the command being cancelled.
    let status = loop {
        let exited = match locked(child).try_wait() {
            Ok(exited) => exited,
            // There is nothing left that could ever answer —the child is not
            // ours to wait for any more— and asking again would only repeat the
            // same error forever.
            Err(_) => break None,
        };
        // The pipes outlive the child that opened them. A grandchild that
        // survived it keeps its end open and the readers sitting on it, exactly
        // the way `ssh host 'daemon &'` hangs: the output *is* the pipe, and it
        // is not over while somebody can still write into it. That is the other
        // side of the limit already written down —`Esc` kills the shell, not
        // the tree underneath— and it is not rare at all: `sh -c 'a; b'` leaves
        // `b` running when the shell is killed, and `b` inherited both pipes.
        //
        // So the reading is waited for, but never past the cancellation: `Esc`
        // means stop, and whatever arrived by then is what gets reported. The
        // reader left behind dies on its own when the pipe finally closes, and
        // until then it costs one thread and the lines it had already capped.
        // Waiting for it instead would leave the "Running…" box up with nothing
        // able to take it down, which is the one thing `Esc` exists to prevent.
        if let Some(status) = exited
            && (cancelled.load(Ordering::Relaxed)
                || (reading_out.is_finished() && reading_err.is_finished()))
        {
            break Some(status);
        }
        thread::sleep(COMMAND_POLL);
    };

    let out = std::mem::take(&mut *locked(&out));
    let err = std::mem::take(&mut *locked(&err));

    // stdout first and stderr behind it, not interleaved in the order they were
    // really written. Interleaving them for real takes a pty or duplicating a
    // descriptor —`unsafe` or a new dependency— and appending a ` 2>&1` to what
    // was typed changes what was typed: in `a && b 2>&1` it only redirects `b`.
    // With only one of the two, which is the ordinary case, there is nothing to
    // notice.
    let mut lines = out.lines;
    let mut truncated = out.truncated || err.truncated;
    lines.extend(err.lines);
    // The cap is on the report and not on each pipe, so that what the box
    // promises —no more than this many lines— holds however the command split
    // its output between the two.
    if lines.len() > COMMAND_OUTPUT_MAX_LINES {
        lines.truncate(COMMAND_OUTPUT_MAX_LINES);
        truncated = true;
    }
    Output { lines, status: finish(status, cancelled), truncated }
}

/// Any of the two things this file shares between threads, locked. Poisoning is
/// ignored on purpose: what these mutexes guard is a handle to a process and a
/// pile of lines already read, and a panic somewhere else leaves both exactly
/// as valid as they were. Refusing to lock would strand the thread that reports
/// the command finished, and with it the "Running…" box that only that report
/// takes down.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How the run gets reported, from the status the child left and whether the
/// interface is the one that ended it.
fn finish(status: Option<ExitStatus>, cancelled: &AtomicBool) -> Finish {
    // Asked before the status and not after: a process that was killed exits on
    // a signal and is indistinguishable from one that crashed on its own, so
    // reading the status first would tell whoever pressed `Esc` that their
    // command had crashed.
    if cancelled.load(Ordering::Relaxed) {
        return Finish::Cancelled;
    }
    match status.and_then(|status| status.code()) {
        Some(code) => Finish::Code(code),
        // No code means a signal took it down, which is what `code()` answers
        // on Unix for a process that did not return on its own. It also covers
        // the `try_wait` that failed: there is no status to report, and making
        // one up would be worse than saying it ended badly.
        None => Finish::Signal,
    }
}

/// What one pipe left behind: its lines, and whether anything of it had to be
/// dropped on the way.
#[derive(Debug, Default)]
struct Reading {
    lines: Vec<String>,
    truncated: bool,
}

/// Reads one pipe on a thread of its own. One thread each and not a single loop
/// over both: reading one and then the other deadlocks as soon as the one
/// nobody is reading fills up —a pipe holds a handful of kilobytes— and a
/// command writing more than that to stderr would block writing it while we sat
/// waiting on stdout. Neither of the two would ever move again, and the box
/// would say "Running…" for a command that had already said everything it had
/// to say.
///
/// A pipe that is not there reads as one that said nothing, which is what a
/// child whose pipes someone already took is. Better than a panic on a thread
/// nobody is waiting on.
fn read_in_thread(
    pipe: Option<impl Read + Send + 'static>,
    into: Arc<Mutex<Reading>>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        if let Some(pipe) = pipe {
            read_stream(pipe, &into);
        }
    })
}

/// Reads one pipe to the end, publishing into `into` as it goes and keeping at
/// most [`COMMAND_OUTPUT_MAX_LINES`] lines of it.
fn read_stream(pipe: impl Read, into: &Mutex<Reading>) {
    let mut reader = BufReader::new(pipe);
    let mut raw = Vec::new();
    while read_line(&mut reader, &mut raw) {
        let mut reading = locked(into);
        if reading.lines.len() >= COMMAND_OUTPUT_MAX_LINES {
            // The line is dropped and the pipe keeps being read to the end.
            // Stopping here would leave the child blocked writing into a pipe
            // nobody empties: a `find /` would never finish, and the box would
            // say "Running…" for a command that only wanted to be read. What is
            // not kept still has to be taken.
            reading.truncated = true;
            continue;
        }
        let (line, cut) = capped_line(&raw);
        reading.truncated |= cut;
        reading.lines.push(line);
    }
}

/// Reads the next line into `raw`, without its line break, keeping at most
/// [`LINE_BYTE_BUDGET`] bytes of it and throwing away the rest as it goes.
/// Answers whether there was a line at all.
fn read_line(reader: &mut impl BufRead, raw: &mut Vec<u8>) -> bool {
    raw.clear();
    match reader.by_ref().take(LINE_BYTE_BUDGET).read_until(b'\n', raw) {
        // Nothing left to read, or an error on the pipe —the child taken down
        // in the middle of a write—. Both are the end of the reading and
        // neither is worth reporting: what did arrive is still worth showing,
        // and there is nobody left to write the rest.
        Ok(0) | Err(_) => return false,
        Ok(_) => {}
    }
    if raw.last() != Some(&b'\n') {
        // Either the line is longer than the budget or the output ended without
        // a break. The first case still has a line to get out of the way, and
        // it goes through a buffer that gets reused instead of one that grows.
        let mut scratch = Vec::new();
        loop {
            scratch.clear();
            match reader.by_ref().take(DRAIN_CHUNK).read_until(b'\n', &mut scratch) {
                Ok(0) | Err(_) => break,
                Ok(_) if scratch.last() == Some(&b'\n') => break,
                Ok(_) => {}
            }
        }
    }
    if raw.last() == Some(&b'\n') {
        raw.pop();
    }
    // And the carriage return in front of it, if it was a CRLF: a command whose
    // output comes from a file written on Windows would otherwise leave one at
    // the end of every line, and the box would paint it.
    if raw.last() == Some(&b'\r') {
        raw.pop();
    }
    true
}

/// The line as it will be shown: at most [`COMMAND_LINE_MAX_CHARS`] characters,
/// and whether it had to be cut.
fn capped_line(raw: &[u8]) -> (String, bool) {
    // Lossy and not a strict decode: `cat` on a binary file is a command like
    // any other, and giving up at the first byte that is not UTF-8 would report
    // an empty output for a command that did write one.
    let line = String::from_utf8_lossy(raw);
    // Counted in characters and not in bytes, because the cap is there for how
    // wide the box is; and because a cut by bytes would land in the middle of a
    // character, which is not something a `String` will even hold.
    match line.char_indices().nth(COMMAND_LINE_MAX_CHARS) {
        Some((end, _)) => (line[..end].to_string(), true),
        None => (line.into_owned(), false),
    }
}
