//! Operaciones sobre archivos: renombrar, mover, papelera y borrado.
//!
//! TAREA 4: aquí solo están los tipos y las firmas.
#![allow(dead_code, unused_variables)]

use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum OpError {
    #[error("«{0}» ya existe")]
    AlreadyExists(PathBuf),
    #[error("no se puede mover una carpeta dentro de sí misma")]
    IntoOwnDescendant,
    #[error("no existe: {0}")]
    NotFound(PathBuf),
    #[error("nombre inválido: «{0}»")]
    InvalidName(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct OpOutcome {
    pub path: PathBuf,
    pub error: Option<String>,
}

/// Acumulador de progreso. Existe para que copiar un árbol pueda reportar
/// bytes sin que cada nivel de recursión tenga que capturar closures anidadas.
pub struct Progress<'a> {
    pub done: u64,
    pub total: u64,
    pub sink: &'a mut dyn FnMut(u64, u64),
}

impl Progress<'_> {
    pub fn add(&mut self, bytes: u64) {
        todo!("TAREA 4")
    }

    pub fn set(&mut self, done: u64) {
        todo!("TAREA 4")
    }
}

pub fn validate_name(name: &str) -> Result<(), OpError> {
    todo!("TAREA 4")
}

pub fn rename(from: &Path, new_name: &str) -> Result<PathBuf, OpError> {
    todo!("TAREA 4")
}

pub fn move_items(
    items: &[PathBuf],
    dest_dir: &Path,
    sink: &mut dyn FnMut(u64, u64),
) -> Vec<OpOutcome> {
    todo!("TAREA 4")
}

pub fn trash(items: &[PathBuf]) -> Vec<OpOutcome> {
    todo!("TAREA 4")
}

pub fn delete_permanent(items: &[PathBuf]) -> Vec<OpOutcome> {
    todo!("TAREA 4")
}

pub fn copy_tree(src: &Path, dst: &Path, p: &mut Progress) -> Result<(), OpError> {
    todo!("TAREA 4")
}

pub fn is_descendant(child: &Path, ancestor: &Path) -> bool {
    todo!("TAREA 4")
}
