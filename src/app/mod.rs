//! Estado de la aplicación y traducción de eventos a mutaciones.
//!
//! Tres modos: normal (navegar, marcar, ordenar), búsqueda y modal. El modo
//! modal es el que custodia las operaciones que cambian el disco: ninguna de
//! las cuatro —renombrar, mover, Papelera y borrado permanente— llega a
//! `fs::ops` sin que el usuario haya aceptado antes el diálogo que la
//! describe, y `Esc` cierra cualquiera de esos diálogos sin ejecutar nada.

mod editing;
mod keys;
mod navigation;
mod operations;
mod search;
mod state;
mod text;

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use ratatui::widgets::ListState;

use crate::config::{
    PREVIEW_DEBOUNCE, RANK_DUTY, RANK_THROTTLE, SEARCH_PATH_LIMIT, SIZE_WORKERS, TOAST_FRAMES,
};
use crate::event::AppEvent;
use crate::fs::entry::Entry;
use crate::fs::listing::{ListOptions, SortKey};
use crate::fs::search::RecursiveSearch;
use crate::fs::sizer::SizeService;
use crate::ui::preview::{self, Preview};

use text::nombre_de;

// Los tipos de estado viven en `state`, pero se ven desde fuera como si
// siguieran aquí: `ui` y los tests de integración importan `crate::app::Modal`
// y compañía, y esa es la ruta que tiene que seguir valiendo.
pub use state::{Cut, Flow, Modal, Mode, PendingAction, SearchResults, Severity, Toast};

pub struct App {
    pub cwd: PathBuf,
    pub entries: Vec<Entry>,
    /// Índices de `entries` visibles; sin filtro, `0..len`.
    pub filtered: Vec<usize>,
    /// Índice dentro de `filtered`.
    pub cursor: usize,
    pub list_state: ListState,
    pub parent_entries: Vec<Entry>,
    pub parent_cursor: usize,
    pub preview: Preview,
    /// Instante de la última petición de vista previa aún sin resolver;
    /// `None` cuando `preview` ya está al día. Ver `PREVIEW_DEBOUNCE`.
    preview_pending_since: Option<Instant>,
    pub marks: HashSet<PathBuf>,
    pub clipboard: Option<Cut>,
    pub mode: Mode,
    pub sizes: SizeService,
    pub opts: ListOptions,
    pub toast: Option<Toast>,
    pub last_query: Option<String>,
    pub search: Option<RecursiveSearch>,
    /// Instantánea de la columna central tomada al abrir el buscador —lo que
    /// se veía y sobre qué estaba el cursor—, para que `Esc` la devuelva
    /// exactamente como estaba. Se guarda por path y no por índice porque
    /// `entries` puede reordenarse mientras se busca: basta con que llegue un
    /// peso con la ordenación por tamaño activa.
    search_backup: Option<(Vec<PathBuf>, Option<PathBuf>)>,
    /// Si lo recogido por el recorrido recursivo se ha quedado por delante de
    /// lo puntuado. Lo resuelve `on_event(Tick)`, con el freno de
    /// `RANK_THROTTLE`; ver el comentario de esa constante.
    rank_pending: bool,
    /// Cuándo terminó la última re-puntuación y cuánto costó, que es lo que
    /// decide cuándo se permite la siguiente.
    last_rank: Option<Instant>,
    rank_cost: Duration,
    pub icons: bool,
    /// Si es `false`, `enter()` no entrega los archivos a la aplicación por
    /// defecto del sistema. Los tests lo apagan: una suite no debe abrir
    /// ventanas en el escritorio de quien la ejecuta.
    pub open_files: bool,
    /// Tope de rutas de una búsqueda recursiva. Es `SEARCH_PATH_LIMIT` salvo
    /// en los tests, que lo bajan para poder ejercer el corte de verdad: un
    /// aviso que solo se puede comprobar con 200 000 archivos en disco es un
    /// aviso que nadie comprueba, y así fue como llegó a ser inalcanzable.
    pub search_limit: usize,
    /// Por qué la columna central está vacía, cuando lo está porque `cwd` no
    /// se dejó leer: `None` si se leyó bien. Es el motivo a secas («permiso
    /// denegado»); la frase la compone quien dibuja. Sin esto, una carpeta sin
    /// permisos se veía exactamente igual que una carpeta vacía.
    pub listing_error: Option<String>,
    /// Contador para animar el spinner.
    pub frame: usize,
    op: Option<std::thread::JoinHandle<()>>,
    /// Filas visibles de la columna central. No es configuración y por eso no
    /// está en `config`: lo mide `ui::render` a partir del alto real de la
    /// terminal en cada dibujado. El valor con el que nace solo tiene que
    /// aguantar hasta el primer render.
    pub viewport: usize,
    pub tx: Sender<AppEvent>,
}

impl App {
    pub fn new(cwd: PathBuf, icons: bool, tx: Sender<AppEvent>) -> anyhow::Result<App> {
        let sizes = SizeService::new(SIZE_WORKERS, tx.clone());
        let mut app = App {
            cwd,
            entries: Vec::new(),
            filtered: Vec::new(),
            cursor: 0,
            list_state: ListState::default(),
            parent_entries: Vec::new(),
            parent_cursor: 0,
            preview: Preview::None,
            preview_pending_since: None,
            marks: HashSet::new(),
            clipboard: None,
            mode: Mode::Normal,
            sizes,
            opts: ListOptions::default(),
            toast: None,
            last_query: None,
            search: None,
            search_backup: None,
            rank_pending: false,
            last_rank: None,
            rank_cost: Duration::ZERO,
            icons,
            open_files: true,
            search_limit: SEARCH_PATH_LIMIT,
            listing_error: None,
            frame: 0,
            op: None,
            viewport: 20,
            tx,
        };
        app.reload();
        Ok(app)
    }

    pub fn on_event(&mut self, ev: AppEvent) -> Flow {
        match ev {
            AppEvent::Key(k) => self.on_key(k),
            // El bucle principal redibuja tras cada lote de eventos y
            // `ui::render` recalcula `viewport`, así que no hay nada que hacer.
            AppEvent::Resize(_, _) => Flow::Continue,
            AppEvent::Size { path, state } => {
                // El worker solo cachea el resultado final; el progreso parcial
                // hay que guardarlo aquí o la lista nunca lo vería crecer.
                let antes = self.sizes.get(&path).bytes();
                self.sizes.set(&path, state);
                // Reordenar solo si cambió la clave de ordenación de ese path,
                // y se pregunta por la caché en vez de mirar el estado que
                // venía en el aviso: `set` puede haberlo rechazado por
                // obsoleto (ver `sizer::guardar`), y entonces no ha cambiado
                // nada que reordenar. Los avisos de progreso, además, llegan
                // cada 100 ms por worker y no aportan bytes, así que reordenar
                // con cada uno sería reordenar la carpeta entera decenas de
                // veces por segundo para dejarla igual.
                let despues = self.sizes.get(&path).bytes();
                if self.opts.sort == SortKey::Size && antes != despues {
                    self.resort();
                }
                Flow::Continue
            }
            AppEvent::SearchBatch { paths, done, truncated } => {
                // Solo se acumula mientras haya una búsqueda recursiva abierta:
                // los lotes rezagados de un recorrido ya cancelado —cancelar
                // levanta la bandera, pero el hilo aún puede tener un envío en
                // vuelo— no deben resucitar unos resultados que ya no existen.
                let mut recursiva = false;
                if let Mode::Search { query, results, .. } = &mut self.mode
                    && query.is_recursive()
                {
                    recursiva = true;
                    results.paths.extend(paths);
                    results.done |= done;
                    // Lo dice el recorrido, no la cuenta de lo que llegó: el
                    // recorrido para *al* alcanzar el tope, así que
                    // `paths.len()` nunca lo supera y el aviso deducido de
                    // ahí no se encendía jamás.
                    results.truncated |= truncated;
                }
                // Fuera del `if let`: lo de abajo pide `&mut self` entero, y
                // `query`/`results`/`cursor` de arriba son préstamos de
                // `self.mode` que tienen que haberse soltado ya.
                if recursiva {
                    // Lo recogido ya no está puntuado, pero puntuarlo aquí
                    // —una pasada completa por lote— es lo que convertía el
                    // recorrido en O(n²) sobre el hilo del bucle. Se anota
                    // como pendiente y lo resuelve el `Tick` con su freno; el
                    // último lote sí se puntúa en el acto, porque es el
                    // resultado final y nadie va a mandar otro.
                    self.rank_pending = true;
                    if done {
                        self.rerank_now();
                    }
                    // Un lote puede cambiar qué path cae bajo el cursor de
                    // resultados sin que el usuario haya tocado una tecla, así
                    // que la vista previa tiene que refrescarse también aquí,
                    // no solo cuando se mueve el cursor.
                    self.update_preview();
                }
                Flow::Continue
            }
            AppEvent::OpProgress { done, total } => {
                // Un aviso rezagado de una operación ya terminada no debe
                // reabrir la barra: solo se hace caso si sigue en pantalla.
                if let Mode::Modal(Modal::Progress { done: d, total: t, .. }) = &mut self.mode {
                    *d = done;
                    *t = total;
                }
                Flow::Continue
            }
            AppEvent::OpDone { outcomes, label } => {
                self.op = None;
                let fallos: Vec<String> = outcomes
                    .iter()
                    .filter_map(|o| {
                        o.error.as_ref().map(|e| format!("{}: {e}", nombre_de(&o.path)))
                    })
                    .collect();

                // Los pesos cacheados de lo tocado —y los de `cwd`, que los
                // contiene— dejan de valer: sin invalidarlos, la lista recién
                // releída seguiría mostrando los de antes de la operación.
                for o in &outcomes {
                    self.sizes.invalidate(&o.path);
                }
                self.sizes.invalidate(&self.cwd);
                // Lo marcado ya no está donde estaba (o no está).
                self.marks.clear();
                self.reload();

                let hechos = outcomes.len() - fallos.len();
                // El participio de `label` («moved», «deleted», «moved to
                // Trash») no concuerda en número, así que el resumen es la
                // cifra y la etiqueta sin más; lo mismo vale para «failed»,
                // que antes elegía entre «falló» y «fallaron».
                let mut resumen = format!("{hechos} {label}");
                if !fallos.is_empty() {
                    resumen.push_str(&format!(", {} failed", fallos.len()));
                }
                let severidad = if fallos.is_empty() { Severity::Info } else { Severity::Warn };
                self.toast(resumen, severidad);

                // Un lote que solo funcionó a medias tiene que decir qué
                // mitad: el resumen da el número, el informe da los nombres.
                self.mode = if fallos.is_empty() {
                    Mode::Normal
                } else {
                    Mode::Modal(Modal::Report {
                        title: "Could not complete".to_string(),
                        lines: fallos,
                        scroll: 0,
                    })
                };
                Flow::Continue
            }
            AppEvent::Tick => {
                self.frame = self.frame.wrapping_add(1);
                if let Some(t) = &mut self.toast {
                    t.frames = t.frames.saturating_sub(1);
                    if t.frames == 0 {
                        self.toast = None;
                    }
                }
                // La re-puntuación de la búsqueda recursiva: los lotes solo
                // dejan anotado que lo recogido se adelantó a lo puntuado, y
                // es aquí donde se pone al día —como mucho una vez por freno—,
                // en vez de una vez por lote.
                if self.rank_pending {
                    let freno = RANK_THROTTLE.max(self.rank_cost * RANK_DUTY);
                    if self.last_rank.is_none_or(|t| t.elapsed() >= freno) {
                        self.rerank_now();
                    }
                }
                // La vista previa, con la misma idea y su propio criterio:
                // solo se recalcula si ha pasado el debounce desde la última
                // petición. Mientras el cursor se sigue moviendo, cada nueva
                // petición reinicia `preview_pending_since` y esta rama no se
                // cumple, así que una ráfaga de teclas no dispara ni un solo
                // cálculo hasta que el cursor se asienta.
                if self.preview_pending_since.is_some_and(|since| since.elapsed() >= PREVIEW_DEBOUNCE) {
                    // `focused_path` en vez de `selected()`: durante una
                    // búsqueda recursiva lo resaltado es un resultado de
                    // `results.ranked`, no la fila del listado normal.
                    self.preview = match self.focused_path() {
                        Some(p) => preview::compute_path(&p, &self.opts, self.viewport),
                        None => Preview::None,
                    };
                    self.preview_pending_since = None;
                }
                Flow::Continue
            }
        }
    }

    pub fn toast(&mut self, text: impl Into<String>, severity: Severity) {
        self.toast = Some(Toast { text: text.into(), severity, frames: TOAST_FRAMES });
    }
}

// TAREA 10: el resto del comportamiento de `App` lo cubre el test de
// integración `tests/navegacion.rs` (tarea 8); estos son solo del debounce de
// la vista previa, que esa suite no ejerce porque no manda `AppEvent::Tick`.
#[cfg(test)]
mod tests {
    use std::fs;
    use std::thread;

    use crossbeam_channel::unbounded;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use tempfile::TempDir;

    use super::*;

    fn tecla(c: char) -> AppEvent {
        AppEvent::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
    }

    #[test]
    fn la_vista_previa_no_se_calcula_al_construir_la_app() {
        // `App::new` deja pedida la vista previa inicial, pero calcularla —
        // leer un archivo del disco— es trabajo de `on_event(Tick)`, no de la
        // construcción.
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("a.txt"), b"contenido").unwrap();
        let (tx, _rx) = unbounded();
        let app = App::new(d.path().to_path_buf(), false, tx).unwrap();
        assert!(matches!(app.preview, Preview::None));
    }

    #[test]
    fn un_tick_inmediato_no_basta_para_calcular_la_vista_previa() {
        // Sin esperar el debounce, un `Tick` que llega justo después de mover
        // el cursor no debe disparar el cálculo.
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("a.txt"), b"contenido").unwrap();
        let (tx, _rx) = unbounded();
        let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
        app.on_event(AppEvent::Tick);
        assert!(matches!(app.preview, Preview::None));
    }

    #[test]
    fn mover_el_cursor_deprisa_no_calcula_una_vista_previa_por_fila() {
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("a.txt"), b"contenido de a").unwrap();
        fs::write(d.path().join("b.txt"), b"contenido de b").unwrap();
        let (tx, _rx) = unbounded();
        let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
        app.open_files = false;

        // Simula mantener pulsada `j`: cada tecla reinicia el debounce antes
        // de que le dé tiempo a cumplirse, así que ningún `Tick` intercalado
        // debería llegar a calcular nada todavía.
        for _ in 0..5 {
            app.on_event(tecla('j'));
            app.on_event(AppEvent::Tick);
            assert!(
                matches!(app.preview, Preview::None),
                "no debe calcularse mientras el cursor sigue moviéndose"
            );
        }

        // El cursor se asienta: pasado el debounce, el próximo Tick sí
        // calcula, y lo hace sobre la fila final, no sobre alguna intermedia
        // por la que el cursor pasó de largo.
        thread::sleep(PREVIEW_DEBOUNCE + Duration::from_millis(40));
        app.on_event(AppEvent::Tick);
        assert!(
            matches!(&app.preview, Preview::Text(v) if v.first().map(String::as_str) == Some("contenido de b")),
            "tras asentarse debe calcular la vista previa de la fila final: {:?}",
            app.preview
        );
    }
}
