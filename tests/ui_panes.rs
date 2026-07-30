//! Tarea 9 — «Las tres columnas»: padre, actual y vista previa juntas.
//!
//! Mientras la ola D se desarrolló en paralelo, este archivo vivía en un
//! worktree aislado donde `preview::render_preview` (tarea 10) era todavía
//! un stub sin marco propio, así que el primer test solo podía comprobar
//! dos columnas — la aserción de las tres completas quedó anotada como
//! «asunto de integración». Con la ola D ya fusionada en el árbol principal
//! (columnas, vista previa, barra de estado y modales conviviendo), ese
//! test se completó: ahora comprueba que las tres columnas Miller se
//! dibujan juntas, cada una con su propio marco redondeado.
use std::fs;
use std::ops::Range;

use crossbeam_channel::unbounded;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::{Constraint, Layout, Rect};
use tempfile::TempDir;

use fm::app::App;

fn lineas(t: &Terminal<TestBackend>) -> Vec<String> {
    let buf = t.backend().buffer();
    let area = buf.area();
    (0..area.height)
        .map(|y| (0..area.width).map(|x| buf[(x, y)].symbol()).collect())
        .collect()
}

/// Spec §11: una carpeta ilegible enseña un panel con el motivo. Una columna
/// central vacía y muda es indistinguible de una carpeta vacía de verdad.
#[test]
fn una_carpeta_ilegible_dibuja_el_motivo_en_la_columna_central() {
    use std::os::unix::fs::PermissionsExt;

    let d = TempDir::new().unwrap();
    let secreta = d.path().join("secreta");
    fs::create_dir(&secreta).unwrap();
    fs::set_permissions(&secreta, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&secreta).is_ok() {
        // Como root no hay permiso que denegar. Se dice en voz alta: un test
        // que se salta en silencio se lee como cobertura sin serlo.
        fs::set_permissions(&secreta, fs::Permissions::from_mode(0o755)).unwrap();
        eprintln!(
            "saltando una_carpeta_ilegible_dibuja_el_motivo_en_la_columna_central: \
             {:?} se deja leer con permisos 000, así que esto corre como root \
             y no hay lectura que denegar",
            secreta
        );
        return;
    }

    let (tx, _rx) = unbounded();
    let mut app = App::new(secreta.clone(), false, tx).unwrap();
    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    let out = lineas(&t).join("\n");
    fs::set_permissions(&secreta, fs::Permissions::from_mode(0o755)).unwrap();

    assert!(out.contains("No se puede leer"), "el panel dice que no se pudo leer:\n{out}");
    assert!(out.contains("permiso denegado"), "y por qué:\n{out}");
}

/// Y el panel no puede desbordar la columna a ningún ancho, igual que el
/// listado normal.
#[test]
fn el_panel_de_carpeta_ilegible_no_desborda_a_ningun_ancho() {
    use std::os::unix::fs::PermissionsExt;

    let d = TempDir::new().unwrap();
    let secreta = d.path().join("una-carpeta-con-un-nombre-larguísimo-que-no-cabe");
    fs::create_dir(&secreta).unwrap();
    fs::set_permissions(&secreta, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&secreta).is_ok() {
        fs::set_permissions(&secreta, fs::Permissions::from_mode(0o755)).unwrap();
        eprintln!(
            "saltando el_panel_de_carpeta_ilegible_no_desborda_a_ningun_ancho: \
             {:?} se deja leer con permisos 000, así que esto corre como root \
             y no hay lectura que denegar",
            secreta
        );
        return;
    }

    let (tx, _rx) = unbounded();
    let mut app = App::new(secreta.clone(), false, tx).unwrap();
    for ancho in [1u16, 3, 8, 15, 22, 33, 60, 100] {
        let mut t = Terminal::new(TestBackend::new(ancho, 8)).unwrap();
        t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
        for l in lineas(&t) {
            assert_eq!(l.chars().count(), ancho as usize, "ancho={ancho}: una fila desbordó");
        }
    }
    fs::set_permissions(&secreta, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn las_tres_columnas_miller_se_dibujan_juntas_con_bordes_redondeados_y_los_nombres_dentro() {
    let d = TempDir::new().unwrap();
    fs::create_dir(d.path().join("carpeta")).unwrap();
    fs::write(d.path().join("archivo.txt"), vec![b'x'; 82]).unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();

    let out = lineas(&t);
    let todo = out.join("\n");
    assert!(todo.contains('╭') && todo.contains('╯'), "bordes redondeados");
    // Las tres columnas Miller —padre, actual y vista previa— comparten la
    // misma fila superior, cada una con su propia esquina redondeada: ya no
    // es solo «mis columnas», es el layout completo ya integrado.
    assert_eq!(
        out[0].matches('╭').count(),
        3,
        "las tres columnas Miller (padre, actual y vista previa) se dibujan juntas, \
         cada una con su borde redondeado"
    );
    // Y no es solo que arranquen juntas: las tres terminan de dibujarse. El
    // cuerpo ocupa todas las filas salvo las 2 últimas —la barra de estado,
    // `Layout::vertical([Min(3), Length(2)])` en `ui::render`—, así que la
    // fila inferior del marco de las tres columnas es la última del cuerpo.
    let fila_inferior_del_cuerpo = out.len() - 1 - 2;
    assert_eq!(
        out[fila_inferior_del_cuerpo].matches('╰').count(),
        3,
        "las tres columnas terminan su borde redondeado en la misma fila inferior"
    );
    assert!(todo.contains("carpeta"));
    assert!(todo.contains("archivo.txt"));
    assert!(todo.contains("82 B"), "el peso de los archivos se muestra siempre");

    let nombre_cwd = d.path().file_name().unwrap().to_string_lossy().to_string();
    assert!(
        todo.contains(&nombre_cwd),
        "el título de la columna central muestra la ruta actual (abreviada con ~ si aplica)"
    );
}

#[test]
fn los_nombres_largos_se_truncan_sin_desbordar_la_columna() {
    let d = TempDir::new().unwrap();
    let largo = "un-nombre-absurdamente-largo-que-no-cabe-de-ninguna-manera.txt";
    fs::write(d.path().join(largo), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    let mut t = Terminal::new(TestBackend::new(60, 10)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();

    for l in lineas(&t) {
        assert_eq!(l.chars().count(), 60, "ninguna fila desborda el ancho");
    }
    let todo = lineas(&t).join("\n");
    assert!(todo.contains('…'), "se ve la elipsis del truncado");
    // El punto que más importa: un nombre kilométrico no puede empujar el
    // peso fuera de la vista. Si la aritmética del hueco disponible fuera
    // errónea, esto es lo primero que se rompería en silencio.
    assert!(todo.contains("1 B"), "el peso sigue visible aunque el nombre sea larguísimo");
}

#[test]
fn los_nombres_con_glifos_anchos_cjk_se_truncan_por_ancho_visual_sin_desbordar() {
    let d = TempDir::new().unwrap();
    // Cada carácter CJK ocupa dos celdas de terminal. Si el truncado (o el
    // cálculo del hueco disponible) contara caracteres en vez de celdas,
    // esta fila desbordaría la columna o taparía el peso.
    let nombre = format!("{}.txt", "日".repeat(30));
    fs::write(d.path().join(&nombre), vec![b'x'; 5]).unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    let mut t = Terminal::new(TestBackend::new(60, 10)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();

    for l in lineas(&t) {
        assert_eq!(l.chars().count(), 60, "ninguna fila desborda el ancho con glifos anchos");
    }
    let todo = lineas(&t).join("\n");
    assert!(todo.contains('…'), "el nombre CJK también se trunca con elipsis");
    assert!(todo.contains("5 B"), "el peso sigue pegado a la derecha; el CJK no lo tapa");
}

/// Índice de celda (no de byte) en la que termina la primera aparición de
/// `patron` dentro de `fila`. Cada celda del buffer es un único `char`
/// (incluso los bordes y los iconos, que ocupan varios bytes en UTF-8), así
/// que indexar por `char` es lo único que se corresponde con columnas reales
/// de la terminal.
fn fin_columna(fila: &str, patron: &str) -> Option<usize> {
    let celdas: Vec<char> = fila.chars().collect();
    let buscado: Vec<char> = patron.chars().collect();
    if buscado.len() > celdas.len() {
        return None;
    }
    (0..=celdas.len() - buscado.len())
        .find(|&i| celdas[i..i + buscado.len()] == buscado[..])
        .map(|i| i + buscado.len())
}

/// El mismo reparto horizontal que usa `render_panes` en `src/ui/panes.rs`
/// (20 % / 45 % / 35 % entre padre, actual y vista previa), replicado aquí
/// para poder acotar una búsqueda a la franja de celdas que pertenece a la
/// columna central. Hace falta: la columna de vista previa titula su marco
/// con el nombre de la entrada seleccionada bajo el cursor (por defecto, la
/// primera de la lista), así que un nombre de archivo puede aparecer
/// legítimamente fuera de la columna central, en una fila —la del borde
/// superior de la vista previa— que no tiene ningún peso cerca.
fn franja_columna_central(ancho_total: u16) -> Range<usize> {
    let area = Rect::new(0, 0, ancho_total, 1);
    let [_izq, centro, _der] = Layout::horizontal([
        Constraint::Percentage(20),
        Constraint::Percentage(45),
        Constraint::Percentage(35),
    ])
    .areas(area);
    centro.x as usize..(centro.x + centro.width) as usize
}

/// Solo las celdas de `fila` que caen dentro de `franja`. Por celdas, no por
/// bytes: igual que en `fin_columna`, los bordes y los iconos son multibyte
/// en UTF-8.
fn recortar(fila: &str, franja: &Range<usize>) -> String {
    fila.chars().skip(franja.start).take(franja.end - franja.start).collect()
}

#[test]
fn el_peso_termina_siempre_en_la_misma_columna_sin_importar_el_largo_del_nombre() {
    let d = TempDir::new().unwrap();
    // Tres nombres de longitud muy distinta y tres pesos de longitud
    // distinta también (3, 5 y 6 caracteres): si el hueco para el nombre no
    // se calculara ANTES de truncar, el borde derecho del peso bailaría.
    fs::write(d.path().join("a.txt"), vec![b'x'; 1]).unwrap(); // "1 B"
    fs::write(d.path().join("nombre-medio-largo.txt"), vec![b'x'; 100]).unwrap(); // "100 B"
    fs::write(d.path().join("nombre-bastante-mas-largo-aun.txt"), vec![b'x'; 2048]).unwrap(); // "2.0 KB"

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    // Ancho generoso para que ninguno de los tres nombres se trunque: lo que
    // se examina aquí es la alineación, no el truncado.
    let ancho_total: u16 = 120;
    let mut t = Terminal::new(TestBackend::new(ancho_total, 10)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();

    // Acotado a la columna central: por defecto el cursor selecciona la
    // primera entrada ("a.txt", la primera en orden alfabético), y la
    // columna de vista previa titula su marco con ese mismo nombre — sin
    // acotar, la búsqueda podría confundir esa fila de título con la fila
    // de la lista que de verdad interesa.
    let franja = franja_columna_central(ancho_total);
    let bandas: Vec<String> = lineas(&t).iter().map(|l| recortar(l, &franja)).collect();

    let casos = [
        ("a.txt", "1 B"),
        ("nombre-medio-largo.txt", "100 B"),
        ("nombre-bastante-mas-largo-aun.txt", "2.0 KB"),
    ];
    let posiciones: Vec<usize> = casos
        .iter()
        .map(|(nombre, peso)| {
            let banda = bandas.iter().find(|b| b.contains(nombre)).unwrap_or_else(|| {
                panic!("no se encontró la fila de «{nombre}» en la columna central")
            });
            fin_columna(banda, peso).unwrap_or_else(|| {
                panic!("no se encontró «{peso}» en la fila de «{nombre}» dentro de la columna central")
            })
        })
        .collect();

    assert!(
        posiciones.iter().all(|&p| p == posiciones[0]),
        "el peso debe terminar en la misma columna en toda fila, sin importar cuán largo sea \
         el nombre o el propio peso: {posiciones:?}"
    );
}

#[test]
fn ningun_ancho_de_terminal_desborda_una_fila_ni_produce_panico() {
    let d = TempDir::new().unwrap();
    let nombre = format!("{}.txt", "日".repeat(30));
    fs::write(d.path().join(&nombre), vec![b'x'; 5]).unwrap();
    fs::write(d.path().join("archivo.txt"), vec![b'x'; 82]).unwrap();
    fs::create_dir(d.path().join("carpeta")).unwrap();

    // Desde anchos extremadamente angostos hasta generosos: en ninguno debe
    // desbordar una fila ni hacer panic la aritmética de `panes.rs`.
    for ancho in [1u16, 3, 8, 15, 22, 33, 60, 100, 157] {
        let (tx, _rx) = unbounded();
        let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
        let mut t = Terminal::new(TestBackend::new(ancho, 8)).unwrap();
        t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
        for l in lineas(&t) {
            assert_eq!(l.chars().count(), ancho as usize, "ancho={ancho}: una fila desbordó");
        }
    }
}
