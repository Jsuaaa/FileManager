//! Colores, estilos e iconos.
//!
//! TAREA 5: aquí solo están las constantes y las firmas.
#![allow(dead_code, unused_variables)]

use ratatui::style::{Color, Style};

use crate::app::Severity;
use crate::fs::entry::Entry;

pub const ACCENT: Color = Color::Cyan;
pub const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub fn entry_style(e: &Entry, marked: bool) -> Style {
    todo!("TAREA 5")
}

pub fn size_style(bytes: Option<u64>) -> Style {
    todo!("TAREA 5")
}

pub fn border_style(focused: bool) -> Style {
    todo!("TAREA 5")
}

pub fn title_style(focused: bool) -> Style {
    todo!("TAREA 5")
}

pub fn severity_style(s: Severity) -> Style {
    todo!("TAREA 5")
}

pub fn icon(e: &Entry, nerd: bool) -> &'static str {
    todo!("TAREA 5")
}
