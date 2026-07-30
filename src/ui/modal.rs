//! Modales: confirmación, entrada de texto, progreso, informe y ayuda.
//!
//! TAREA 12: aquí solo están las firmas.
#![allow(dead_code, unused_variables)]

use ratatui::Frame;
use ratatui::layout::Rect;

use crate::app::Modal;

pub fn centered(area: Rect, w: u16, h: u16) -> Rect {
    todo!("TAREA 12")
}

pub fn render_modal(frame: &mut Frame, area: Rect, modal: &Modal) {
    // TAREA 12: cuerpo vacío a propósito, no `todo!()`: lo llama `ui::render`
    // en cuanto el modo es `Mode::Modal`.
}
