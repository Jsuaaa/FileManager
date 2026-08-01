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
    Progress {
        label: String,
        done: u64,
        total: u64,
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
