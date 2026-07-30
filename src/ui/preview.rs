//! Vista previa de la entrada seleccionada: el listado de una carpeta, las
//! primeras líneas de un texto, o los metadatos de un binario.

use std::io::Read;
use std::path::Path;
use std::time::SystemTime;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Padding, Paragraph};

use crate::app::App;
use crate::fs::entry::Entry;
use crate::fs::format;
use crate::fs::listing::{ListOptions, read_dir};
use crate::ui::theme;

/// Cuántos bytes se leen para decidir si un archivo es texto o binario. No
/// hace falta leer más: si el arranque no es texto válido, el resto tampoco
/// se va a mostrar.
const SNIFF: usize = 8 * 1024;

#[derive(Debug, Clone, Default)]
pub enum Preview {
    #[default]
    None,
    Dir(Vec<Entry>),
    Text(Vec<String>),
    // Los metadatos van con la propia variante en vez de releerse de
    // `App::selected()` al dibujar: eso es lo único que hacía que la vista
    // previa de un binario funcionase solo por casualidad cuando lo
    // enfocado y `selected()` coincidían, y dejaba de ser cierto en cuanto
    // dejaron de hacerlo (ver `App::focused_path`, resultados de búsqueda
    // recursiva).
    Binary { kind: String, len: u64, modified: Option<SystemTime>, mode: u32 },
    Empty,
    Denied,
}

/// Decide qué mostrar para `entry` sin arriesgarse a volcar bytes binarios en
/// la terminal: solo se leen como texto los primeros `SNIFF` bytes, y solo si
/// son UTF-8 válido y no contienen ningún byte nulo.
pub fn compute(entry: &Entry, opts: &ListOptions, max_lines: usize) -> Preview {
    if entry.is_dir() {
        return match read_dir(&entry.path, opts) {
            Ok(v) => Preview::Dir(v),
            Err(_) => Preview::Denied,
        };
    }
    if entry.len == 0 {
        return Preview::Empty;
    }

    let Ok(mut f) = std::fs::File::open(&entry.path) else {
        return Preview::Denied;
    };
    let mut buf = vec![0u8; SNIFF.min(entry.len as usize)];
    let Ok(n) = f.read(&mut buf) else {
        return Preview::Denied;
    };
    buf.truncate(n);

    // Un byte nulo o UTF-8 inválido: no es texto, y leerlo como tal ensuciaría
    // la terminal con caracteres de control.
    let binario = buf.contains(&0) || std::str::from_utf8(&buf).is_err();
    if binario {
        let kind = match entry.extension().as_str() {
            "" => "binario".to_string(),
            ext => format!("archivo {}", ext.to_uppercase()),
        };
        return Preview::Binary { kind, len: entry.len, modified: entry.modified, mode: entry.mode };
    }

    let texto = String::from_utf8_lossy(&buf);
    Preview::Text(
        texto
            .lines()
            .take(max_lines)
            .map(|l| l.replace('\t', "    "))
            .collect(),
    )
}

/// Como [`compute`], pero a partir de una ruta suelta en vez de una `Entry`
/// ya leída. Hace falta durante una búsqueda recursiva: lo que resalta el
/// cursor de resultados es un `PathBuf` de `results.ranked`, no una entrada
/// del listado normal.
pub fn compute_path(path: &Path, opts: &ListOptions, max_lines: usize) -> Preview {
    match Entry::from_path(path) {
        Ok(entry) => compute(&entry, opts, max_lines),
        // Pudo borrarse, o dejar de ser legible, entre que se listó y que le
        // tocó el turno de previsualizarse.
        Err(_) => Preview::Denied,
    }
}

pub fn render_preview(frame: &mut Frame, area: Rect, app: &App) {
    // `focused_path`, no `selected()`: durante una búsqueda recursiva lo que
    // hay que titular es el resultado resaltado, no la fila del listado
    // normal (que durante la búsqueda ni siquiera se ve).
    let titulo = app
        .focused_path()
        .map(|p| match p.file_name() {
            Some(n) => n.to_string_lossy().to_string(),
            None => p.to_string_lossy().to_string(),
        })
        .unwrap_or_else(|| "vista previa".to_string());

    let disponible = area.width.saturating_sub(4) as usize;
    let bloque = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::border_style(false))
        .padding(Padding::horizontal(1))
        .title(Line::styled(
            format!(" {} ", format::truncate_right(&titulo, disponible)),
            theme::title_style(false),
        ));

    let cuerpo: Vec<Line> = match &app.preview {
        Preview::None => vec![Line::raw("")],
        Preview::Empty => vec![Line::styled("(vacío)", theme::border_style(false))],
        Preview::Denied => vec![Line::styled(
            "sin permiso de lectura",
            theme::severity_style(crate::app::Severity::Warn),
        )],
        Preview::Binary { kind, len, modified, mode } => vec![
            Line::styled(kind.clone(), theme::title_style(false)),
            Line::raw(""),
            Line::from(vec![Span::raw("Tamaño   "), Span::raw(format::size(*len))]),
            Line::from(vec![Span::raw("Modif.   "), Span::raw(format::modified(*modified))]),
            Line::from(vec![Span::raw("Permisos "), Span::raw(format::mode(*mode))]),
        ],
        Preview::Text(lineas) => lineas
            .iter()
            .map(|l| Line::raw(format::truncate_right(l, disponible)))
            .collect(),
        Preview::Dir(entries) => entries
            .iter()
            .map(|e| {
                let peso = if e.is_dir() {
                    format::size_state(app.sizes.get(&e.path), app.frame)
                } else {
                    format::size(e.len)
                };
                Line::from(vec![
                    Span::styled(
                        format::truncate_right(&e.name, disponible.saturating_sub(10)),
                        theme::entry_style(e, false),
                    ),
                    Span::raw("  "),
                    Span::styled(peso, theme::size_style(Some(e.len))),
                ])
            })
            .collect(),
    };

    frame.render_widget(Paragraph::new(cuerpo).block(bloque), area);
}

#[cfg(test)]
mod tests {
    use std::fs;
    use tempfile::TempDir;
    use super::*;
    use crate::fs::entry::Entry;
    use crate::fs::listing::ListOptions;

    #[test]
    fn una_carpeta_se_previsualiza_con_su_contenido() {
        let d = TempDir::new().unwrap();
        fs::create_dir(d.path().join("dir")).unwrap();
        fs::write(d.path().join("dir/dentro.txt"), b"x").unwrap();
        let e = Entry::from_path(&d.path().join("dir")).unwrap();
        match compute(&e, &ListOptions::default(), 50) {
            Preview::Dir(v) => assert_eq!(v[0].name, "dentro.txt"),
            otro => panic!("se esperaba Dir, hay {otro:?}"),
        }
    }

    #[test]
    fn un_texto_se_previsualiza_recortado_al_maximo_de_lineas() {
        let d = TempDir::new().unwrap();
        let contenido: String = (0..500).map(|i| format!("linea {i}\n")).collect();
        fs::write(d.path().join("a.txt"), contenido).unwrap();
        let e = Entry::from_path(&d.path().join("a.txt")).unwrap();
        match compute(&e, &ListOptions::default(), 10) {
            Preview::Text(v) => {
                assert_eq!(v.len(), 10);
                assert_eq!(v[0], "linea 0");
            }
            otro => panic!("se esperaba Text, hay {otro:?}"),
        }
    }

    #[test]
    fn un_binario_no_se_intenta_leer_como_texto() {
        let d = TempDir::new().unwrap();
        // Un byte nulo basta para clasificarlo como binario.
        fs::write(d.path().join("a.bin"), [0x00, 0xff, 0x42, 0x00]).unwrap();
        let e = Entry::from_path(&d.path().join("a.bin")).unwrap();
        assert!(matches!(compute(&e, &ListOptions::default(), 10), Preview::Binary { .. }));
    }

    #[test]
    fn un_archivo_vacio_se_marca_como_tal() {
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("vacio.txt"), b"").unwrap();
        let e = Entry::from_path(&d.path().join("vacio.txt")).unwrap();
        assert!(matches!(compute(&e, &ListOptions::default(), 10), Preview::Empty));
    }

    // Añadido sobre los cuatro del brief: la detección de binarios no depende
    // solo del byte nulo. Un JPEG no suele tener ninguno en sus primeros
    // bytes, y aun así hay que reconocerlo como binario por la otra mitad de
    // la condición: UTF-8 inválido.
    #[test]
    fn un_binario_sin_bytes_nulos_tambien_se_detecta_por_utf8_invalido() {
        let d = TempDir::new().unwrap();
        // Cabecera de JPEG: 0xC3 seguido de 0x28 no es una secuencia UTF-8
        // válida, y no hay ni un solo 0x00 en la muestra.
        fs::write(d.path().join("a.jpg"), [0xFF, 0xD8, 0xFF, 0xE0, 0xC3, 0x28]).unwrap();
        let e = Entry::from_path(&d.path().join("a.jpg")).unwrap();
        match compute(&e, &ListOptions::default(), 10) {
            Preview::Binary { kind, len, modified, mode: _ } => {
                assert_eq!(kind, "archivo JPG");
                // Los metadatos viajan con la propia variante: no hay que
                // volver a mirar `entry` (ni releer `App::selected()`, que es
                // lo que hacía `render_preview` antes) para dibujarlos.
                assert_eq!(len, 6);
                assert!(modified.is_some());
            }
            otro => panic!("se esperaba Binary, hay {otro:?}"),
        }
    }

    #[test]
    fn compute_path_previsualiza_a_partir_de_una_ruta_suelta() {
        // Lo que necesita la vista previa durante una búsqueda recursiva: ahí
        // solo hay un `PathBuf` de `results.ranked`, no una `Entry` ya leída.
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("a.txt"), b"contenido").unwrap();
        match compute_path(&d.path().join("a.txt"), &ListOptions::default(), 10) {
            Preview::Text(v) => assert_eq!(v, vec!["contenido".to_string()]),
            otro => panic!("se esperaba Text, hay {otro:?}"),
        }
    }

    #[test]
    fn compute_path_no_entra_en_panico_si_la_ruta_ya_no_existe() {
        let d = TempDir::new().unwrap();
        let fantasma = d.path().join("no-existe.txt");
        assert!(matches!(
            compute_path(&fantasma, &ListOptions::default(), 10),
            Preview::Denied
        ));
    }
}
