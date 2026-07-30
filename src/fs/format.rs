//! Formateo de tamaños, fechas, permisos y rutas para la interfaz.
//!
//! TAREA 2: aquí solo están las firmas.
#![allow(dead_code, unused_variables)]

use std::path::Path;
use std::time::SystemTime;

use crate::fs::sizer::SizeState;

/// "82 B" · "1.0 KB" · "4.2 MB" · "1.1 GB".
pub fn size(bytes: u64) -> String {
    todo!("TAREA 2")
}

pub fn size_state(state: SizeState, frame: usize) -> String {
    todo!("TAREA 2")
}

/// "hoy 20:12" · "ayer 09:03" · "12 mar 2025".
pub fn modified(t: Option<SystemTime>) -> String {
    todo!("TAREA 2")
}

/// "rw-r--r--".
pub fn mode(mode: u32) -> String {
    todo!("TAREA 2")
}

pub fn truncate_left(s: &str, max: usize) -> String {
    todo!("TAREA 2")
}

pub fn truncate_right(s: &str, max: usize) -> String {
    todo!("TAREA 2")
}

/// `/Users/x/p` → `~/p`.
pub fn tilde(path: &Path) -> String {
    todo!("TAREA 2")
}
