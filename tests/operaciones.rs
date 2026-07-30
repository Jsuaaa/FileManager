//! Las operaciones que cambian el disco, y los diálogos que las custodian.
//!
//! La propiedad que vigila esta suite por encima de cualquier otra: **nada
//! toca el disco sin que el usuario lo haya confirmado antes**. Por eso cada
//! una de las cuatro operaciones —renombrar, pegar, Papelera y borrado
//! permanente— tiene aquí su test de `Esc`, que comprueba que cancelar deja
//! el disco exactamente como estaba.
//!
//! Ningún test manda nada a la Papelera de verdad: `trash::delete` mueve el
//! archivo a `~/.Trash`, es decir FUERA del `TempDir`, y una suite no debe
//! dejar restos en la papelera de quien la ejecuta. De `d` se comprueba que
//! abre el diálogo correcto, con los nombres y pesos a la vista y con la
//! acción pendiente exacta; que la Papelera funciona de verdad se comprobó a
//! mano. Todo lo demás ocurre estrictamente dentro de un `TempDir`.

use std::fs;
use std::path::Path;

use crossbeam_channel::{Receiver, unbounded};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tempfile::TempDir;

use fm::app::{App, Flow, Modal, Mode, PendingAction, Severity};
use fm::event::AppEvent;

fn tecla(c: char) -> AppEvent {
    AppEvent::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
}
fn especial(k: KeyCode) -> AppEvent {
    AppEvent::Key(KeyEvent::new(k, KeyModifiers::NONE))
}
fn escribir(app: &mut App, texto: &str) {
    for c in texto.chars() {
        app.on_event(tecla(c));
    }
}

/// El receptor se devuelve junto a la app porque los hilos de las operaciones
/// reportan por él: `completar` lo necesita.
fn app_en(dir: &Path) -> (App, Receiver<AppEvent>) {
    let (tx, rx) = unbounded();
    let mut app = App::new(dir.to_path_buf(), false, tx).unwrap();
    // Los tests no abren aplicaciones del sistema.
    app.open_files = false;
    (app, rx)
}

/// Espera a que termine la operación en vuelo y le entrega a la app los
/// eventos que mandó su hilo, exactamente igual que hace el bucle principal
/// de `main.rs`. Sin este punto de espera, comprobar el disco justo después
/// de confirmar sería una carrera contra un hilo a medias.
fn completar(app: &mut App, rx: &Receiver<AppEvent>) {
    app.join_op();
    while let Ok(ev) = rx.try_recv() {
        app.on_event(ev);
    }
}

fn texto_del_toast(app: &App) -> String {
    app.toast.as_ref().map(|t| t.text.clone()).unwrap_or_default()
}

// --- Renombrar --------------------------------------------------------------

#[test]
fn renombrar_pide_confirmacion_antes_de_tocar_el_disco() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("viejo.txt"), b"x").unwrap();

    let (mut app, _rx) = app_en(d.path());

    app.on_event(tecla('r'));
    match &app.mode {
        Mode::Modal(Modal::Input { buffer, cursor, .. }) => {
            assert_eq!(buffer, "viejo.txt");
            assert_eq!(*cursor, 5, "el cursor va justo antes de la extensión");
        }
        _ => panic!("debería haber abierto el modal de entrada"),
    }
    assert!(d.path().join("viejo.txt").exists(), "nada se ha tocado todavía");

    // Desde donde arranca el cursor, `Backspace` se come el nombre y deja la
    // extensión puesta: para eso se coloca ahí. (El brief pedía nueve
    // borrados y reescribir «nuevo.txt» entero; con un `Backspace` que
    // respeta el cursor —lo que el propio brief pide en su regla 6— los
    // cuatro últimos no tendrían nada que borrar, así que el gesto correcto
    // son cinco y teclear solo el nombre.)
    for _ in 0..5 {
        app.on_event(especial(KeyCode::Backspace));
    }
    match &app.mode {
        Mode::Modal(Modal::Input { buffer, cursor, .. }) => {
            assert_eq!(buffer, ".txt");
            assert_eq!(*cursor, 0);
        }
        otro => panic!("{otro:?}"),
    }
    // Y pegado al margen izquierdo no se come nada hacia delante.
    app.on_event(especial(KeyCode::Backspace));
    assert!(matches!(&app.mode, Mode::Modal(Modal::Input { buffer, .. }) if buffer == ".txt"));

    escribir(&mut app, "nuevo");
    app.on_event(especial(KeyCode::Enter));

    assert!(d.path().join("nuevo.txt").exists());
    assert!(!d.path().join("viejo.txt").exists());
    assert!(matches!(app.mode, Mode::Normal));
}

#[test]
fn el_cursor_del_renombrado_respeta_los_nombres_sin_extension_y_los_ocultos() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join(".gitignore"), b"x").unwrap();
    fs::write(d.path().join("README"), b"x").unwrap();

    let (mut app, _rx) = app_en(d.path());
    // Mostrar ocultos: «.gitignore» pasa a ser el primero, pero el cursor se
    // queda anclado a README, que es donde estaba. Subimos.
    app.on_event(tecla('.'));
    app.on_event(tecla('g'));
    assert_eq!(app.selected().unwrap().name, ".gitignore");

    app.on_event(tecla('r'));
    match &app.mode {
        Mode::Modal(Modal::Input { buffer, cursor, .. }) => {
            assert_eq!(buffer, ".gitignore");
            assert_eq!(*cursor, 10, "el punto inicial de un oculto no es una extensión");
        }
        otro => panic!("debería haber abierto el modal de entrada: {otro:?}"),
    }
    app.on_event(especial(KeyCode::Esc));

    app.on_event(tecla('j'));
    assert_eq!(app.selected().unwrap().name, "README");
    app.on_event(tecla('r'));
    match &app.mode {
        Mode::Modal(Modal::Input { buffer, cursor, .. }) => {
            assert_eq!(buffer, "README");
            assert_eq!(*cursor, 6, "sin extensión, el cursor va al final");
        }
        otro => panic!("debería haber abierto el modal de entrada: {otro:?}"),
    }
}

#[test]
fn escape_cancela_el_renombrado_sin_tocar_el_disco() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (mut app, _rx) = app_en(d.path());
    app.on_event(tecla('r'));
    assert!(matches!(app.mode, Mode::Modal(Modal::Input { .. })), "el diálogo se abrió");
    escribir(&mut app, "otro");
    app.on_event(especial(KeyCode::Esc));

    assert!(matches!(app.mode, Mode::Normal));
    assert!(d.path().join("a.txt").exists(), "el archivo conserva su nombre");
    let quedan: Vec<String> = fs::read_dir(d.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(quedan, vec!["a.txt"], "y no ha aparecido ningún otro");
}

// --- Papelera ---------------------------------------------------------------

#[test]
fn escape_en_el_modal_no_ejecuta_nada() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (mut app, _rx) = app_en(d.path());

    app.on_event(tecla('d'));
    assert!(matches!(app.mode, Mode::Modal(Modal::Confirm { .. })));
    app.on_event(especial(KeyCode::Esc));

    assert!(matches!(app.mode, Mode::Normal));
    assert!(d.path().join("a.txt").exists(), "el archivo sigue ahí");
}

/// El cuerpo del diálogo es lo que el usuario lee mientras decide: tiene que
/// nombrar cada elemento y decir cuánto pesa. Y la acción pendiente tiene que
/// ser exactamente la Papelera sobre exactamente esos objetivos.
#[test]
fn la_papelera_ensena_cada_nombre_con_su_peso_y_lleva_la_accion_exacta() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"hola!").unwrap();
    fs::write(d.path().join("b.txt"), b"x").unwrap();

    let (mut app, _rx) = app_en(d.path());
    app.on_event(tecla('d'));

    match &app.mode {
        Mode::Modal(Modal::Confirm {
            title,
            body,
            action: PendingAction::Trash(items),
            severity,
        }) => {
            assert_eq!(title, "Mover a la Papelera");
            assert!(matches!(severity, Severity::Warn));
            assert_eq!(items, &vec![d.path().join("a.txt")]);
            assert!(
                body.iter().any(|l| l.contains("a.txt") && l.contains("5 B")),
                "el cuerpo dice qué se va y cuánto pesa: {body:?}"
            );
            assert!(!body.iter().any(|l| l.contains("b.txt")), "y solo eso: {body:?}");
        }
        otro => panic!("debería haber abierto la confirmación de Papelera: {otro:?}"),
    }

    // Sin ejecutarla: mandar algo a la Papelera de verdad lo dejaría en
    // `~/.Trash`, fuera del TempDir.
    app.on_event(especial(KeyCode::Esc));
    assert!(d.path().join("a.txt").exists());
    assert!(d.path().join("b.txt").exists());
}

#[test]
fn ninguna_tecla_suelta_confirma_un_dialogo() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (mut app, _rx) = app_en(d.path());
    app.on_event(tecla('d'));

    // Ni las teclas que en otros programas dicen «sí», ni las de navegar, ni
    // la de salir: solo `enter` confirma y solo `esc` cancela.
    for c in ['y', 's', 'n', 'j', 'k', 'q', ' ', 'r', 'x', 'p', 'd', 'D'] {
        assert!(matches!(app.on_event(tecla(c)), Flow::Continue), "«{c}» no debe salir");
    }
    for k in [KeyCode::Backspace, KeyCode::Tab, KeyCode::Delete, KeyCode::Left, KeyCode::Home] {
        app.on_event(especial(k));
    }

    assert!(
        matches!(app.mode, Mode::Modal(Modal::Confirm { .. })),
        "el diálogo sigue abierto esperando una respuesta de verdad"
    );
    assert!(d.path().join("a.txt").exists(), "y el disco intacto");
}

/// Una operación no se puede cancelar —eso sigue siendo cierto— pero de la
/// aplicación siempre se puede salir. Con la barra de progreso puesta, `q` y
/// Ctrl-C eran teclas muertas: si el hilo se atascaba (un volumen de red, un
/// `remove_dir_all` sobre un árbol enorme, un `trash::delete` que no
/// responde) la única salida era matar el proceso desde otra terminal.
#[test]
fn se_puede_salir_con_una_operacion_en_curso() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_en(d.path());
    app.mode = Mode::Modal(Modal::Progress {
        label: "Moviendo 3 elementos…".to_string(),
        done: 1,
        total: 3,
    });

    assert!(matches!(app.on_event(tecla('q')), Flow::Quit), "«q» tiene que sacar de la aplicación");
}

#[test]
fn ctrl_c_sale_con_una_operacion_en_curso() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_en(d.path());
    app.mode = Mode::Modal(Modal::Progress {
        label: "Moviendo 3 elementos…".to_string(),
        done: 1,
        total: 3,
    });

    let ctrl_c = AppEvent::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(matches!(app.on_event(ctrl_c), Flow::Quit), "Ctrl-C tiene que sacar de la aplicación");
}

/// Y desde cualquier otro sitio: Ctrl-C es la salida de emergencia, no un
/// atajo de la vista normal.
#[test]
fn ctrl_c_sale_desde_cualquier_modo() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();
    let ctrl_c = || AppEvent::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));

    let (mut app, _rx) = app_en(d.path());
    assert!(matches!(app.on_event(ctrl_c()), Flow::Quit), "desde la vista normal");

    let (mut app, _rx) = app_en(d.path());
    app.on_event(especial(KeyCode::Char('/')));
    assert!(matches!(app.on_event(ctrl_c()), Flow::Quit), "desde el buscador");

    let (mut app, _rx) = app_en(d.path());
    app.on_event(tecla('d')); // diálogo de la Papelera
    assert!(matches!(app.on_event(ctrl_c()), Flow::Quit), "desde un diálogo");
    assert!(d.path().join("a.txt").exists(), "salir no ejecuta la acción pendiente");
}

/// El contrapunto de `q` en la barra de progreso: en un diálogo que espera
/// una respuesta, `q` sigue sin significar nada (ya lo vigila
/// `ninguna_tecla_suelta_confirma_un_dialogo`), y `esc` sigue sin cerrar la
/// barra de progreso —cerrarla dejaría abrir una segunda operación encima—.
#[test]
fn escape_no_cierra_la_barra_de_progreso() {
    let d = TempDir::new().unwrap();
    let (mut app, _rx) = app_en(d.path());
    app.mode = Mode::Modal(Modal::Progress {
        label: "Moviendo 3 elementos…".to_string(),
        done: 1,
        total: 3,
    });

    assert!(matches!(app.on_event(especial(KeyCode::Esc)), Flow::Continue));
    assert!(
        matches!(app.mode, Mode::Modal(Modal::Progress { .. })),
        "la barra sigue puesta: no hay nada que cancelar todavía"
    );
}

// --- Cortar y pegar ---------------------------------------------------------

#[test]
fn cortar_y_pegar_mueve_a_la_carpeta_destino() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"hola").unwrap();
    fs::create_dir(d.path().join("destino")).unwrap();

    let (mut app, rx) = app_en(d.path());

    // El cursor arranca en "destino" (las carpetas van primero); bajamos a "a.txt".
    app.on_event(tecla('j'));
    assert_eq!(app.selected().unwrap().name, "a.txt");
    app.on_event(tecla('x'));
    assert_eq!(app.clipboard.as_ref().unwrap().items.len(), 1);

    app.on_event(tecla('k'));
    app.on_event(tecla('l')); // entra en "destino"
    app.on_event(tecla('p'));
    assert!(matches!(app.mode, Mode::Modal(Modal::Confirm { .. })));
    assert!(d.path().join("a.txt").exists(), "todavía no se ha movido nada");
    app.on_event(especial(KeyCode::Enter));
    completar(&mut app, &rx);

    assert_eq!(fs::read(d.path().join("destino/a.txt")).unwrap(), b"hola");
    assert!(!d.path().join("a.txt").exists());
    assert!(app.clipboard.is_none(), "el portapapeles se vacía tras pegar");
    assert!(matches!(app.mode, Mode::Normal), "sin errores no hay informe");
    assert_eq!(texto_del_toast(&app), "1 movido");
}

#[test]
fn escape_cancela_el_pegado_y_conserva_el_portapapeles() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"hola").unwrap();
    fs::create_dir(d.path().join("destino")).unwrap();

    let (mut app, _rx) = app_en(d.path());
    app.on_event(tecla('j'));
    app.on_event(tecla('x'));
    app.on_event(tecla('k'));
    app.on_event(tecla('l'));
    app.on_event(tecla('p'));
    assert!(matches!(app.mode, Mode::Modal(Modal::Confirm { .. })));
    app.on_event(especial(KeyCode::Esc));

    assert!(matches!(app.mode, Mode::Normal));
    assert!(d.path().join("a.txt").exists(), "el origen sigue en su sitio");
    assert!(!d.path().join("destino/a.txt").exists(), "y el destino sigue vacío");
    assert!(app.clipboard.is_some(), "cancelar no descarta lo cortado");
}

#[test]
fn pegar_sin_portapapeles_no_abre_ningun_dialogo() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (mut app, _rx) = app_en(d.path());
    app.on_event(tecla('p'));
    assert!(matches!(app.mode, Mode::Normal));
    assert!(!texto_del_toast(&app).is_empty(), "pero sí lo dice");
}

/// Un lote a medias tiene que decir exactamente qué mitad falló: `a.txt` se
/// mueve y `b.txt` choca con uno que ya existe en el destino.
#[test]
fn un_lote_a_medias_dice_exactamente_cual_fallo() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"aaa").unwrap();
    fs::write(d.path().join("b.txt"), b"bbb").unwrap();
    fs::create_dir(d.path().join("destino")).unwrap();
    fs::write(d.path().join("destino/b.txt"), b"ocupado").unwrap();

    let (mut app, rx) = app_en(d.path());
    app.on_event(tecla('j')); // sobre "a.txt"
    app.on_event(tecla(' '));
    app.on_event(tecla(' '));
    assert_eq!(app.marks.len(), 2);
    app.on_event(tecla('x'));
    assert!(app.marks.is_empty(), "cortar consume las marcas");

    app.on_event(tecla('g'));
    app.on_event(tecla('l')); // entra en "destino"
    app.on_event(tecla('p'));
    app.on_event(especial(KeyCode::Enter));
    completar(&mut app, &rx);

    assert_eq!(fs::read(d.path().join("destino/a.txt")).unwrap(), b"aaa");
    assert!(!d.path().join("a.txt").exists(), "la mitad que sí se pudo, se hizo");
    assert!(d.path().join("b.txt").exists(), "la que no, se queda intacta");
    assert_eq!(fs::read(d.path().join("destino/b.txt")).unwrap(), b"ocupado");

    assert_eq!(texto_del_toast(&app), "1 movido, 1 falló");
    match &app.mode {
        Mode::Modal(Modal::Report { lines, .. }) => {
            assert!(lines.iter().any(|l| l.contains("b.txt")), "nombra al que falló: {lines:?}");
            assert!(!lines.iter().any(|l| l.contains("a.txt")), "y solo a ese: {lines:?}");
        }
        otro => panic!("un lote a medias tiene que abrir el informe: {otro:?}"),
    }
    app.on_event(especial(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Normal));
}

#[test]
fn el_resumen_de_un_lote_entero_no_menciona_fallos() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"aaa").unwrap();
    fs::write(d.path().join("b.txt"), b"bbb").unwrap();
    fs::create_dir(d.path().join("destino")).unwrap();

    let (mut app, rx) = app_en(d.path());
    app.on_event(tecla('j'));
    app.on_event(tecla(' '));
    app.on_event(tecla(' '));
    app.on_event(tecla('x'));
    app.on_event(tecla('g'));
    app.on_event(tecla('l'));
    app.on_event(tecla('p'));
    app.on_event(especial(KeyCode::Enter));
    completar(&mut app, &rx);

    assert_eq!(texto_del_toast(&app), "2 movidos");
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.filtered.len(), 2, "los dos están ya en el destino recargado");
}

// --- Borrado permanente -----------------------------------------------------

#[test]
fn el_borrado_permanente_exige_escribir_el_nombre_exacto() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("importante.txt"), b"x").unwrap();

    let (mut app, rx) = app_en(d.path());

    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT)));
    match &app.mode {
        Mode::Modal(Modal::TypeToConfirm { expected, .. }) => {
            assert_eq!(expected, "importante.txt");
        }
        _ => panic!("debería pedir escribir el nombre"),
    }

    // Con el nombre incompleto, enter no hace nada.
    escribir(&mut app, "impor");
    app.on_event(especial(KeyCode::Enter));
    assert!(d.path().join("importante.txt").exists(), "no se borra sin el nombre completo");
    assert!(
        matches!(app.mode, Mode::Modal(Modal::TypeToConfirm { .. })),
        "y el diálogo sigue esperando"
    );

    escribir(&mut app, "tante.txt");
    app.on_event(especial(KeyCode::Enter));
    completar(&mut app, &rx);
    assert!(!d.path().join("importante.txt").exists());
    assert_eq!(texto_del_toast(&app), "1 borrado");
}

/// Un nombre del mismo largo pero distinto no vale: la comparación es exacta,
/// no «parecida».
#[test]
fn un_nombre_parecido_pero_distinto_no_borra_nada() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("importante.txt"), b"x").unwrap();

    let (mut app, _rx) = app_en(d.path());
    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT)));
    escribir(&mut app, "Importante.txt");
    app.on_event(especial(KeyCode::Enter));

    assert!(d.path().join("importante.txt").exists(), "una mayúscula de más y no se borra");
    assert!(matches!(app.mode, Mode::Modal(Modal::TypeToConfirm { .. })));

    // Y borrando hasta dejarlo exacto, sí.
    for _ in 0..14 {
        app.on_event(especial(KeyCode::Backspace));
    }
    match &app.mode {
        Mode::Modal(Modal::TypeToConfirm { buffer, .. }) => assert_eq!(buffer, ""),
        otro => panic!("{otro:?}"),
    }
}

#[test]
fn escape_cancela_el_borrado_permanente() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("importante.txt"), b"x").unwrap();

    let (mut app, _rx) = app_en(d.path());
    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT)));
    assert!(
        matches!(app.mode, Mode::Modal(Modal::TypeToConfirm { .. })),
        "el diálogo se abrió"
    );
    escribir(&mut app, "importante.txt"); // escrito entero y correcto
    app.on_event(especial(KeyCode::Esc));

    assert!(matches!(app.mode, Mode::Normal));
    assert!(d.path().join("importante.txt").exists(), "escapar gana al texto correcto");
}

/// La misma propiedad que ya vigila la Papelera (`la_papelera_ensena_cada_
/// nombre_con_su_peso...`), pero para el borrado permanente: es la acción
/// más destructiva de la aplicación, y con varios marcados el diálogo tenía
/// hasta ahora un hueco de seguridad real —pedía escribir «borrar» sin decir
/// jamás qué se iba a destruir—. Cuando `D` se dispara sobre varios
/// marcados, el diálogo tiene que nombrar cada uno con su peso, igual que ya
/// hace la Papelera.
#[test]
fn el_borrado_permanente_de_varios_nombra_cada_elemento_con_su_peso() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"hola!").unwrap();
    fs::write(d.path().join("b.txt"), b"x").unwrap();

    let (mut app, _rx) = app_en(d.path());
    app.on_event(tecla(' '));
    app.on_event(tecla(' '));
    assert_eq!(app.marks.len(), 2);

    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT)));
    match &app.mode {
        Mode::Modal(Modal::TypeToConfirm { body, .. }) => {
            assert!(
                body.iter().any(|l| l.contains("a.txt") && l.contains("5 B")),
                "nombra el primero y su peso: {body:?}"
            );
            assert!(
                body.iter().any(|l| l.contains("b.txt") && l.contains("1 B")),
                "nombra el segundo y su peso: {body:?}"
            );
        }
        otro => panic!("debería abrir el borrado permanente con la lista a la vista: {otro:?}"),
    }

    // Sin ejecutarlo: nada de borrar de verdad solo para comprobar el diálogo.
    app.on_event(especial(KeyCode::Esc));
    assert!(d.path().join("a.txt").exists());
    assert!(d.path().join("b.txt").exists());
}

/// Con más elementos de los que caben en el diálogo, la lista se corta y lo
/// dice: nunca en silencio, igual que exige el brief de la tarea 15.
#[test]
fn el_borrado_permanente_de_muchos_corta_la_lista_y_avisa_cuantos_faltan() {
    let d = TempDir::new().unwrap();
    for i in 0..20 {
        fs::write(d.path().join(format!("f{i:02}.txt")), b"x").unwrap();
    }

    let (mut app, _rx) = app_en(d.path());
    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL)));
    assert_eq!(app.marks.len(), 20, "los veinte quedan marcados");

    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT)));
    match &app.mode {
        Mode::Modal(Modal::TypeToConfirm { body, .. }) => {
            assert!(
                body.len() < 20,
                "la lista se corta: {} líneas para 20 elementos",
                body.len()
            );
            assert!(
                body.last().is_some_and(|l| l.contains("más")),
                "y dice cuántos quedan fuera: {body:?}"
            );
        }
        otro => panic!("debería abrir el borrado permanente: {otro:?}"),
    }

    app.on_event(especial(KeyCode::Esc));
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 20, "esc no ha tocado nada");
}

#[test]
fn borrar_varios_a_la_vez_exige_escribir_la_palabra_borrar() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"a").unwrap();
    fs::write(d.path().join("b.txt"), b"b").unwrap();

    let (mut app, rx) = app_en(d.path());
    app.on_event(tecla(' '));
    app.on_event(tecla(' '));
    assert_eq!(app.marks.len(), 2);

    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT)));
    match &app.mode {
        Mode::Modal(Modal::TypeToConfirm { expected, title, .. }) => {
            assert_eq!(expected, "borrar");
            assert!(title.contains('2'), "el título dice cuántos son: {title}");
        }
        otro => panic!("debería pedir escribir la palabra: {otro:?}"),
    }

    escribir(&mut app, "borra");
    app.on_event(especial(KeyCode::Enter));
    assert!(d.path().join("a.txt").exists(), "«borra» no es «borrar»");
    assert!(d.path().join("b.txt").exists());

    escribir(&mut app, "r");
    app.on_event(especial(KeyCode::Enter));
    completar(&mut app, &rx);
    assert!(!d.path().join("a.txt").exists());
    assert!(!d.path().join("b.txt").exists());
    assert_eq!(texto_del_toast(&app), "2 borrados");
}
