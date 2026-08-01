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

use std::path::Path;
use std::process::Child;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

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
    todo!("task 2")
}

/// Starts `command` inside `dir`. Returns the reason on failure so the caller
/// can put it in a toast: a command that will not start is an inconvenience,
/// never a reason to take down a file manager.
pub fn spawn(dir: &Path, command: &str) -> Result<Child, String> {
    let _ = (dir, command);
    todo!("task 2")
}

/// Waits for the child, gathering what it wrote to both pipes.
///
/// It takes the child behind a `Mutex` and never owns it, which is the whole
/// point: `Esc` needs to reach the very same child to kill it, and a `wait`
/// would have swallowed it until it exited on its own. `cancelled` is what
/// tells a kill of ours apart from a crash of its own.
pub fn collect(child: &Mutex<Child>, cancelled: &AtomicBool) -> Output {
    let _ = (child, cancelled);
    todo!("task 2")
}
