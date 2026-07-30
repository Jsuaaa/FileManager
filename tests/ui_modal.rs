use ratatui::Terminal;
use ratatui::backend::TestBackend;

use fm::app::{Modal, PendingAction, Severity};
use fm::ui::modal::{centered, render_modal};

fn texto(t: &Terminal<TestBackend>) -> String {
    let buf = t.backend().buffer();
    let area = buf.area();
    (0..area.height)
        .map(|y| (0..area.width).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn centrar_deja_el_mismo_margen_a_ambos_lados() {
    let area = ratatui::layout::Rect::new(0, 0, 100, 40);
    let r = centered(area, 40, 10);
    assert_eq!(r.width, 40);
    assert_eq!(r.height, 10);
    assert_eq!(r.x, 30);
    assert_eq!(r.y, 15);
}

#[test]
fn el_modal_de_confirmacion_dibuja_titulo_y_cuerpo() {
    let modal = Modal::Confirm {
        title: "Mover a la Papelera".into(),
        body: vec!["target/  (1.1 GB)".into()],
        action: PendingAction::Trash(vec![]),
        severity: Severity::Warn,
    };
    let mut t = Terminal::new(TestBackend::new(70, 20)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &modal)).unwrap();

    let out = texto(&t);
    assert!(out.contains("Mover a la Papelera"));
    assert!(out.contains("target/  (1.1 GB)"));
    assert!(out.contains("enter"), "recuerda cómo confirmar: {out}");
}

#[test]
fn el_modal_de_entrada_muestra_el_cursor_dentro_del_texto() {
    let modal = Modal::Input {
        title: "Renombrar".into(),
        buffer: "Cargo.toml".into(),
        cursor: 5,
        action: PendingAction::Rename("/x/Cargo.toml".into()),
    };
    let mut t = Terminal::new(TestBackend::new(70, 20)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &modal)).unwrap();

    let out = texto(&t);
    assert!(out.contains("Renombrar"));
    assert!(out.contains("Cargo"));
    assert!(out.contains('█'), "el cursor se ve: {out}");
}

#[test]
fn el_borrado_permanente_pide_escribir_el_nombre() {
    let modal = Modal::TypeToConfirm {
        title: "Borrado PERMANENTE".into(),
        expected: "target".into(),
        buffer: "tar".into(),
        action: PendingAction::DeletePermanent(vec![]),
    };
    let mut t = Terminal::new(TestBackend::new(70, 20)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &modal)).unwrap();

    let out = texto(&t);
    assert!(out.contains("PERMANENTE"));
    assert!(out.contains("target"), "dice qué hay que escribir: {out}");
}

// La altura del modal se calcula sobre filas ya envueltas (lo que `Wrap` va
// a necesitar), no sobre líneas lógicas: si alguien vuelve a la fórmula
// ingenua (una fila por línea del cuerpo), esta aserción vuelve a fallar,
// porque el borde recorta la última línea de la ayuda —justo la que
// distingue Papelera de borrado permanente— aun en una terminal corriente.
//
// "borrado" y "permanente" se comprueban por separado, no como frase: a 66
// columnas de ancho de contenido (fijo, no depende de lo ancha que sea la
// terminal) el propio `Wrap` parte esa línea entre esas dos palabras, así
// que nunca aparecen contiguas aunque quepan enteras. Cualquiera de las dos
// que falte es la misma señal: la fórmula ingenua las deja fuera del todo.
#[test]
fn la_ayuda_cabe_entera_en_una_terminal_normal() {
    let mut t = Terminal::new(TestBackend::new(90, 25)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &Modal::Help)).unwrap();

    let out = texto(&t);
    assert!(out.contains("borrado"), "se recortó la ayuda: {out}");
    assert!(out.contains("permanente"), "se recortó la ayuda: {out}");
}

// Una terminal realmente angosta y baja no tiene sitio para el texto
// completo: tiene que recortar sin entrar en pánico, no fingir que cabe.
#[test]
fn la_ayuda_degrada_sin_panico_en_una_terminal_diminuta() {
    let mut t = Terminal::new(TestBackend::new(20, 6)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &Modal::Help)).unwrap();

    let out = texto(&t);
    assert!(out.contains("Atajos"), "el título debe verse aunque el resto no quepa: {out}");
}
