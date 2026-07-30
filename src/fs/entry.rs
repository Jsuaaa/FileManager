//! Una entrada de directorio ya leída: nombre, tipo y metadatos.
//!
//! TAREA 3: aquí solo están los tipos y las firmas; los cuerpos los rellena
//! la tarea «Entradas de directorio, listado y ordenación».
#![allow(dead_code, unused_variables)]

use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Dir,
    File,
    Symlink { to_dir: bool, broken: bool },
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub kind: EntryKind,
    /// Tamaño propio; en carpetas NO es el recursivo.
    pub len: u64,
    pub modified: Option<SystemTime>,
    pub mode: u32,
    pub hidden: bool,
    pub executable: bool,
}

impl Entry {
    pub fn from_dir_entry(d: &std::fs::DirEntry) -> std::io::Result<Entry> {
        todo!("TAREA 3")
    }

    pub fn from_path(path: &Path) -> std::io::Result<Entry> {
        todo!("TAREA 3")
    }

    /// `Dir`, o `Symlink { to_dir: true, .. }`.
    pub fn is_dir(&self) -> bool {
        todo!("TAREA 3")
    }

    /// En minúsculas, `""` si no tiene.
    pub fn extension(&self) -> String {
        todo!("TAREA 3")
    }
}
