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
        body: vec!["target/  (1.1 GB)".into()],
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

/// El hueco de seguridad que cierra la tarea 15: con varios elementos
/// marcados, el borrado permanente mostraba un recuento pero nunca los
/// nombres de lo que iba a destruir. Ahora el diálogo tiene que enseñar cada
/// nombre, igual que ya hacía el de la Papelera.
#[test]
fn el_borrado_permanente_de_varios_nombra_cada_elemento_en_pantalla() {
    let modal = Modal::TypeToConfirm {
        title: "Borrado PERMANENTE de 3 elementos".into(),
        body: vec![
            "foto-vacaciones.jpg  (2.3 MB)".into(),
            "informe-final.pdf  (480 KB)".into(),
            "proyecto-viejo/  (1.1 GB)".into(),
        ],
        expected: "borrar".into(),
        buffer: String::new(),
        action: PendingAction::DeletePermanent(vec![]),
    };
    let mut t = Terminal::new(TestBackend::new(70, 20)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &modal)).unwrap();

    let out = texto(&t);
    assert!(out.contains("foto-vacaciones.jpg"), "nombra el primero: {out}");
    assert!(out.contains("2.3 MB"), "y su peso: {out}");
    assert!(out.contains("informe-final.pdf"), "nombra el segundo: {out}");
    assert!(out.contains("proyecto-viejo/"), "nombra el tercero: {out}");
    assert!(out.contains("1.1 GB"), "y el peso del tercero: {out}");
}

/// Cuando son demasiados para caber, la lista se corta pero lo dice: nunca
/// en silencio. `App::describir` ya produce esta línea final; aquí se
/// comprueba que también llega a la pantalla.
#[test]
fn el_borrado_permanente_de_muchos_avisa_cuantos_quedan_fuera_de_la_lista() {
    let mut body: Vec<String> = (0..12).map(|i| format!("archivo-{i:02}.txt  (1 B)")).collect();
    body.push("… y 8 más".into());
    let modal = Modal::TypeToConfirm {
        title: "Borrado PERMANENTE de 20 elementos".into(),
        body,
        expected: "borrar".into(),
        buffer: String::new(),
        action: PendingAction::DeletePermanent(vec![]),
    };
    let mut t = Terminal::new(TestBackend::new(70, 30)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &modal)).unwrap();

    let out = texto(&t);
    assert!(out.contains("… y 8 más"), "dice cuántos quedan fuera, no los silencia: {out}");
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
//
// Desde que la ayuda tiene sección «Salir», la última línea del cuadro es la
// de Ctrl-C, así que se vigilan las dos: la del borrado permanente (que es la
// que se recortaba) y la última de verdad. Añadir texto a `AYUDA` sin mirar
// esta aserción es exactamente cómo se vuelve a empujar algo fuera del cuadro.
#[test]
fn la_ayuda_cabe_entera_en_una_terminal_normal() {
    let mut t = Terminal::new(TestBackend::new(90, 25)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &Modal::Help)).unwrap();

    let out = texto(&t);
    assert!(out.contains("borrado"), "se recortó la ayuda: {out}");
    assert!(out.contains("permanente"), "se recortó la ayuda: {out}");
    assert!(out.contains("^c"), "la última línea de la ayuda quedó fuera del cuadro: {out}");
    assert!(
        out.contains("cualquier modo"),
        "la última línea de la ayuda quedó fuera del cuadro: {out}"
    );
}

/// La ayuda es el único sitio donde se aprende que la barra de progreso no
/// secuestra la aplicación: si esa línea desaparece, el arreglo existe pero
/// nadie se entera.
#[test]
fn la_ayuda_dice_que_se_puede_salir_con_una_operacion_en_curso() {
    let mut t = Terminal::new(TestBackend::new(90, 25)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &Modal::Help)).unwrap();

    let out = texto(&t);
    assert!(out.contains("con una operación en curso"), "{out}");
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

// `total` se mide con `tree_bytes` antes de que la copia arranque; si un
// archivo crece mientras tanto, `done` puede terminar superando a `total`.
// Sin un tope, el porcentaje pasa de 100 y "░".repeat(40 - llenas) hace
// panic por desbordamiento de `usize` en cuanto `done` supera a `total` en
// más de un ~3 %.
#[test]
fn el_progreso_no_entra_en_panico_si_done_supera_a_total() {
    let modal = Modal::Progress { label: "Copiando".into(), done: 1050, total: 1000 };
    let mut t = Terminal::new(TestBackend::new(70, 20)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &modal)).unwrap();

    let out = texto(&t);
    assert!(out.contains("100%"), "el porcentaje se topa en 100, no sigue subiendo: {out}");
}
