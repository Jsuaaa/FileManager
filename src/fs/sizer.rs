//! Cálculo del peso recursivo de las carpetas en segundo plano.
//!
//! TAREA 6: aquí solo están los tipos y las firmas. La única excepción es
//! `SizeService::new`, que construye un servicio vacío para que `App::new`
//! pueda arrancar antes de que exista la implementación de verdad.
#![allow(dead_code, unused_variables)]

use std::path::{Path, PathBuf};

use crossbeam_channel::Sender;

use crate::event::AppEvent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeState {
    Pending,
    Computing(u64),
    Done { bytes: u64, approx: bool },
    Partial(u64),
    Failed,
}

impl SizeState {
    /// Solo `Done`.
    pub fn bytes(self) -> Option<u64> {
        todo!("TAREA 6")
    }
}

pub struct SizeService {
    // TAREA 6: aquí van la cola de trabajos, la caché con su mtime, el contador
    // de generación y el de trabajos activos. De momento solo se guarda el
    // canal, que es lo mínimo para poder construir el servicio.
    tx: Sender<AppEvent>,
}

impl SizeService {
    pub fn new(threads: usize, tx: Sender<AppEvent>) -> SizeService {
        // TAREA 6: arrancar `threads` hilos de cálculo sobre la cola de trabajos.
        SizeService { tx }
    }

    pub fn request(&self, paths: &[PathBuf]) {
        todo!("TAREA 6")
    }

    pub fn bump_generation(&self) {
        todo!("TAREA 6")
    }

    pub fn get(&self, path: &Path) -> SizeState {
        todo!("TAREA 6")
    }

    pub fn set(&self, path: &Path, state: SizeState) {
        todo!("TAREA 6")
    }

    pub fn invalidate(&self, path: &Path) {
        todo!("TAREA 6")
    }

    pub fn active_jobs(&self) -> usize {
        todo!("TAREA 6")
    }
}

/// Recorre `root` sumando el tamaño lógico de los archivos.
/// Devuelve `(bytes, approx)`; `approx` es true si hubo algo ilegible.
/// Consulta `cancel()` periódicamente y aborta devolviendo lo acumulado.
pub fn dir_size(
    root: &Path,
    cancel: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(u64),
) -> (u64, bool) {
    todo!("TAREA 6")
}
