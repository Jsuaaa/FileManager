//! Una entrada de directorio ya leída: nombre, tipo y metadatos.
//!
//! TAREA 3: aquí solo están los tipos y las firmas; los cuerpos los rellena
//! la tarea «Entradas de directorio, listado y ordenación».
#![allow(dead_code, unused_variables)]

use std::os::unix::fs::PermissionsExt;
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
        // DirEntry::metadata usa semántica lstat: no sigue el enlace.
        let md = d.metadata()?;
        Entry::build(d.path(), md)
    }

    pub fn from_path(path: &Path) -> std::io::Result<Entry> {
        let md = std::fs::symlink_metadata(path)?;
        Entry::build(path.to_path_buf(), md)
    }

    fn build(path: PathBuf, md: std::fs::Metadata) -> std::io::Result<Entry> {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string());

        let ft = md.file_type();
        let kind = if ft.is_symlink() {
            // Resolver a dónde apunta requiere seguirlo explícitamente.
            match std::fs::metadata(&path) {
                Ok(target) => EntryKind::Symlink { to_dir: target.is_dir(), broken: false },
                Err(_) => EntryKind::Symlink { to_dir: false, broken: true },
            }
        } else if ft.is_dir() {
            EntryKind::Dir
        } else {
            EntryKind::File
        };

        let mode = md.permissions().mode();
        Ok(Entry {
            hidden: name.starts_with('.'),
            executable: matches!(kind, EntryKind::File) && mode & 0o111 != 0,
            name,
            path,
            kind,
            len: md.len(),
            modified: md.modified().ok(),
            mode,
        })
    }

    /// `Dir`, o `Symlink { to_dir: true, .. }`.
    pub fn is_dir(&self) -> bool {
        matches!(self.kind, EntryKind::Dir | EntryKind::Symlink { to_dir: true, .. })
    }

    /// En minúsculas, `""` si no tiene.
    pub fn extension(&self) -> String {
        Path::new(&self.name)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    }
}
