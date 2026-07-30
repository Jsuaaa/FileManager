//! Vista previa de la entrada seleccionada.
//!
//! TAREA 10: aquí solo están el tipo y las firmas.
#![allow(dead_code, unused_variables)]

use ratatui::Frame;
use ratatui::layout::Rect;

use crate::app::App;
use crate::fs::entry::Entry;
use crate::fs::listing::ListOptions;

#[derive(Debug, Clone, Default)]
pub enum Preview {
    #[default]
    None,
    Dir(Vec<Entry>),
    Text(Vec<String>),
    Binary { kind: String },
    Empty,
    Denied,
}

pub fn compute(entry: &Entry, opts: &ListOptions, max_lines: usize) -> Preview {
    todo!("TAREA 10")
}

pub fn render_preview(frame: &mut Frame, area: Rect, app: &App) {
    // TAREA 10: cuerpo vacío a propósito, no `todo!()`: lo llama `render_panes`
    // en cada fotograma.
}
