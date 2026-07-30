//! Las tres columnas: padre, carpeta actual y vista previa.
//!
//! TAREA 9: aquí solo está la firma.
#![allow(dead_code, unused_variables)]

use ratatui::Frame;
use ratatui::layout::Rect;

use crate::app::App;

pub fn render_panes(frame: &mut Frame, area: Rect, app: &mut App) {
    // TAREA 9: cuerpo vacío a propósito, no `todo!()`: `ui::render` lo llama en
    // cada fotograma y el esqueleto tiene que poder dibujar un marco vacío.
}
