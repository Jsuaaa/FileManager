//! Búsqueda difusa: filtro de la carpeta actual y recorrido recursivo.
//!
//! TAREA 7: aquí solo están los tipos y las firmas.
#![allow(dead_code, unused_variables)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crossbeam_channel::Sender;

use crate::event::AppEvent;
use crate::fs::entry::Entry;

pub const SEARCH_PATH_LIMIT: usize = 200_000;

#[derive(Debug, Clone, Default)]
pub struct Query {
    pub raw: String,
}

impl Query {
    pub fn new(raw: impl Into<String>) -> Query {
        todo!("TAREA 7")
    }

    /// Empieza por `'*'`.
    pub fn is_recursive(&self) -> bool {
        todo!("TAREA 7")
    }

    /// Sin el `'*'`.
    pub fn pattern(&self) -> &str {
        todo!("TAREA 7")
    }

    /// `pattern()` vacío.
    pub fn is_empty(&self) -> bool {
        todo!("TAREA 7")
    }
}

pub fn filter_local(entries: &[Entry], pattern: &str) -> Vec<usize> {
    todo!("TAREA 7")
}

pub fn rank_paths(paths: &[PathBuf], root: &Path, pattern: &str, limit: usize) -> Vec<PathBuf> {
    todo!("TAREA 7")
}

pub struct RecursiveSearch {
    // TAREA 7: la bandera que el recorrido paralelo consulta para abortar.
    cancelled: Arc<AtomicBool>,
}

impl RecursiveSearch {
    pub fn start(root: PathBuf, show_hidden: bool, tx: Sender<AppEvent>) -> RecursiveSearch {
        todo!("TAREA 7")
    }

    pub fn cancel(&self) {
        todo!("TAREA 7")
    }
}
