//! Colores, estilos e iconos.
//!
//! TAREA 5: aquí solo están las constantes y las firmas.
#![allow(dead_code, unused_variables)]

use ratatui::style::{Color, Modifier, Style};

use crate::app::Severity;
use crate::fs::entry::{Entry, EntryKind};

pub const ACCENT: Color = Color::Cyan;
pub const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

const MB: u64 = 1024 * 1024;
const GB: u64 = 1024 * MB;

pub fn entry_style(e: &Entry, marked: bool) -> Style {
    let base = match e.kind {
        EntryKind::Dir => Style::new().fg(Color::Blue).add_modifier(Modifier::BOLD),
        EntryKind::Symlink { broken: true, .. } => Style::new().fg(Color::Red).add_modifier(Modifier::ITALIC),
        EntryKind::Symlink { .. } => Style::new().fg(Color::Cyan).add_modifier(Modifier::ITALIC),
        EntryKind::File if e.executable => Style::new().fg(Color::Green),
        EntryKind::File => Style::new().fg(Color::Reset),
    };
    let base = if e.hidden { base.add_modifier(Modifier::DIM) } else { base };
    if marked { base.bg(Color::Rgb(60, 55, 20)) } else { base }
}

/// Gris por debajo de 100 MB (lo normal, no merece atención), color por
/// defecto de 100 MB a 1 GB (ya pesa, pero no es motivo de alarma), amarillo
/// de 1 GB a 10 GB y rojo de ahí en adelante: así las carpetas pesadas saltan
/// a la vista sin necesidad de ordenar.
pub fn size_style(bytes: Option<u64>) -> Style {
    match bytes {
        Some(b) if b >= 10 * GB => Style::new().fg(Color::Red),
        Some(b) if b >= GB => Style::new().fg(Color::Yellow),
        Some(b) if b >= 100 * MB => Style::new().fg(Color::Reset),
        _ => Style::new().fg(Color::DarkGray),
    }
}

pub fn border_style(focused: bool) -> Style {
    if focused { Style::new().fg(ACCENT) } else { Style::new().fg(Color::DarkGray) }
}

pub fn title_style(focused: bool) -> Style {
    if focused {
        Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(Color::DarkGray)
    }
}

pub fn severity_style(s: Severity) -> Style {
    match s {
        Severity::Info => Style::new().fg(ACCENT),
        Severity::Warn => Style::new().fg(Color::Yellow),
        Severity::Danger => Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
    }
}

pub fn icon(e: &Entry, nerd: bool) -> &'static str {
    if !nerd {
        return if e.is_dir() { "▸" } else { " " };
    }
    if e.is_dir() {
        return "\u{f07b}";
    }
    match e.extension().as_str() {
        "rs" => "\u{e7a8}",
        "toml" | "yaml" | "yml" | "json" => "\u{e615}",
        "md" => "\u{f48a}",
        "png" | "jpg" | "jpeg" | "gif" | "webp" => "\u{f1c5}",
        "zip" | "gz" | "tar" | "7z" => "\u{f1c6}",
        _ => "\u{f15b}",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::entry::EntryKind;
    use std::path::PathBuf;

    fn entrada(name: &str, kind: EntryKind, executable: bool) -> Entry {
        Entry {
            name: name.to_string(),
            path: PathBuf::from(name),
            kind,
            len: 0,
            modified: None,
            mode: 0o644,
            hidden: name.starts_with('.'),
            executable,
        }
    }

    #[test]
    fn el_color_del_tamano_escala_con_la_magnitud() {
        // Lo pesado tiene que saltar a la vista sin necesidad de ordenar.
        assert_eq!(size_style(Some(1024)).fg, Some(Color::DarkGray));
        assert_eq!(size_style(Some(2 * 1024 * 1024 * 1024)).fg, Some(Color::Yellow));
        assert_eq!(size_style(Some(20 * 1024 * 1024 * 1024)).fg, Some(Color::Red));
        assert_eq!(size_style(None).fg, Some(Color::DarkGray));
    }

    // Finding 3: el spec pide gris por debajo de 100 MB, amarillo por encima
    // de 1 GB y rojo por encima de 10 GB. El código no tenía banda de 100 MB:
    // el gris llegaba hasta 1 GB. Se fija cada frontera exacta —justo debajo
    // y justo en el corte— para que ningún futuro cambio la vuelva a mover
    // sin que un test se entere.
    #[test]
    fn el_color_del_tamano_respeta_las_fronteras_exactas_del_spec() {
        const MB: u64 = 1024 * 1024;
        const GB: u64 = 1024 * MB;

        // Por debajo de 100 MB: gris.
        assert_eq!(size_style(Some(100 * MB - 1)).fg, Some(Color::DarkGray));
        // De 100 MB (inclusive) a 1 GB: ya no es gris —esa es justo la banda
        // que faltaba— ni tampoco amarillo todavía.
        assert_eq!(size_style(Some(100 * MB)).fg, Some(Color::Reset));
        assert_eq!(size_style(Some(GB - 1)).fg, Some(Color::Reset));
        // De 1 GB (inclusive) a 10 GB: amarillo.
        assert_eq!(size_style(Some(GB)).fg, Some(Color::Yellow));
        assert_eq!(size_style(Some(10 * GB - 1)).fg, Some(Color::Yellow));
        // 10 GB (inclusive) en adelante: rojo.
        assert_eq!(size_style(Some(10 * GB)).fg, Some(Color::Red));
    }

    #[test]
    fn cada_tipo_de_entrada_tiene_su_color() {
        assert_eq!(entry_style(&entrada("src", EntryKind::Dir, false), false).fg, Some(Color::Blue));
        assert_eq!(entry_style(&entrada("run.sh", EntryKind::File, true), false).fg, Some(Color::Green));
        let enlace = entrada("l", EntryKind::Symlink { to_dir: false, broken: false }, false);
        assert_eq!(entry_style(&enlace, false).fg, Some(Color::Cyan));
        let roto = entrada("l", EntryKind::Symlink { to_dir: false, broken: true }, false);
        assert_eq!(entry_style(&roto, false).fg, Some(Color::Red));
    }

    #[test]
    fn lo_marcado_se_distingue_de_lo_no_marcado() {
        let e = entrada("a.txt", EntryKind::File, false);
        assert_ne!(entry_style(&e, true), entry_style(&e, false));
    }

    #[test]
    fn hay_diez_fotogramas_de_spinner() {
        assert_eq!(SPINNER.len(), 10);
    }
}
