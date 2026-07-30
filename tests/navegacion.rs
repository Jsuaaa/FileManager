use std::fs;
use std::path::PathBuf;

use crossbeam_channel::unbounded;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tempfile::TempDir;

// El binario se llama `fm`; para poder testearlo hay que exponerlo como lib.
use fm::app::{App, Flow};
use fm::event::AppEvent;
use fm::fs::listing::SortKey;
use fm::fs::sizer::SizeState;

fn tecla(c: char) -> AppEvent {
    AppEvent::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
}

// La firma es la del brief tal cual; clippy preferiría `&Path`, pero cambiarla
// reescribiría el test dado. Mismo criterio que el `allow` de `fs::sizer`.
#[allow(clippy::ptr_arg)]
fn app_en(dir: &PathBuf) -> App {
    let (tx, _rx) = unbounded();
    let mut app = App::new(dir.clone(), false, tx).unwrap();
    // Los tests no abren aplicaciones del sistema: entrar sobre un archivo
    // lanzaría una ventana en el escritorio de quien ejecuta la suite.
    app.open_files = false;
    app
}

fn arbol() -> TempDir {
    let d = TempDir::new().unwrap();
    fs::create_dir(d.path().join("alfa")).unwrap();
    fs::create_dir(d.path().join("beta")).unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();
    fs::write(d.path().join(".oculto"), b"x").unwrap();
    d
}

#[test]
fn el_cursor_no_se_sale_por_los_extremos() {
    let d = arbol();
    let mut app = app_en(&d.path().to_path_buf());
    assert_eq!(app.cursor, 0);
    app.on_event(tecla('k'));
    assert_eq!(app.cursor, 0, "arriba en la primera fila no hace nada");
    for _ in 0..50 {
        app.on_event(tecla('j'));
    }
    assert_eq!(app.cursor, app.filtered.len() - 1);
}

#[test]
fn entrar_y_salir_de_una_carpeta_devuelve_el_cursor_a_su_sitio() {
    let d = arbol();
    let mut app = app_en(&d.path().to_path_buf());
    app.on_event(tecla('j')); // sobre "beta"
    let nombre = app.selected().unwrap().name.clone();
    assert_eq!(nombre, "beta");

    app.on_event(tecla('l'));
    assert_eq!(app.cwd, d.path().join("beta"));

    app.on_event(tecla('h'));
    assert_eq!(app.cwd, d.path());
    assert_eq!(app.selected().unwrap().name, "beta", "vuelve sobre la carpeta de la que salió");
}

#[test]
fn el_punto_alterna_los_ocultos() {
    let d = arbol();
    let mut app = app_en(&d.path().to_path_buf());
    let sin = app.entries.len();
    app.on_event(tecla('.'));
    assert_eq!(app.entries.len(), sin + 1);
    app.on_event(tecla('.'));
    assert_eq!(app.entries.len(), sin);
}

#[test]
fn marcar_y_limpiar_afecta_a_los_objetivos_de_las_operaciones() {
    let d = arbol();
    let mut app = app_en(&d.path().to_path_buf());
    assert_eq!(app.targets().len(), 1, "sin marcas, el objetivo es el del cursor");

    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE)));
    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE)));
    assert_eq!(app.marks.len(), 2);
    assert_eq!(app.targets().len(), 2);

    // Tras dos espacios el cursor bajó hasta "a.txt", que es un archivo: subimos
    // para que la `l` de abajo entre en una carpeta y no abra un archivo.
    app.on_event(tecla('k'));
    assert!(app.selected().unwrap().is_dir(), "la `l` tiene que caer sobre una carpeta");

    app.on_event(tecla('l'));
    assert!(app.marks.is_empty(), "las marcas se limpian al cambiar de carpeta");
}

// La otra mitad de la frontera que vigila el test de arriba: limpiar marcas es
// cosa exclusiva de `goto()`, así que abrir un archivo no las toca.
#[test]
fn abrir_un_archivo_no_limpia_las_marcas_ni_cambia_de_carpeta() {
    let d = arbol();
    // `app_en` deja `open_files` en false: esto no lanza ninguna aplicación.
    let mut app = app_en(&d.path().to_path_buf());

    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE)));
    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE)));
    assert_eq!(app.marks.len(), 2);
    assert!(!app.selected().unwrap().is_dir(), "el cursor quedó sobre a.txt");

    let cwd_antes = app.cwd.clone();
    app.on_event(tecla('l'));

    assert_eq!(app.marks.len(), 2, "abrir un archivo NO limpia las marcas");
    assert_eq!(app.cwd, cwd_antes, "ni cambia de directorio");
}

// Añadido sobre los cinco del brief: el anclaje del cursor al reordenar es el
// punto de diseño con más peso de la tarea y ninguno de los otros lo toca.
#[test]
fn el_cursor_se_ancla_al_path_cuando_la_lista_se_reordena_por_peso() {
    let d = TempDir::new().unwrap();
    // Los pesos reales coinciden con los que se siembran abajo, así que da
    // igual si los workers llegan antes o después: el resultado es el mismo.
    for (nombre, bytes) in [("aaa", 3000usize), ("bbb", 10), ("ccc", 1000)] {
        fs::create_dir(d.path().join(nombre)).unwrap();
        fs::write(d.path().join(nombre).join("x.bin"), vec![0u8; bytes]).unwrap();
    }
    let mut app = app_en(&d.path().to_path_buf());
    for (nombre, bytes) in [("aaa", 3000u64), ("bbb", 10), ("ccc", 1000)] {
        app.sizes
            .set(&d.path().join(nombre), SizeState::Done { bytes, approx: false });
    }

    app.on_event(tecla('j'));
    assert_eq!(app.selected().unwrap().name, "bbb", "segundo por nombre");
    assert_eq!(app.cursor, 1);

    app.on_event(tecla('s')); // nombre → peso
    assert_eq!(app.opts.sort, SortKey::Size);

    let orden: Vec<&str> = app.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(orden, vec!["aaa", "ccc", "bbb"], "la lista sí se reordena");
    assert_eq!(app.cursor, 2, "el índice del cursor sigue a su elemento");
    assert_eq!(
        app.selected().unwrap().name,
        "bbb",
        "la lista se reorganiza bajo el cursor, no al revés"
    );
}

/// La otra mitad del anclaje: releer la carpeta —`R`, `.`, o volver a entrar
/// en ella— no puede perder la ordenación por peso. `listing::read_dir`
/// ordena sin saber de pesos (le pasa `|_| None`), así que releer dejaba el
/// listado en orden alfabético aunque los pesos ya estuvieran en caché; y
/// como `SizeService::request` se salta lo ya calculado, tampoco llegaba
/// ningún `AppEvent::Size` que disparase un reordenado que lo arreglara.
#[test]
fn releer_la_carpeta_no_pierde_la_ordenacion_por_peso() {
    let d = TempDir::new().unwrap();
    // Igual que arriba: los pesos reales coinciden con los sembrados, así que
    // da lo mismo si los workers llegan antes o después.
    for (nombre, bytes) in [("aaa", 3000usize), ("bbb", 10), ("ccc", 1000)] {
        fs::create_dir(d.path().join(nombre)).unwrap();
        fs::write(d.path().join(nombre).join("x.bin"), vec![0u8; bytes]).unwrap();
    }
    let mut app = app_en(&d.path().to_path_buf());
    for (nombre, bytes) in [("aaa", 3000u64), ("bbb", 10), ("ccc", 1000)] {
        app.sizes
            .set(&d.path().join(nombre), SizeState::Done { bytes, approx: false });
    }

    app.on_event(tecla('s')); // nombre → peso
    let orden: Vec<&str> = app.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(orden, vec!["aaa", "ccc", "bbb"], "punto de partida: ordenado por peso");

    app.on_event(tecla('j')); // el cursor sobre "ccc"
    assert_eq!(app.selected().unwrap().name, "ccc");

    app.on_event(tecla('R')); // releer
    let orden: Vec<&str> = app.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(orden, vec!["aaa", "ccc", "bbb"], "releer no puede perder el orden por peso");
    assert_eq!(app.selected().unwrap().name, "ccc", "y el cursor sigue anclado a su elemento");

    app.on_event(tecla('.')); // alternar ocultos: otra relectura
    let orden: Vec<&str> = app.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(orden, vec!["aaa", "ccc", "bbb"], "alternar ocultos tampoco");
    assert_eq!(app.selected().unwrap().name, "ccc");
}

/// Volver a entrar en una carpeta ya escaneada es el tercer camino a
/// `reload()`, y el que no pasa por ninguna invalidación de la caché.
#[test]
fn volver_a_entrar_en_una_carpeta_ya_escaneada_conserva_el_orden_por_peso() {
    let d = TempDir::new().unwrap();
    fs::create_dir(d.path().join("madre")).unwrap();
    for (nombre, bytes) in [("aaa", 3000usize), ("bbb", 10), ("ccc", 1000)] {
        fs::create_dir(d.path().join("madre").join(nombre)).unwrap();
        fs::write(d.path().join("madre").join(nombre).join("x.bin"), vec![0u8; bytes]).unwrap();
    }
    let mut app = app_en(&d.path().join("madre"));
    for (nombre, bytes) in [("aaa", 3000u64), ("bbb", 10), ("ccc", 1000)] {
        app.sizes
            .set(&d.path().join("madre").join(nombre), SizeState::Done { bytes, approx: false });
    }
    app.on_event(tecla('s')); // nombre → peso

    app.on_event(tecla('h')); // sube a la madre
    app.on_event(tecla('l')); // y vuelve a entrar

    assert_eq!(app.cwd, d.path().join("madre"));
    let orden: Vec<&str> = app.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(orden, vec!["aaa", "ccc", "bbb"], "el orden por peso sobrevive a la vuelta");
}

// --- Spec §11: los dos casos en que el disco cambia bajo los pies ----------

/// «Un `cwd` que deja de existir mientras la aplicación corre provoca un
/// ascenso automático al primer ancestro que sí exista» (spec §11). Sin él, la
/// carpeta borrada desde fuera dejaba una columna vacía, sin mensaje y sin más
/// salida que `h`.
#[test]
fn un_cwd_que_desaparece_sube_al_primer_ancestro_que_exista() {
    let d = TempDir::new().unwrap();
    let hondo = d.path().join("uno/dos/tres");
    fs::create_dir_all(&hondo).unwrap();
    let mut app = app_en(&hondo);
    assert_eq!(app.cwd, hondo, "precondición: se arranca dentro");

    // Se lo llevan por delante desde fuera, con la aplicación abierta: se van
    // «tres» y «dos», así que el primer ancestro vivo es «uno».
    fs::remove_dir_all(d.path().join("uno/dos")).unwrap();
    app.on_event(tecla('R'));

    assert_eq!(app.cwd, d.path().join("uno"), "sube al primer ancestro que sigue existiendo");
    assert!(app.listing_error.is_none(), "y lo que se lee allí se lee bien");
    let aviso = app.toast.as_ref().map(|t| t.text.clone()).unwrap_or_default();
    assert!(aviso.contains("no longer exists"), "y el ascenso se explica: «{aviso}»");
}

/// La otra mitad de §11: «Directorios ilegibles durante la navegación
/// muestran un panel con el motivo, no un panic». Entrar en una carpeta sin
/// permiso de lectura se veía exactamente igual que entrar en una vacía.
#[test]
fn una_carpeta_ilegible_dice_por_que_no_se_ve_nada() {
    use std::os::unix::fs::PermissionsExt;

    let d = TempDir::new().unwrap();
    let secreta = d.path().join("secreta");
    fs::create_dir(&secreta).unwrap();
    fs::write(secreta.join("dentro.txt"), b"x").unwrap();
    fs::set_permissions(&secreta, fs::Permissions::from_mode(0o000)).unwrap();

    // Como root no hay permiso que denegar y no habría nada que ejercer. Se
    // dice en voz alta: un test que se salta en silencio se lee como
    // cobertura sin serlo.
    if fs::read_dir(&secreta).is_ok() {
        fs::set_permissions(&secreta, fs::Permissions::from_mode(0o755)).unwrap();
        eprintln!(
            "saltando una_carpeta_ilegible_dice_por_que_no_se_ve_nada: {:?} se \
             deja leer con permisos 000, así que esto corre como root y no hay \
             lectura que denegar",
            secreta
        );
        return;
    }

    let mut app = app_en(&d.path().to_path_buf());
    app.on_event(tecla('l')); // entra en «secreta»
    let (cwd, entradas, motivo) = (app.cwd.clone(), app.entries.len(), app.listing_error.clone());
    // Devolver los permisos ANTES de que el `TempDir` se borre: sin ellos no
    // se puede, y el árbol se quedaría en disco.
    fs::set_permissions(&secreta, fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(cwd, secreta, "se entra igual: no se deja leer, pero existe");
    assert_eq!(entradas, 0, "y no hay nada que listar");
    assert_eq!(
        motivo.as_deref(),
        Some("permission denied"),
        "una carpeta ilegible no puede parecer una carpeta vacía"
    );
}

#[test]
fn q_sale_y_las_demas_teclas_no() {
    let d = arbol();
    let mut app = app_en(&d.path().to_path_buf());
    assert!(matches!(app.on_event(tecla('j')), Flow::Continue));
    assert!(matches!(app.on_event(tecla('q')), Flow::Quit));
}
