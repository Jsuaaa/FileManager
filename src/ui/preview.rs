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
use crate::config::PREVIEW_SNIFF;
use crate::fs::entry::Entry;
use crate::fs::format;
use crate::fs::listing::{ListOptions, read_dir};
use crate::ui::theme;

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
/// la terminal: solo se leen como texto los primeros `PREVIEW_SNIFF` bytes, y
/// solo si son UTF-8 válido y no contienen ningún byte nulo.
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
    let mut buf = vec![0u8; PREVIEW_SNIFF.min(entry.len as usize)];
    let Ok(n) = f.read(&mut buf) else {
        return Preview::Denied;
    };
    buf.truncate(n);

    // Un byte nulo: no es texto, y leerlo como tal ensuciaría la terminal con
    // caracteres de control.
    if buf.contains(&0) {
        return preview_binaria(entry);
    }

    // El corte de PREVIEW_SNIFF puede caer en medio de un carácter multibyte
    // (una tilde, una eñe...): eso sigue siendo texto válido, solo que
    // truncado, y no hay que confundirlo con UTF-8 de verdad inválido.
    // `error_len()` es la forma de distinguirlos: da `None` exactamente
    // cuando el error es un fin de entrada inesperado (el arranque de una
    // secuencia que una continuación posterior —nunca leída, porque cayó tras
    // el corte— habría completado), y `Some` cuando la secuencia ya es
    // inválida con los bytes que hay.
    match std::str::from_utf8(&buf) {
        Ok(_) => {}
        Err(e) if e.error_len().is_none() => {
            // Esos bytes finales incompletos no se pueden reconstruir con lo
            // que se leyó: se descartan, en vez de mostrarse como el "�" de
            // reemplazo de `from_utf8_lossy`.
            buf.truncate(e.valid_up_to());
        }
        Err(_) => return preview_binaria(entry),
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

/// El panel de metadatos que sustituye al contenido cuando `entry` no se
/// puede (o no se debe) mostrar como texto.
fn preview_binaria(entry: &Entry) -> Preview {
    let kind = match entry.extension().as_str() {
        "" => "binary".to_string(),
        ext => format!("{} file", ext.to_uppercase()),
    };
    Preview::Binary { kind, len: entry.len, modified: entry.modified, mode: entry.mode }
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
        .unwrap_or_else(|| "preview".to_string());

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
        Preview::Empty => vec![Line::styled("(empty)", theme::border_style(false))],
        Preview::Denied => vec![Line::styled(
            "no read permission",
            theme::severity_style(crate::app::Severity::Warn),
        )],
        // Las tres etiquetas ocupan nueve columnas exactas —relleno incluido—
        // para que los valores queden alineados en la misma columna.
        Preview::Binary { kind, len, modified, mode } => vec![
            Line::styled(kind.clone(), theme::title_style(false)),
            Line::raw(""),
            Line::from(vec![Span::raw("Size     "), Span::raw(format::size(*len))]),
            Line::from(vec![Span::raw("Modified "), Span::raw(format::modified(*modified))]),
            Line::from(vec![Span::raw("Perms    "), Span::raw(format::mode(*mode))]),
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
                // El mismo valor que se acaba de formatear arriba: el peso
                // recursivo para carpetas (`e.len` es el tamaño del propio
                // inodo, irrelevante) y el tamaño de archivo para el resto.
                // Igual que `fila()` en `ui::panes`.
                let bytes = if e.is_dir() { app.sizes.get(&e.path).bytes() } else { Some(e.len) };
                Line::from(vec![
                    Span::styled(
                        format::truncate_right(&e.name, disponible.saturating_sub(10)),
                        theme::entry_style(e, false),
                    ),
                    Span::raw("  "),
                    Span::styled(peso, theme::size_style(bytes)),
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
                assert_eq!(kind, "JPG file");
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

    // Finding 1: un carácter multibyte partido justo por el corte de
    // PREVIEW_SNIFF (8 KB) seguía siendo texto UTF-8 válido, pero
    // `from_utf8(&buf).is_err()` no distinguía "truncado a mitad de carácter"
    // de "de verdad inválido", así que cualquier .txt cuya tilde cayera justo
    // ahí se veía como binario. Con acentos —la mayoría de los archivos, en
    // español— esto podía depender solo de la longitud del archivo.
    #[test]
    fn un_texto_valido_no_se_confunde_con_binario_si_el_corte_de_8kb_parte_un_caracter() {
        let d = TempDir::new().unwrap();
        // Reproduce el caso reportado: un .txt de 8212 bytes cuya única tilde
        // queda partida por el corte de lectura de 8 KB (PREVIEW_SNIFF). El
        // primer byte de "é" es el byte en la posición PREVIEW_SNIFF-1 (el
        // último que se lee); su continuación cae en la posición
        // PREVIEW_SNIFF, la primera que se queda fuera del sniff.
        let relleno = "a".repeat(PREVIEW_SNIFF - 1);
        let mut contenido = format!("{relleno}é");
        // Relleno inerte tras el corte: nunca se lee (el sniff se detiene en
        // PREVIEW_SNIFF bytes), solo reproduce el tamaño exacto del informe
        // por si algún día `entry.len` entra en el cálculo.
        contenido.push_str(&"x".repeat(8212 - contenido.len()));
        assert_eq!(contenido.len(), 8212, "reproduce el tamaño exacto del informe");
        fs::write(d.path().join("tilde.txt"), &contenido).unwrap();

        let e = Entry::from_path(&d.path().join("tilde.txt")).unwrap();
        match compute(&e, &ListOptions::default(), 500) {
            Preview::Text(lineas) => {
                // El carácter partido por el corte —del que solo se leyó la
                // mitad— no se puede reconstruir con los bytes disponibles:
                // se descarta, en vez de mostrarse como el "�" de reemplazo
                // de `from_utf8_lossy`. Lo que sí se leyó entero (las 8191
                // "a") tiene que sobrevivir intacto.
                assert_eq!(lineas.len(), 1, "líneas inesperadas: {lineas:?}");
                assert_eq!(
                    lineas[0],
                    "a".repeat(PREVIEW_SNIFF - 1),
                    "el contenido antes de la tilde partida debe conservarse íntegro y sin \
                     carácter de reemplazo al final"
                );
            }
            otro => panic!(
                "un .txt válido en UTF-8 no debe verse como binario solo porque el corte de \
                 8 KB parte un carácter multibyte por la mitad: {otro:?}"
            ),
        }
    }

    // Finding 2: al previsualizar una carpeta, el peso de cada hijo se
    // coloreaba con `size_style(Some(e.len))` —el tamaño del propio inodo de
    // la entrada, irrelevante en un directorio— en vez del tamaño recursivo
    // que es lo que de verdad se muestra como peso (`size_state`). Una
    // carpeta de 50 GB se veía gris en la vista previa y roja en la columna
    // central, para la misma carpeta.
    #[test]
    fn el_peso_de_una_subcarpeta_en_la_vista_previa_se_colorea_por_su_tamano_recursivo() {
        use ratatui::backend::TestBackend;
        use ratatui::style::Color;

        // "grande" vive fuera de `cwd` (en un TempDir aparte) a propósito: si
        // fuera un hijo real de `cwd`, `App::reload` la encolaría en
        // `request_visible_sizes` y un hilo de `SizeService` calcularía su
        // tamaño real (0, por estar vacía) en carrera con el `set` de abajo,
        // pisándolo al azar. Aquí el único escritor de ese tamaño es el test.
        let cwd = TempDir::new().unwrap();
        let otro = TempDir::new().unwrap();
        fs::create_dir(otro.path().join("grande")).unwrap();
        let grande = Entry::from_path(&otro.path().join("grande")).unwrap();
        // El tamaño del propio inodo de un directorio vacío es minúsculo: si
        // el color saliera de ahí, sería gris pase lo que pase.
        assert!(grande.len < 1024, "precondición: el inodo de la carpeta es pequeño");

        let (tx, _rx) = crossbeam_channel::unbounded();
        let mut app = crate::app::App::new(cwd.path().to_path_buf(), false, tx).unwrap();
        app.sizes.set(
            &grande.path,
            crate::fs::sizer::SizeState::Done { bytes: 50 * 1024 * 1024 * 1024, approx: false },
        );
        app.preview = Preview::Dir(vec![grande]);

        let mut t = ratatui::Terminal::new(TestBackend::new(60, 10)).unwrap();
        t.draw(|f| render_preview(f, f.area(), &app)).unwrap();

        let buf = t.backend().buffer();
        let area = buf.area();
        let filas: Vec<String> = (0..area.height)
            .map(|y| (0..area.width).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect();
        let (y, fila) = filas
            .iter()
            .enumerate()
            .find(|(_, l)| l.contains("50 GB"))
            .unwrap_or_else(|| panic!("no se ve el peso «50 GB» en la vista previa: {filas:?}"));
        let celdas: Vec<char> = fila.chars().collect();
        let buscado: Vec<char> = "50 GB".chars().collect();
        let x = (0..=celdas.len() - buscado.len())
            .find(|&i| celdas[i..i + buscado.len()] == buscado[..])
            .unwrap();

        assert_eq!(
            buf[(x as u16, y as u16)].fg,
            Color::Red,
            "el peso de una subcarpeta debe colorearse con su tamaño recursivo (50 GB → rojo), \
             no con el tamaño de su propio inodo: fila={fila:?}"
        );
    }
}
