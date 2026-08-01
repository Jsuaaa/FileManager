//! The types that describe what the application is up to: the mode, the open
//! dialog, what has been cut and what is being said on screen.
//!
//! They are kept apart from `App` because they are the module's shared
//! vocabulary: `ui` reads them in order to draw and the tests build them by
//! hand. `app` re-exports them, so from the outside they are still seen as
//! `crate::app::Modal` and company.

use std::path::PathBuf;

use crate::fs::search::Query;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warn,
    Danger,
}

#[derive(Debug, Clone)]
pub enum PendingAction {
    Rename(PathBuf),
    /// Create an entry inside this folder; the name is what the dialog's
    /// buffer holds. A trailing `/` is what asks for a folder instead of a
    /// file, and any separators in between are folders to create on the way.
    Create(PathBuf),
    /// Create a folder inside this one; the name is what the dialog's buffer
    /// holds, and any separators in it are folders to create on the way. It is
    /// a variant of its own and not a flag inside `Create` so that the `Tab`
    /// that cycles extensions stays tied to `Create`: offering ".md" in a
    /// dialog that only makes folders is not what anybody was asking for.
    CreateDir(PathBuf),
    Paste { items: Vec<PathBuf>, dest: PathBuf },
    Trash(Vec<PathBuf>),
    DeletePermanent(Vec<PathBuf>),
    /// Run a shell command in this folder; the command is what the dialog's
    /// buffer holds. It goes through the same gate as the five that change the
    /// disk, and for the same reason: a command can do anything any of them
    /// does. What is different is that the text of the dialog **is** the
    /// action — there is no summary to read, because what gets read is the
    /// command exactly as it is going to run.
    RunCommand(PathBuf),
    /// Open a terminal on this folder, with `command` running in it when there
    /// is one. Where it opens is the choice dialog's answer, and it arrives as
    /// the key that was pressed.
    OpenTerminal { dir: PathBuf, command: Option<String> },
}

#[derive(Debug, Clone)]
pub enum Modal {
    Confirm {
        title: String,
        body: Vec<String>,
        action: PendingAction,
        severity: Severity,
    },
    Input {
        title: String,
        buffer: String,
        cursor: usize,
        action: PendingAction,
    },
    TypeToConfirm {
        title: String,
        /// Same as in `Confirm`: one line per item with its name and its
        /// size. Without this, the most destructive dialog in the application
        /// asked for consent blindly whenever there were several of them: the
        /// title only said how many, never which ones.
        body: Vec<String>,
        expected: String,
        buffer: String,
        action: PendingAction,
    },
    /// One question, one key, one answer: the dialog `T` and `C` open to ask
    /// whether the terminal goes in a tab or in a split.
    Choice {
        title: String,
        /// One row per option: the key that picks it and what it does.
        options: Vec<(char, String)>,
        /// The key that was pressed, written by `on_key_modal` just before
        /// confirming. It is what lets the answer reach `App::confirm` through
        /// the very channel an `Input` uses for its text, instead of widening
        /// the signature of the only door that reaches the disk.
        picked: Option<char>,
        action: PendingAction,
    },
    Progress {
        label: String,
        done: u64,
        total: u64,
    },
    /// A command is running and there is nothing to measure: a shell says
    /// nothing about how far along it is, so this is a spinner and not the
    /// percentage `Progress` draws.
    Running {
        command: String,
        /// Ticks since it started, which is what animates the spinner. It is
        /// counted inside the modal —and by `on_event(Tick)`, exactly as the
        /// toast counts its own— so that drawing one needs nothing but the
        /// modal itself.
        frames: usize,
    },
    Report {
        title: String,
        lines: Vec<String>,
        scroll: u16,
    },
    Help,
}

#[derive(Debug, Clone, Default)]
pub struct SearchResults {
    pub paths: Vec<PathBuf>,
    pub ranked: Vec<PathBuf>,
    pub done: bool,
    pub truncated: bool,
}

#[derive(Debug, Clone)]
pub enum Mode {
    Normal,
    Search {
        query: Query,
        results: SearchResults,
        cursor: usize,
    },
    Modal(Modal),
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub severity: Severity,
    pub frames: u16,
}

#[derive(Debug, Clone)]
pub struct Cut {
    pub items: Vec<PathBuf>,
    pub origin: PathBuf,
}
