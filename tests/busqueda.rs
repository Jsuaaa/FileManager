//! Tarea 13 — «Cablear la búsqueda».
//!
//! Una sola tecla, `/`; lo que se escribe decide el alcance, porque el
//! prefijo `*` la vuelve recursiva. Los cuatro primeros tests son los del
//! brief; los siguientes vigilan las dos propiedades que de verdad importan:
//! que el subárbol se recorra **una sola vez** por sesión de búsqueda, y que
//! `Esc` cancele de verdad y devuelva la columna central como estaba.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, unbounded};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tempfile::TempDir;

use fm::app::{App, Mode, SearchResults};
use fm::event::AppEvent;
use fm::fs::search::Query;
use fm::ui::preview::Preview;

fn tecla(c: char) -> AppEvent {
    AppEvent::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
}
fn especial(k: KeyCode) -> AppEvent {
    AppEvent::Key(KeyEvent::new(k, KeyModifiers::NONE))
}

fn arbol() -> TempDir {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("Cargo.toml"), b"x").unwrap();
    fs::write(d.path().join("README.md"), b"x").unwrap();
    fs::create_dir_all(d.path().join("sub")).unwrap();
    fs::write(d.path().join("sub/carga.rs"), b"x").unwrap();
    d
}

#[test]
fn la_barra_filtra_la_carpeta_actual_al_vuelo() {
    let d = arbol();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    let antes = app.filtered.len();

    app.on_event(especial(KeyCode::Char('/')));
    assert!(matches!(app.mode, Mode::Search { .. }));
    for c in "carg".chars() {
        app.on_event(tecla(c));
    }
    assert!(app.filtered.len() < antes);
    assert_eq!(app.entries[app.filtered[0]].name, "Cargo.toml");
}

#[test]
fn escape_cancela_y_restaura_el_listado_completo() {
    let d = arbol();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    let antes = app.filtered.len();

    app.on_event(especial(KeyCode::Char('/')));
    for c in "carg".chars() {
        app.on_event(tecla(c));
    }
    app.on_event(especial(KeyCode::Esc));

    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.filtered.len(), antes);
}

#[test]
fn el_asterisco_inicial_activa_el_modo_recursivo() {
    let d = arbol();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(especial(KeyCode::Char('/')));
    app.on_event(tecla('*'));
    app.on_event(tecla('c'));

    match &app.mode {
        Mode::Search { query, .. } => {
            assert!(query.is_recursive());
            assert_eq!(query.pattern(), "c");
        }
        _ => panic!("debería seguir en modo búsqueda"),
    }
    assert!(app.search.is_some(), "hay un recorrido recursivo en marcha");
}

#[test]
fn enter_acepta_el_filtro_y_deja_la_consulta_para_n() {
    let d = arbol();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(especial(KeyCode::Char('/')));
    for c in "carg".chars() {
        app.on_event(tecla(c));
    }
    app.on_event(especial(KeyCode::Enter));

    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.last_query.as_deref(), Some("carg"));
    assert_eq!(app.selected().unwrap().name, "Cargo.toml");
}

// ---------------------------------------------------------------------------
// Más allá del brief: las propiedades que se rompen en silencio.
// ---------------------------------------------------------------------------

/// Entrega a la aplicación todo lo que llegue por el canal hasta que el
/// recorrido recursivo se dé por terminado.
fn drenar_hasta_el_final(app: &mut App, rx: &Receiver<AppEvent>) {
    loop {
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(AppEvent::SearchBatch { paths, done, truncated }) => {
                app.on_event(AppEvent::SearchBatch { paths, done, truncated });
                if done {
                    return;
                }
            }
            // Los pesos de las carpetas visibles viajan por el mismo canal.
            Ok(otro) => {
                app.on_event(otro);
            }
            Err(_) => panic!("el recorrido recursivo no terminó"),
        }
    }
}

/// Espera hasta `margen` a que asome un lote de búsqueda por el canal,
/// descartando por el camino los pesos de las carpetas. Todo recorrido emite
/// al menos un lote —el último lo manda su recolector aunque venga vacío—, así
/// que un `false` aquí significa que nadie ha vuelto a recorrer el disco.
fn llega_algun_lote(rx: &Receiver<AppEvent>, margen: Duration) -> bool {
    let fin = Instant::now() + margen;
    loop {
        let restante = fin.saturating_duration_since(Instant::now());
        if restante.is_zero() {
            return false;
        }
        match rx.recv_timeout(restante) {
            Ok(AppEvent::SearchBatch { .. }) => return true,
            Ok(_) => continue,
            Err(_) => return false,
        }
    }
}

fn recogidas(app: &App) -> Vec<PathBuf> {
    match &app.mode {
        Mode::Search { results, .. } => results.paths.clone(),
        _ => panic!("no está en modo búsqueda"),
    }
}

fn resultados(app: &App) -> Vec<PathBuf> {
    match &app.mode {
        Mode::Search { results, .. } => results.ranked.clone(),
        _ => panic!("no está en modo búsqueda"),
    }
}

fn texto(t: &Terminal<TestBackend>) -> String {
    let buf = t.backend().buffer();
    let area = buf.area();
    (0..area.height)
        .map(|y| (0..area.width).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// La propiedad que sostiene toda la búsqueda recursiva: el disco se recorre
/// **una vez** por sesión. Seguir escribiendo re-puntúa en memoria lo ya
/// recogido; si no fuera así, cada tecla relanzaría un recorrido sobre una
/// carpeta que puede tener cien mil archivos.
#[test]
fn el_subarbol_se_recorre_una_sola_vez_por_sesion_de_busqueda() {
    let d = arbol();
    let (tx, rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(especial(KeyCode::Char('/')));
    app.on_event(tecla('*'));
    drenar_hasta_el_final(&mut app, &rx);

    let antes = recogidas(&app);
    assert!(
        antes.iter().any(|p| p.ends_with("sub/carga.rs")),
        "el recorrido baja a las subcarpetas: {antes:?}"
    );

    // A partir de aquí, cada tecla solo debería re-puntuar en memoria.
    for c in "carg".chars() {
        app.on_event(tecla(c));
    }
    // Medio segundo es margen de sobra para que un recorrido relanzado sobre
    // estas cuatro rutas hubiera dejado su lote en el canal.
    assert!(
        !llega_algun_lote(&rx, Duration::from_millis(500)),
        "escribir no puede relanzar el recorrido del disco"
    );
    let despues = recogidas(&app);
    assert_eq!(despues, antes, "lo recogido no cambia: no se ha vuelto a recorrer nada");
    let unicas: HashSet<&PathBuf> = despues.iter().collect();
    assert_eq!(unicas.len(), despues.len(), "sin rutas duplicadas: hubo un solo recorrido");

    // Y el refiltrado en memoria sí afina de verdad.
    let ranked = resultados(&app);
    assert!(ranked.iter().any(|p| p.ends_with("Cargo.toml")), "{ranked:?}");
    assert!(ranked.iter().any(|p| p.ends_with("sub/carga.rs")), "{ranked:?}");
    assert!(!ranked.iter().any(|p| p.ends_with("README.md")), "{ranked:?}");
}

/// La otra mitad: un recorrido abandonado no puede quedarse girando el disco
/// —soltar el `RecursiveSearch` pone su bandera de cancelación—, y la columna
/// central tiene que volver exactamente a como estaba.
#[test]
fn escape_cancela_el_recorrido_y_devuelve_la_columna_como_estaba() {
    let d = arbol();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(tecla('j')); // el cursor no está en la primera fila
    let filtrado_antes = app.filtered.clone();
    let cursor_antes = app.cursor;
    let seleccionado = app.selected().unwrap().name.clone();

    app.on_event(especial(KeyCode::Char('/')));
    for c in "*carg".chars() {
        app.on_event(tecla(c));
    }
    assert!(app.search.is_some(), "el recorrido está en marcha");

    app.on_event(especial(KeyCode::Esc));

    assert!(matches!(app.mode, Mode::Normal));
    assert!(app.search.is_none(), "no queda ningún recorrido vivo tras cancelar");
    assert_eq!(app.filtered, filtrado_antes, "el listado vuelve tal cual estaba");
    assert_eq!(app.cursor, cursor_antes, "y el cursor con él");
    assert_eq!(app.selected().unwrap().name, seleccionado);

    // Un lote rezagado del recorrido que ya se canceló no toca nada.
    app.on_event(AppEvent::SearchBatch {
        paths: vec![d.path().join("sub")],
        done: true,
        truncated: false,
    });
    assert_eq!(app.filtered, filtrado_antes);
    assert!(matches!(app.mode, Mode::Normal));
}

#[test]
fn enter_sobre_un_resultado_recursivo_navega_a_su_carpeta() {
    let d = arbol();
    let (tx, rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.open_files = false;

    app.on_event(especial(KeyCode::Char('/')));
    for c in "*carga".chars() {
        app.on_event(tecla(c));
    }
    drenar_hasta_el_final(&mut app, &rx);
    assert_eq!(resultados(&app).len(), 1, "solo sub/carga.rs coincide con «carga»");

    app.on_event(especial(KeyCode::Enter));

    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.cwd, d.path().join("sub"), "navega a la carpeta que contiene el resultado");
    assert_eq!(app.selected().unwrap().name, "carga.rs", "con el cursor puesto encima");
    assert!(app.search.is_none(), "aceptar también apaga el recorrido");
}

/// Escribiendo se afina y con las flechas se elige: sin ellas, `Enter` solo
/// podría abrir el primer resultado de la lista.
#[test]
fn las_flechas_eligen_entre_los_resultados_recursivos() {
    let d = arbol();
    let (tx, rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.open_files = false;

    app.on_event(especial(KeyCode::Char('/')));
    for c in "*carg".chars() {
        app.on_event(tecla(c));
    }
    drenar_hasta_el_final(&mut app, &rx);
    let ranked = resultados(&app);
    assert_eq!(ranked.len(), 2, "Cargo.toml y sub/carga.rs");
    let segundo = ranked[1].clone();

    app.on_event(especial(KeyCode::Down));

    // Lo elegido es también lo que se ve resaltado en la columna.
    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    assert_eq!(app.list_state.selected(), Some(1), "el resalte sigue al cursor de resultados");

    app.on_event(especial(KeyCode::Enter));
    assert_eq!(app.cwd, segundo.parent().unwrap(), "enter abre el resultado elegido, no el primero");
    assert_eq!(
        app.selected().unwrap().path,
        segundo,
        "y el cursor queda sobre él"
    );
}

/// Limitación conocida cerrada en la tarea 15: la vista previa vivía de
/// `App::selected()`, que lee `filtered`/`cursor` —el listado normal—, y una
/// búsqueda recursiva mantiene su propio cursor aparte sobre `results.ranked`.
/// El resultado era una vista previa congelada en lo que hubiera antes de
/// abrir el buscador, que ni aparecía al llegar el primer resultado ni se
/// movía con las flechas.
#[test]
fn la_vista_previa_sigue_a_la_seleccion_en_resultados_recursivos() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("target-a.txt"), b"contenido-A-unico").unwrap();
    fs::create_dir_all(d.path().join("sub")).unwrap();
    fs::write(d.path().join("sub/target-b.txt"), b"contenido-B-unico").unwrap();

    let (tx, rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.open_files = false;

    app.on_event(especial(KeyCode::Char('/')));
    for c in "*target".chars() {
        app.on_event(tecla(c));
    }
    drenar_hasta_el_final(&mut app, &rx);
    let ranked = resultados(&app);
    assert_eq!(ranked.len(), 2, "los dos target-*.txt deberían coincidir: {ranked:?}");
    let contenido = |p: &PathBuf| fs::read_to_string(p).unwrap();

    // Sin tocar más teclas: en cuanto se asienta el debounce, la vista previa
    // ya tiene que mostrar el primer resultado, no quedarse congelada en lo
    // que hubiera antes de abrir el buscador.
    thread::sleep(Duration::from_millis(200));
    app.on_event(AppEvent::Tick);
    match &app.preview {
        Preview::Text(v) => assert!(
            v.iter().any(|l| l.contains(&contenido(&ranked[0]))),
            "la vista previa debería mostrar ya el primer resultado ({:?}): {v:?}",
            ranked[0]
        ),
        otro => panic!("se esperaba el texto del primer resultado: {otro:?}"),
    }

    // Bajar al segundo resultado tiene que cambiar la vista previa con él.
    app.on_event(especial(KeyCode::Down));
    thread::sleep(Duration::from_millis(200));
    app.on_event(AppEvent::Tick);
    match &app.preview {
        Preview::Text(v) => assert!(
            v.iter().any(|l| l.contains(&contenido(&ranked[1]))),
            "la vista previa debería haber seguido al cursor hasta el segundo resultado ({:?}): {v:?}",
            ranked[1]
        ),
        otro => panic!("se esperaba el texto del segundo resultado: {otro:?}"),
    }
}

#[test]
fn n_y_n_mayuscula_recorren_las_coincidencias_sin_reabrir_el_buscador() {
    let d = TempDir::new().unwrap();
    for n in ["nota-1.txt", "nota-2.txt", "nota-3.txt", "otro.md"] {
        fs::write(d.path().join(n), b"x").unwrap();
    }
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(especial(KeyCode::Char('/')));
    for c in "nota".chars() {
        app.on_event(tecla(c));
    }
    app.on_event(especial(KeyCode::Enter));
    assert_eq!(app.filtered.len(), 3, "el filtro se conserva tras aceptar");

    let primera = app.selected().unwrap().name.clone();
    let mut vistas = vec![primera.clone()];
    for _ in 0..2 {
        app.on_event(tecla('n'));
        assert!(matches!(app.mode, Mode::Normal), "«n» no reabre el buscador");
        vistas.push(app.selected().unwrap().name.clone());
    }
    let distintas: HashSet<&String> = vistas.iter().collect();
    assert_eq!(distintas.len(), 3, "«n» visita las tres coincidencias: {vistas:?}");

    app.on_event(tecla('n'));
    assert_eq!(app.selected().unwrap().name, primera, "«n» da la vuelta al llegar al final");
    app.on_event(tecla('N'));
    assert_eq!(app.selected().unwrap().name, vistas[2], "«N» va hacia atrás");
}

/// El filtro aceptado dura hasta cambiar de carpeta, y eso incluye
/// sobrevivir a un reordenado: `s` reordena, pero también lo hace por su
/// cuenta cualquier peso que llegue tarde con la ordenación por tamaño
/// puesta, y perder el filtro sin haber tocado una tecla sería inexplicable.
#[test]
fn reordenar_no_se_lleva_por_delante_el_filtro_aceptado() {
    let d = TempDir::new().unwrap();
    for (n, bytes) in [("nota-1.txt", 1usize), ("nota-2.txt", 100), ("nota-3.txt", 10)] {
        fs::write(d.path().join(n), vec![b'x'; bytes]).unwrap();
    }
    fs::write(d.path().join("otro.md"), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.on_event(especial(KeyCode::Char('/')));
    for c in "nota".chars() {
        app.on_event(tecla(c));
    }
    app.on_event(especial(KeyCode::Enter));
    let bajo_el_cursor = app.selected().unwrap().name.clone();

    app.on_event(tecla('s')); // nombre → peso

    let visibles: Vec<&str> =
        app.filtered.iter().map(|i| app.entries[*i].name.as_str()).collect();
    assert_eq!(
        visibles,
        vec!["nota-2.txt", "nota-3.txt", "nota-1.txt"],
        "el filtro sigue puesto y se reordena con el criterio nuevo"
    );
    assert_eq!(app.selected().unwrap().name, bajo_el_cursor, "y el cursor sigue a su elemento");
}

#[test]
fn cambiar_de_carpeta_olvida_la_consulta() {
    let d = arbol();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.open_files = false;

    app.on_event(especial(KeyCode::Char('/')));
    for c in "carg".chars() {
        app.on_event(tecla(c));
    }
    app.on_event(especial(KeyCode::Enter));
    assert!(app.last_query.is_some());

    app.on_event(tecla('h')); // sube a la carpeta padre
    assert!(app.last_query.is_none(), "la consulta se olvida al cambiar de carpeta");
    assert_eq!(app.filtered.len(), app.entries.len(), "y con ella el filtro");
}

// ---------------------------------------------------------------------------
// Lo que se ve mientras se busca.
// ---------------------------------------------------------------------------

#[test]
fn el_buscador_ensena_lo_que_se_esta_escribiendo() {
    let d = arbol();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(especial(KeyCode::Char('/')));
    for c in "carg".chars() {
        app.on_event(tecla(c));
    }

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    let out = texto(&t);
    assert!(out.contains("/carg"), "la línea de entrada muestra la consulta:\n{out}");
    // La pista entera y no solo «esc cancel»: el fragmento suelto también
    // encajaba dentro del «esc cancelar» de antes, y un test que pasa igual
    // con el texto viejo no comprueba nada.
    assert!(out.contains("enter accept · esc cancel"), "y los atajos del modo búsqueda:\n{out}");
}

#[test]
fn en_recursivo_la_columna_central_lista_los_resultados_con_su_conteo() {
    let d = arbol();
    let (tx, rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(especial(KeyCode::Char('/')));
    for c in "*carg".chars() {
        app.on_event(tecla(c));
    }
    drenar_hasta_el_final(&mut app, &rx);

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    let out = texto(&t);
    assert!(
        out.contains("sub/carga.rs"),
        "la columna central lista los resultados del subárbol:\n{out}"
    );
    assert!(out.contains("2 results"), "la cabecera dice cuántos hay:\n{out}");
    assert!(!out.contains("README.md"), "lo que no coincide no se lista:\n{out}");
}

/// La columna de resultados es un dibujo nuevo, con su propia aritmética de
/// anchos: le toca el mismo listón que a las tres columnas normales.
#[test]
fn ningun_ancho_de_terminal_desborda_una_fila_mientras_se_busca() {
    let d = arbol();
    let (tx, rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(especial(KeyCode::Char('/')));
    for c in "*carg".chars() {
        app.on_event(tecla(c));
    }
    drenar_hasta_el_final(&mut app, &rx);

    for ancho in [1u16, 3, 8, 15, 22, 33, 60, 100] {
        let mut t = Terminal::new(TestBackend::new(ancho, 8)).unwrap();
        t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
        for l in texto(&t).lines() {
            assert_eq!(l.chars().count(), ancho as usize, "ancho={ancho}: una fila desbordó");
        }
    }
}

/// Cada lote que llegaba re-puntuaba el vector acumulado **entero** en el
/// hilo del bucle de eventos: unos 98 lotes en un recorrido de 200 000 rutas,
/// y cada pasada aloja una `String` y calcula una puntuación difusa por ruta.
/// Eso son ~10 millones de puntuaciones bloqueando la interfaz, y se gastaba
/// en el ranker justo la fluidez que el recorrido en segundo plano compra.
/// Ahora un lote solo marca la re-puntuación como pendiente y la resuelve el
/// `Tick`, igual que la vista previa; el último lote sí la hace en el acto,
/// porque es el que el usuario está esperando.
#[test]
fn los_lotes_intermedios_no_repuntuan_en_el_acto() {
    let d = arbol();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    // Modo recursivo sin lanzar ningún recorrido: los lotes los pone el test.
    app.mode = Mode::Search {
        query: Query::new("*carg"),
        results: SearchResults::default(),
        cursor: 0,
    };

    app.on_event(AppEvent::SearchBatch {
        paths: vec![d.path().join("Cargo.toml")],
        done: false,
        truncated: false,
    });
    assert!(
        resultados(&app).is_empty(),
        "un lote intermedio no puede repuntuar las rutas acumuladas en el acto"
    );
    assert_eq!(recogidas(&app).len(), 1, "pero sí se queda con lo que trae");

    app.on_event(AppEvent::Tick);
    assert_eq!(resultados(&app).len(), 1, "el tick resuelve la re-puntuación pendiente");

    // Y el último lote no espera a ningún tick: es el resultado final.
    app.on_event(AppEvent::SearchBatch {
        paths: vec![d.path().join("sub/carga.rs")],
        done: true,
        truncated: false,
    });
    assert_eq!(resultados(&app).len(), 2, "el lote final se puntúa en el acto");
}

/// Escribir es otra cosa: es una consulta nueva que el usuario está mirando,
/// así que esa sí se puntúa en el acto. Lo que se frena es el goteo de lotes
/// del recorrido, que no lo pide nadie.
#[test]
fn escribir_repuntua_en_el_acto() {
    let d = arbol();
    let (tx, rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(especial(KeyCode::Char('/')));
    app.on_event(tecla('*'));
    drenar_hasta_el_final(&mut app, &rx);
    assert!(resultados(&app).len() >= 3, "sin patrón se listan todas las rutas");

    app.on_event(tecla('c'));
    app.on_event(tecla('a'));
    app.on_event(tecla('r'));
    app.on_event(tecla('g'));
    let ranked = resultados(&app);
    assert!(
        !ranked.iter().any(|p| p.ends_with("README.md")),
        "la consulta nueva se ve sin esperar a ningún tick: {ranked:?}"
    );
}

/// El aviso del tope de rutas, dibujado a partir de un estado puesto a mano.
/// Comprueba el dibujo; que la bandera llegue a encenderse sola es el test de
/// abajo, y durante mucho tiempo no lo hizo nunca.
#[test]
fn al_alcanzar_el_limite_de_rutas_la_cabecera_lo_avisa() {
    let d = arbol();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.mode = Mode::Search {
        query: Query::new("*carg"),
        results: SearchResults {
            paths: vec![d.path().join("Cargo.toml")],
            ranked: vec![d.path().join("Cargo.toml")],
            done: true,
            truncated: true,
        },
        cursor: 0,
    };

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    let out = texto(&t);
    assert!(out.contains("limit reached"), "el aviso del tope de rutas:\n{out}");
}

/// Y la mitad que faltaba: que la bandera se encienda de verdad recorriendo
/// el disco. Deducirla de `results.paths.len() >= SEARCH_PATH_LIMIT` no
/// funcionaba —el recorrido para *al* alcanzar el tope, así que la cuenta
/// nunca lo superaba— y el aviso era literalmente inalcanzable. El tope se
/// baja con `search_limit` para poder ejercerlo sin 200 000 archivos.
#[test]
fn el_recorrido_que_topa_con_el_limite_enciende_el_aviso_de_verdad() {
    let d = TempDir::new().unwrap();
    for i in 0..12 {
        fs::write(d.path().join(format!("carga-{i}.txt")), b"x").unwrap();
    }
    let (tx, rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.search_limit = 4;

    app.on_event(especial(KeyCode::Char('/')));
    for c in "*carga".chars() {
        app.on_event(tecla(c));
    }
    drenar_hasta_el_final(&mut app, &rx);

    match &app.mode {
        Mode::Search { results, .. } => {
            assert!(results.truncated, "el recorrido topó con el tope y tiene que decirlo");
            assert_eq!(results.paths.len(), 4, "y entrega exactamente las rutas del tope");
        }
        _ => panic!("no está en modo búsqueda"),
    }

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    let out = texto(&t);
    assert!(out.contains("limit reached"), "y la cabecera lo avisa:\n{out}");
}
