//! Los tipos que describen en qué está la aplicación: el modo, el diálogo
//! abierto, lo cortado y lo que se está diciendo por pantalla.
//!
//! Están separados de `App` porque son el vocabulario compartido del módulo:
//! `ui` los lee para dibujar y los tests los construyen a mano. `app` los
//! reexporta, así que fuera se siguen viendo como `crate::app::Modal` y
//! compañía.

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
        /// Igual que en `Confirm`: una línea por elemento con su nombre y su
        /// peso. Sin esto el diálogo más destructivo de la aplicación pedía
        /// consentimiento a ciegas cuando eran varios: el título solo decía
        /// cuántos, nunca cuáles.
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
