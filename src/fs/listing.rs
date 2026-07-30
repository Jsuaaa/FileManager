//! Lectura y ordenación del contenido de un directorio.
//!
//! TAREA 3: aquí solo están los tipos y las firmas.
#![allow(dead_code, unused_variables)]

use std::path::Path;

use crate::fs::entry::Entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Modified,
    Kind,
}

impl SortKey {
    /// Name → Size → Modified → Kind → Name.
    pub fn next(self) -> SortKey {
        todo!("TAREA 3")
    }

    /// "nombre" | "peso" | "fecha" | "tipo".
    pub fn label(self) -> &'static str {
        todo!("TAREA 3")
    }
}

#[derive(Debug, Clone, Default)]
pub struct ListOptions {
    pub show_hidden: bool,
    pub sort: SortKey,
    pub reverse: bool,
}

pub fn read_dir(path: &Path, opts: &ListOptions) -> std::io::Result<Vec<Entry>> {
    todo!("TAREA 3")
}

pub fn sort_entries(
    entries: &mut [Entry],
    opts: &ListOptions,
    size_of: impl Fn(&Path) -> Option<u64>,
) {
    todo!("TAREA 3")
}
