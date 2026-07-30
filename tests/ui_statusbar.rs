use std::fs;

use crossbeam_channel::unbounded;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;

use fm::app::{App, Modal, Mode, Severity};

fn texto(t: &Terminal<TestBackend>) -> String {
    let buf = t.backend().buffer();
    let area = buf.area();
    (0..area.height)
        .map(|y| (0..area.width).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn muestra_conteo_de_elementos_y_modo_de_orden() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();
    fs::write(d.path().join("b.txt"), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();

    let out = texto(&t);
    assert!(out.contains("2 elementos"), "{out}");
    assert!(out.contains("nombre"), "el criterio de orden activo: {out}");
}

#[test]
fn el_toast_reemplaza_los_atajos_mientras_esta_vivo() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.toast("3 movidos, 1 falló", Severity::Warn);

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    assert!(texto(&t).contains("3 movidos, 1 falló"));
}

/// Mientras una operación de archivo está en curso no hay nada que confirmar
/// ni cancelar (`Modal::Progress` no responde a `enter` ni a `esc`: ver
/// `App::on_key_modal`), así que la pista de la barra de estado no puede
/// seguir prometiendo lo que la propia tecla no hace.
#[test]
fn durante_una_operacion_en_curso_no_promete_confirmar_ni_cancelar() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.mode = Mode::Modal(Modal::Progress { label: "Moviendo 1 elemento…".to_string(), done: 0, total: 0 });

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    let out = texto(&t);
    assert!(!out.contains("confirmar"), "no hay nada que confirmar todavía: {out}");
    assert!(!out.contains("cancelar"), "ni que cancelar: {out}");
}

/// La otra mitad de la pista anterior: lo que la barra no puede es callarse
/// lo único que sí responde. Con la barra de progreso puesta la aplicación
/// parece colgada, y quien no sabe que `q` sigue respondiendo mata el proceso
/// desde otra terminal — que es exactamente lo que se arregló al permitir
/// salir durante una operación. Decirlo solo en el README no sirve: nadie va
/// a leerlo mientras mira una copia que no avanza.
#[test]
fn durante_una_operacion_en_curso_dice_que_q_sale() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.mode = Mode::Modal(Modal::Progress {
        label: "Moviendo 1 elemento…".to_string(),
        done: 0,
        total: 0,
    });

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    let out = texto(&t);
    assert!(out.contains("q salir"), "la barra tiene que decir que «q» sale: {out}");
}

/// Y la pista no puede quedarse a medio decir. Salir con una operación en
/// curso mata el hilo en el acto: si estaba copiando entre volúmenes, en el
/// destino queda un archivo truncado o una carpeta a medio copiar, porque la
/// limpieza que normalmente los borra no llega a ejecutarse. Eso lo decide el
/// usuario aquí, mirando la barra, no leyendo el README, así que la barra
/// tiene que decirlo antes de que pulse la tecla.
#[test]
fn durante_una_operacion_en_curso_avisa_de_que_salir_deja_el_trabajo_a_medias() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.mode = Mode::Modal(Modal::Progress {
        label: "Moviendo 1 elemento…".to_string(),
        done: 0,
        total: 0,
    });

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    let out = texto(&t);
    assert!(
        out.contains("a medias"),
        "salir no es una parada limpia y la barra tiene que avisarlo: {out}"
    );
}

#[test]
fn indica_cuantos_hay_marcados() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.marks.insert(d.path().join("a.txt"));

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    assert!(texto(&t).contains("1 marcado"));
}
