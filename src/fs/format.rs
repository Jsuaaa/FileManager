//! Formateo de tamaños, fechas, permisos y rutas para la interfaz.
//!
//! TAREA 2: aquí solo están las firmas.
#![allow(dead_code, unused_variables)]

use std::path::Path;
use std::time::SystemTime;

use jiff::{Timestamp, Zoned};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::fs::sizer::SizeState;
use crate::ui::theme::SPINNER;

/// "82 B" · "1.0 KB" · "4.2 MB" · "1.1 GB".
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value < 10.0 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}

pub fn size_state(state: SizeState, frame: usize) -> String {
    match state {
        SizeState::Pending => "·".to_string(),
        SizeState::Computing(bytes) => {
            let spin = SPINNER[frame % SPINNER.len()];
            format!("{spin} {}", size(bytes))
        }
        SizeState::Done { bytes, approx } => {
            if approx {
                format!("~{}", size(bytes))
            } else {
                size(bytes)
            }
        }
        SizeState::Partial(bytes) => format!(">{}", size(bytes)),
        SizeState::Failed => "—".to_string(),
    }
}

/// "hoy 20:12" · "ayer 09:03" · "12 mar 2025".
pub fn modified(t: Option<SystemTime>) -> String {
    let Some(t) = t else { return "—".to_string() };
    let Ok(ts) = Timestamp::try_from(t) else {
        return "—".to_string();
    };
    let zoned = ts.to_zoned(jiff::tz::TimeZone::system());
    let now = Zoned::now();
    let dias = now.date().since(zoned.date()).map(|s| s.get_days()).unwrap_or(0);
    match dias {
        0 => format!("hoy {}", zoned.strftime("%H:%M")),
        1 => format!("ayer {}", zoned.strftime("%H:%M")),
        2..=6 => format!("hace {dias} días"),
        _ => zoned.strftime("%d %b %Y").to_string(),
    }
}

/// "rw-r--r--".
pub fn mode(mode: u32) -> String {
    let bits = mode & 0o777;
    let mut out = String::with_capacity(9);
    for shift in [6, 3, 0] {
        let g = (bits >> shift) & 0o7;
        out.push(if g & 0b100 != 0 { 'r' } else { '-' });
        out.push(if g & 0b010 != 0 { 'w' } else { '-' });
        out.push(if g & 0b001 != 0 { 'x' } else { '-' });
    }
    out
}

pub fn truncate_left(s: &str, max: usize) -> String {
    if s.width() <= max {
        return s.to_string();
    }
    if max <= 1 {
        return "…".to_string();
    }
    let budget = max - 1;
    let mut w = 0;
    let mut taken = String::new();
    for ch in s.chars().rev() {
        let cw = ch.width().unwrap_or(0);
        if w + cw > budget {
            break;
        }
        taken.push(ch);
        w += cw;
    }
    let tail: String = taken.chars().rev().collect();
    format!("…{tail}")
}

pub fn truncate_right(s: &str, max: usize) -> String {
    if s.width() <= max {
        return s.to_string();
    }
    if max <= 1 {
        return "…".to_string();
    }
    let budget = max - 1;
    let mut w = 0;
    let mut out = String::new();
    for ch in s.chars() {
        let cw = ch.width().unwrap_or(0);
        if w + cw > budget {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}

/// `/Users/x/p` → `~/p`.
pub fn tilde(path: &Path) -> String {
    let text = path.to_string_lossy().to_string();
    match dirs::home_dir() {
        Some(home) => match path.strip_prefix(&home) {
            Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => text,
        },
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatea_tamanos_con_una_decimal_solo_por_debajo_de_diez() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(82), "82 B");
        assert_eq!(size(1023), "1023 B");
        assert_eq!(size(1024), "1.0 KB");
        assert_eq!(size(12_345), "12 KB");
        assert_eq!(size(4_404_019), "4.2 MB");
        assert_eq!(size(1_181_116_006), "1.1 GB");
    }

    #[test]
    fn trunca_por_la_izquierda_respetando_el_ancho_visual() {
        assert_eq!(truncate_left("/Users/juan/proyectos", 21), "/Users/juan/proyectos");
        assert_eq!(truncate_left("/Users/juan/proyectos", 10), "…proyectos");
        // Un CJK ocupa dos celdas: cuatro caracteres más la elipsis son nueve.
        assert_eq!(truncate_right("日本語のファイル.txt", 9), "日本語の…");
    }

    #[test]
    fn formatea_permisos_unix() {
        assert_eq!(mode(0o100644), "rw-r--r--");
        assert_eq!(mode(0o040755), "rwxr-xr-x");
    }

    #[test]
    fn el_estado_de_tamano_distingue_calculado_de_parcial_y_aproximado() {
        assert_eq!(size_state(SizeState::Done { bytes: 82, approx: false }, 0), "82 B");
        assert_eq!(size_state(SizeState::Done { bytes: 82, approx: true }, 0), "~82 B");
        assert_eq!(size_state(SizeState::Partial(1024), 0), ">1.0 KB");
        assert_eq!(size_state(SizeState::Failed, 0), "—");
        assert!(size_state(SizeState::Computing(1024), 3).ends_with("1.0 KB"));
    }
}
