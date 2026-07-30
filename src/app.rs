//! Estado de la aplicación y traducción de eventos a mutaciones.
//!
//! Tres modos: normal (navegar, marcar, ordenar), búsqueda y modal. El modo
//! modal es el que custodia las operaciones que cambian el disco: ninguna de
//! las cuatro —renombrar, mover, Papelera y borrado permanente— llega a
//! `fs::ops` sin que el usuario haya aceptado antes el diálogo que la
//! describe, y `Esc` cierra cualquiera de esos diálogos sin ejecutar nada.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::ListState;

use crate::event::AppEvent;
use crate::fs::entry::Entry;
use crate::fs::format;
use crate::fs::listing::{self, ListOptions, SortKey};
use crate::fs::ops;
use crate::fs::search::{self, Query, RecursiveSearch, SEARCH_PATH_LIMIT};
use crate::fs::sizer::SizeService;
use crate::ui::preview::{self, Preview};

/// Un toast dura unos cuatro segundos, y el tick va a 120 ms.
const TOAST_FRAMES: u16 = 33;

/// Filas de más allá del viewport cuyo peso se pide por adelantado, para que
/// desplazarse una fila no deje un hueco sin calcular.
const SIZE_MARGIN: usize = 10;

/// Tiempo sin que se pida una nueva vista previa antes de calcularla de
/// verdad. Mantener pulsada `j` genera un evento de tecla por cada fila que
/// cruza el cursor; sin este margen, cada una leería un archivo del disco
/// para mostrar un fotograma que nadie llega a ver.
const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(80);

/// Cuántas rutas de una búsqueda recursiva se puntúan y se muestran. Ordenar
/// doscientas mil en cada pulsación sería trabajo tirado: nadie mira más allá
/// de las primeras.
pub const SEARCH_RANK_LIMIT: usize = 500;

/// Freno mínimo entre dos re-puntuaciones de lo que va recogiendo una
/// búsqueda recursiva. Un recorrido de 200 000 rutas entrega unos 98 lotes, y
/// puntuar de nuevo lo acumulado tras cada uno —una `String` y una puntuación
/// difusa por ruta, sobre un vector que no para de crecer— son millones de
/// puntuaciones en el hilo del bucle: se gastaba en el ranker justo la
/// fluidez que el recorrido en segundo plano compra.
const RANK_THROTTLE: Duration = Duration::from_millis(120);

/// …y como una pasada sobre 200 000 rutas puede costar bastante más que el
/// freno mínimo, el freno de verdad es proporcional a lo que costó la última:
/// así el ranker nunca se queda con más de una fracción del tiempo del bucle,
/// por grande que sea el árbol. En un árbol pequeño la pasada no se nota y
/// manda `RANK_THROTTLE`.
const RANK_DUTY: u32 = 4;

/// Cuántos nombres se enumeran en el cuerpo de un diálogo de confirmación.
/// Más allá de esto el diálogo no cabría en la pantalla y el usuario acabaría
/// confirmando algo cuyo final no puede leer; el resto se resume en una línea.
const MAX_LISTA: usize = 12;

/// Cada cuánto puede el hilo de una operación mandar un aviso de progreso.
/// Copiar un árbol de miles de archivos reportaría uno por archivo y llenaría
/// el canal de avisos que nadie llega a dibujar.
const PROGRESS_THROTTLE: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warn,
    Danger,
}

#[derive(Debug, Clone)]
pub enum PendingAction {
    Rename(PathBuf),
    Paste { items: Vec<PathBuf>, dest: PathBuf },
    Trash(Vec<PathBuf>),
    DeletePermanent(Vec<PathBuf>),
}

/// El trabajo que un hilo aparte va a ejecutar sobre un lote de rutas. Es lo
/// que queda de una `PendingAction` **ya confirmada**: construir uno solo es
/// posible desde [`App::confirm`].
enum Job {
    Move { dest: PathBuf },
    Trash,
    Delete,
}

/// Qué hacer con el modal tras procesar una tecla. Existe para separar la
/// mutación del buffer (que necesita `&mut self.mode`) de la reacción (que
/// necesita `&mut self` entero).
enum Respuesta {
    Nada,
    Cerrar,
    Confirmar,
    Salir,
}

#[derive(Debug, Clone)]
pub enum Modal {
    Confirm {
        title: String,
        body: Vec<String>,
        action: PendingAction,
        severity: Severity,
    },
    Input {
        title: String,
        buffer: String,
        cursor: usize,
        action: PendingAction,
    },
    TypeToConfirm {
        title: String,
        /// Igual que en `Confirm`: una línea por elemento con su nombre y su
        /// peso. Sin esto el diálogo más destructivo de la aplicación pedía
        /// consentimiento a ciegas cuando eran varios: el título solo decía
        /// cuántos, nunca cuáles.
        body: Vec<String>,
        expected: String,
        buffer: String,
        action: PendingAction,
    },
    Progress {
        label: String,
        done: u64,
        total: u64,
    },
    Report {
        title: String,
        lines: Vec<String>,
        scroll: u16,
    },
    Help,
}

#[derive(Debug, Clone, Default)]
pub struct SearchResults {
    pub paths: Vec<PathBuf>,
    pub ranked: Vec<PathBuf>,
    pub done: bool,
    pub truncated: bool,
}

#[derive(Debug, Clone)]
pub enum Mode {
    Normal,
    Search {
        query: Query,
        results: SearchResults,
        cursor: usize,
    },
    Modal(Modal),
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub severity: Severity,
    pub frames: u16,
}

#[derive(Debug, Clone)]
pub struct Cut {
    pub items: Vec<PathBuf>,
    pub origin: PathBuf,
}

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
    /// Filas visibles de la columna central.
    pub viewport: usize,
    pub tx: Sender<AppEvent>,
}

impl App {
    pub fn new(cwd: PathBuf, icons: bool, tx: Sender<AppEvent>) -> anyhow::Result<App> {
        let sizes = SizeService::new(4, tx.clone());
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
                let mut resumen = conteo(hechos, &label);
                if !fallos.is_empty() {
                    let n = fallos.len();
                    resumen.push_str(&format!(
                        ", {n} {}",
                        if n == 1 { "falló" } else { "fallaron" }
                    ));
                }
                let severidad = if fallos.is_empty() { Severity::Info } else { Severity::Warn };
                self.toast(resumen, severidad);

                // Un lote que solo funcionó a medias tiene que decir qué
                // mitad: el resumen da el número, el informe da los nombres.
                self.mode = if fallos.is_empty() {
                    Mode::Normal
                } else {
                    Mode::Modal(Modal::Report {
                        title: "No se pudo completar".to_string(),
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

    fn on_key(&mut self, k: KeyEvent) -> Flow {
        // Ctrl-C sale desde donde sea, y en particular con una operación en
        // curso: si el hilo se atasca —un volumen de red, un `remove_dir_all`
        // sobre un árbol enorme— esta es la salida. Es segura: `self.op` es un
        // `JoinHandle` al que nadie espera, así que el hilo se va con el
        // proceso. Lo que no es, y el README lo dice, es una cancelación: lo
        // que la operación llevara hecho se queda hecho.
        if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('c') {
            return Flow::Quit;
        }
        if matches!(self.mode, Mode::Search { .. }) {
            return self.on_key_search(k);
        }
        if matches!(self.mode, Mode::Modal(_)) {
            return self.on_key_modal(k);
        }
        self.on_key_normal(k)
    }

    fn on_key_normal(&mut self, k: KeyEvent) -> Flow {
        if k.modifiers.contains(KeyModifiers::CONTROL) {
            let media = (self.viewport / 2).max(1) as isize;
            match k.code {
                KeyCode::Char('d') => self.move_cursor(media),
                KeyCode::Char('u') => self.move_cursor(-media),
                KeyCode::Char('a') => self.mark_all(),
                _ => {}
            }
            return Flow::Continue;
        }

        match k.code {
            KeyCode::Char('q') => return Flow::Quit,

            KeyCode::Char('j') | KeyCode::Down => self.move_cursor(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_cursor(-1),
            KeyCode::Char('h') | KeyCode::Left => self.leave(),
            KeyCode::Char('l') | KeyCode::Right | KeyCode::Enter => self.enter(),
            KeyCode::Char('g') => self.set_cursor(0),
            KeyCode::Char('G') => self.set_cursor(self.filtered.len().saturating_sub(1)),
            KeyCode::Char('~') => {
                if let Some(home) = dirs::home_dir() {
                    self.goto(home);
                }
            }

            KeyCode::Char('.') => {
                self.opts.show_hidden = !self.opts.show_hidden;
                self.reload();
            }
            KeyCode::Char('s') => {
                self.opts.sort = self.opts.sort.next();
                self.resort();
            }
            KeyCode::Char('S') => {
                self.opts.reverse = !self.opts.reverse;
                self.resort();
            }
            KeyCode::Char('R') => {
                // El peso cacheado de la carpeta (y el de sus ancestros) deja
                // de valer: al releer se recalcula en vez de servirse la copia.
                self.sizes.invalidate(&self.cwd);
                self.reload();
            }

            KeyCode::Char('/') => self.open_search(),
            KeyCode::Char('n') => self.jump_match(1),
            KeyCode::Char('N') => self.jump_match(-1),

            KeyCode::Char(' ') => {
                if let Some(e) = self.selected() {
                    let path = e.path.clone();
                    if !self.marks.remove(&path) {
                        self.marks.insert(path);
                    }
                }
                self.move_cursor(1);
            }
            KeyCode::Esc => self.marks.clear(),
            KeyCode::Char('?') => self.mode = Mode::Modal(Modal::Help),

            // Las cuatro operaciones que cambian el disco. Ninguna de estas
            // teclas ejecuta nada: todas abren un diálogo y esperan.
            KeyCode::Char('r') => self.ask_rename(),
            KeyCode::Char('x') => self.cut(),
            KeyCode::Char('p') => self.ask_paste(),
            KeyCode::Char('d') => self.ask_trash(),
            KeyCode::Char('D') => self.ask_delete_permanent(),

            _ => {}
        }
        Flow::Continue
    }

    // --- Operaciones de archivo ---------------------------------------------
    //
    // Este bloque es el único de la aplicación que puede llegar a `fs::ops`, y
    // solo tiene una puerta: [`App::confirm`], a la que únicamente se llega
    // desde `on_key_modal` con un `Enter` aceptado. Las teclas de la vista
    // normal (`r`, `x`, `p`, `d`, `D`) construyen el diálogo y paran ahí.

    /// Mapa de teclas de los modales. `Esc` cierra siempre sin ejecutar nada;
    /// `Enter` confirma, salvo en `TypeToConfirm` mientras lo escrito no
    /// coincida exactamente con lo esperado. Cualquier otra tecla que no sea
    /// edición de texto se ignora: un diálogo no se acepta de rebote.
    fn on_key_modal(&mut self, k: KeyEvent) -> Flow {
        // Ctrl y Alt quedan libres para atajos: no se escriben.
        let escribible = !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);

        let respuesta = {
            let Mode::Modal(modal) = &mut self.mode else { return Flow::Continue };
            match modal {
                // La ayuda no decide nada: se cierra con lo que sea.
                Modal::Help => Respuesta::Cerrar,

                // Mientras el hilo trabaja no hay nada que confirmar, y cerrar
                // el diálogo dejaría abrir una segunda operación encima. Pero
                // salir sí: una operación que no se puede cancelar no puede
                // además secuestrar la aplicación hasta que termine.
                Modal::Progress { .. } => match k.code {
                    KeyCode::Char('q') => Respuesta::Salir,
                    _ => Respuesta::Nada,
                },

                Modal::Report { lines, scroll, .. } => match k.code {
                    KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => Respuesta::Cerrar,
                    KeyCode::Char('j') | KeyCode::Down => {
                        let ultimo = lines.len().saturating_sub(1);
                        let ultimo = u16::try_from(ultimo).unwrap_or(u16::MAX);
                        *scroll = scroll.saturating_add(1).min(ultimo);
                        Respuesta::Nada
                    }
                    KeyCode::Char('k') | KeyCode::Up => {
                        *scroll = scroll.saturating_sub(1);
                        Respuesta::Nada
                    }
                    _ => Respuesta::Nada,
                },

                Modal::Confirm { .. } => match k.code {
                    KeyCode::Esc => Respuesta::Cerrar,
                    KeyCode::Enter => Respuesta::Confirmar,
                    _ => Respuesta::Nada,
                },

                Modal::Input { buffer, cursor, .. } => match k.code {
                    KeyCode::Esc => Respuesta::Cerrar,
                    KeyCode::Enter => Respuesta::Confirmar,
                    KeyCode::Backspace => {
                        borrar_atras(buffer, cursor);
                        Respuesta::Nada
                    }
                    KeyCode::Left => {
                        mover_izquierda(buffer, cursor);
                        Respuesta::Nada
                    }
                    KeyCode::Right => {
                        mover_derecha(buffer, cursor);
                        Respuesta::Nada
                    }
                    KeyCode::Char(c) if escribible => {
                        insertar(buffer, cursor, c);
                        Respuesta::Nada
                    }
                    _ => Respuesta::Nada,
                },

                // El borrado permanente no se confirma con una tecla: hay que
                // escribir el nombre entero y exacto. Un `Enter` con el texto
                // a medias, o parecido, no hace absolutamente nada.
                Modal::TypeToConfirm { buffer, expected, .. } => match k.code {
                    KeyCode::Esc => Respuesta::Cerrar,
                    KeyCode::Enter if buffer == expected => Respuesta::Confirmar,
                    KeyCode::Backspace => {
                        buffer.pop();
                        Respuesta::Nada
                    }
                    KeyCode::Char(c) if escribible => {
                        buffer.push(c);
                        Respuesta::Nada
                    }
                    _ => Respuesta::Nada,
                },
            }
        };

        match respuesta {
            Respuesta::Nada => {}
            Respuesta::Cerrar => self.mode = Mode::Normal,
            Respuesta::Confirmar => self.confirm(),
            Respuesta::Salir => return Flow::Quit,
        }
        Flow::Continue
    }

    /// `r`: pide el nombre nuevo. El buffer arranca con el actual y el cursor
    /// justo antes de la extensión, que es donde se escribe casi siempre.
    fn ask_rename(&mut self) {
        let Some(e) = self.selected() else { return };
        let (path, nombre) = (e.path.clone(), e.name.clone());
        self.mode = Mode::Modal(Modal::Input {
            title: format!("Renombrar «{nombre}»"),
            cursor: cursor_antes_de_la_extension(&nombre),
            buffer: nombre,
            action: PendingAction::Rename(path),
        });
    }

    /// `x`: guarda los objetivos en el portapapeles. No toca el disco; lo que
    /// mueve es `p`, y solo tras confirmarlo.
    fn cut(&mut self) {
        let items = self.targets();
        if items.is_empty() {
            self.toast("No hay nada que cortar", Severity::Warn);
            return;
        }
        let n = items.len();
        self.clipboard = Some(Cut { items, origin: self.cwd.clone() });
        self.marks.clear();
        self.toast(format!("{} · p para pegar aquí", conteo(n, "cortados")), Severity::Info);
    }

    /// `p`: confirmación del pegado, con origen, destino y cuántos son.
    fn ask_paste(&mut self) {
        let Some(cut) = self.clipboard.clone() else {
            self.toast("No hay nada cortado", Severity::Warn);
            return;
        };
        if cut.origin == self.cwd {
            // `ops::move_one` trataría esto como un éxito que no mueve nada, y
            // el resumen diría «3 movidos» sin haber movido ninguno.
            self.toast("El origen y el destino son la misma carpeta", Severity::Warn);
            return;
        }
        let body = vec![
            format!("Desde  {}", format::tilde(&cut.origin)),
            format!("Hasta  {}", format::tilde(&self.cwd)),
            String::new(),
            conteo(cut.items.len(), "elementos"),
        ];
        self.mode = Mode::Modal(Modal::Confirm {
            title: "Mover aquí".to_string(),
            body,
            action: PendingAction::Paste { items: cut.items, dest: self.cwd.clone() },
            severity: Severity::Warn,
        });
    }

    /// `d`: confirmación de la Papelera, enumerando qué se va y cuánto pesa.
    fn ask_trash(&mut self) {
        let items = self.targets();
        if items.is_empty() {
            return;
        }
        self.mode = Mode::Modal(Modal::Confirm {
            title: "Mover a la Papelera".to_string(),
            body: self.describir(&items),
            action: PendingAction::Trash(items),
            severity: Severity::Warn,
        });
    }

    /// `D`: borrado permanente. Es la única operación que no acepta una tecla
    /// como consentimiento: hay que escribir el nombre exacto del elemento, o
    /// la palabra «borrar» cuando son varios. Es también la más destructiva
    /// de las cuatro, así que el cuerpo nombra cada elemento con su peso
    /// exactamente igual que `ask_trash`: un recuento sin nombres no es pedir
    /// consentimiento de verdad.
    fn ask_delete_permanent(&mut self) {
        let items = self.targets();
        let Some(primero) = items.first() else { return };
        let (title, expected) = if items.len() == 1 {
            ("Borrado PERMANENTE".to_string(), nombre_de(primero))
        } else {
            (
                format!("Borrado PERMANENTE de {}", conteo(items.len(), "elementos")),
                "borrar".to_string(),
            )
        };
        let body = self.describir(&items);
        self.mode = Mode::Modal(Modal::TypeToConfirm {
            title,
            body,
            expected,
            buffer: String::new(),
            action: PendingAction::DeletePermanent(items),
        });
    }

    /// La única puerta hacia `fs::ops`. Se llega aquí exclusivamente desde
    /// `on_key_modal`, con un `Enter` ya aceptado sobre el diálogo que
    /// describe la acción.
    fn confirm(&mut self) {
        let Mode::Modal(modal) = &self.mode else { return };
        let (action, escrito) = match modal {
            Modal::Confirm { action, .. } => (action.clone(), None),
            Modal::Input { action, buffer, .. } => (action.clone(), Some(buffer.clone())),
            Modal::TypeToConfirm { action, .. } => (action.clone(), None),
            // Progress, Report y Help no llevan acción pendiente.
            _ => return,
        };
        self.mode = Mode::Normal;

        match (action, escrito) {
            // Renombrar es instantáneo: ni hilo ni barra de progreso.
            (PendingAction::Rename(path), Some(nuevo)) => self.rename_now(&path, &nuevo),
            // Inalcanzable: un `Rename` solo lo construye `ask_rename`, y
            // siempre dentro de un `Input`, que sí trae texto.
            (PendingAction::Rename(_), None) => {}
            (PendingAction::Paste { items, dest }, _) => {
                // Lo cortado se consume al pegarlo: dejarlo puesto invitaría a
                // pegar otra vez unas rutas que ya no existen.
                self.clipboard = None;
                let n = items.len();
                self.spawn_op(
                    Job::Move { dest },
                    items,
                    format!("Moviendo {}…", conteo(n, "elementos")),
                    "movidos",
                );
            }
            (PendingAction::Trash(items), _) => {
                let n = items.len();
                self.spawn_op(
                    Job::Trash,
                    items,
                    format!("Enviando {} a la Papelera…", conteo(n, "elementos")),
                    "enviados a la Papelera",
                );
            }
            (PendingAction::DeletePermanent(items), _) => {
                let n = items.len();
                self.spawn_op(
                    Job::Delete,
                    items,
                    format!("Borrando {}…", conteo(n, "elementos")),
                    "borrados",
                );
            }
        }
    }

    fn rename_now(&mut self, path: &Path, nuevo: &str) {
        match ops::rename(path, nuevo) {
            Ok(destino) => {
                self.sizes.invalidate(path);
                self.sizes.invalidate(&self.cwd);
                self.marks.remove(path);
                self.reload();
                if self.select_path(&destino) {
                    self.update_preview();
                    self.request_visible_sizes();
                }
                self.toast(format!("Renombrado a «{}»", nombre_de(&destino)), Severity::Info);
            }
            Err(err) => self.toast(format!("No se pudo renombrar: {err}"), Severity::Danger),
        }
    }

    /// Lanza el trabajo en un hilo aparte y deja la barra de progreso puesta.
    /// El hilo reporta por el canal (`OpProgress` / `OpDone`) y es `on_event`
    /// quien recoge el resultado, así que la interfaz sigue respondiendo
    /// mientras se copia un árbol grande.
    fn spawn_op(&mut self, job: Job, items: Vec<PathBuf>, en_curso: String, participio: &str) {
        let tx = self.tx.clone();
        let label = participio.to_string();
        self.mode = Mode::Modal(Modal::Progress { label: en_curso, done: 0, total: 0 });
        self.op = Some(thread::spawn(move || {
            let outcomes = match job {
                Job::Move { dest } => {
                    // `copy_tree` reporta una vez por archivo copiado: sin
                    // este freno, mover un árbol de miles llenaría el canal de
                    // avisos que nadie llega a dibujar. El del 100 % pasa
                    // siempre, salvo cuando no había bytes que contar y todos
                    // los avisos serían «0 de 0».
                    let mut ultimo: Option<Instant> = None;
                    let mut sink = |done: u64, total: u64| {
                        let vencido = ultimo.is_none_or(|t| t.elapsed() >= PROGRESS_THROTTLE);
                        if vencido || (total > 0 && done >= total) {
                            ultimo = Some(Instant::now());
                            let _ = tx.send(AppEvent::OpProgress { done, total });
                        }
                    };
                    ops::move_items(&items, &dest, &mut sink)
                }
                Job::Trash => ops::trash(&items),
                Job::Delete => ops::delete_permanent(&items),
            };
            let _ = tx.send(AppEvent::OpDone { outcomes, label });
        }));
    }

    /// Una línea por elemento —nombre y peso— para el cuerpo de un diálogo:
    /// es lo que el usuario lee mientras decide si destruye algo. La lista se
    /// corta a `MAX_LISTA` para que el diálogo siga cabiendo en la pantalla.
    fn describir(&self, paths: &[PathBuf]) -> Vec<String> {
        let mut lineas: Vec<String> = paths
            .iter()
            .take(MAX_LISTA)
            .map(|p| {
                let barra = if self.es_dir(p) { "/" } else { "" };
                format!("{}{barra}  ({})", nombre_de(p), self.peso_de(p))
            })
            .collect();
        if paths.len() > MAX_LISTA {
            lineas.push(format!("… y {} más", paths.len() - MAX_LISTA));
        }
        lineas
    }

    fn es_dir(&self, path: &Path) -> bool {
        self.entries.iter().any(|e| e.path == path && e.is_dir())
    }

    /// El peso que se enseña junto al nombre en un diálogo. El de una carpeta
    /// puede no estar calculado todavía; más vale decir «carpeta» que enseñar
    /// el punto con el que la lista dibuja un peso pendiente.
    fn peso_de(&self, path: &Path) -> String {
        match self.entries.iter().find(|e| e.path == path) {
            Some(e) if !e.is_dir() => format::size(e.len),
            Some(_) => self
                .sizes
                .get(path)
                .bytes()
                .map_or_else(|| "carpeta".to_string(), format::size),
            None => "?".to_string(),
        }
    }

    // --- Búsqueda -----------------------------------------------------------
    //
    // Un solo atajo, `/`; lo que se escribe decide el alcance. Sin `*` se
    // filtra la carpeta actual en memoria; con `*` delante se recorre el
    // subárbol entero, y ese recorrido se hace UNA sola vez por sesión: las
    // teclas siguientes solo vuelven a puntuar lo ya recogido.

    fn on_key_search(&mut self, k: KeyEvent) -> Flow {
        match k.code {
            KeyCode::Esc => self.cancel_search(),
            KeyCode::Enter => self.accept_search(),
            KeyCode::Backspace => {
                if let Mode::Search { query, .. } = &mut self.mode {
                    query.raw.pop();
                }
                self.refresh_search();
            }
            KeyCode::Down => self.move_search_cursor(1),
            KeyCode::Up => self.move_search_cursor(-1),
            // Las letras se escriben; Ctrl y Alt quedan libres para atajos.
            KeyCode::Char(c)
                if !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                if let Mode::Search { query, .. } = &mut self.mode {
                    query.raw.push(c);
                }
                self.refresh_search();
            }
            _ => {}
        }
        Flow::Continue
    }

    fn open_search(&mut self) {
        self.search_backup = Some((self.visible_paths(), self.selected().map(|e| e.path.clone())));
        self.mode = Mode::Search {
            query: Query::default(),
            results: SearchResults::default(),
            cursor: 0,
        };
        // Sesión nueva: el freno del ranker no debe arrastrar lo que costó la
        // búsqueda anterior ni cuándo terminó.
        self.rank_pending = false;
        self.last_rank = None;
        self.rank_cost = Duration::ZERO;
    }

    /// Recalcula lo que se ve tras cada cambio de la consulta.
    fn refresh_search(&mut self) {
        let mut recursiva = false;
        {
            let Mode::Search { query, results, cursor } = &mut self.mode else { return };
            *cursor = 0;
            if query.is_recursive() {
                recursiva = true;
            } else {
                self.filtered = search::filter_local(&self.entries, query.pattern());
                self.cursor = 0;
                // Volver al alcance local invalida lo recogido: el recorrido
                // que lo llenaba se corta aquí y lo dejaría a medias. `Drop`
                // levanta la bandera de cancelación: nada de dejar un
                // recorrido girando un disco externo que ya no le importa a
                // nadie.
                *results = SearchResults::default();
            }
        }
        if recursiva {
            // En memoria y nada más: `results.paths` ya está recogido. Y esta
            // sí se puntúa en el acto, sin esperar al `Tick`: el freno es para
            // el goteo de lotes del recorrido, que no lo pide nadie; una tecla
            // es una consulta nueva que el usuario está mirando.
            self.rerank_now();
            // La regla que sostiene toda la búsqueda recursiva: si el
            // recorrido ya está en marcha, escribir no vuelve a tocar el disco.
            if self.search.is_none() {
                self.search = Some(RecursiveSearch::start_with_limit(
                    self.cwd.clone(),
                    self.opts.show_hidden,
                    self.search_limit,
                    self.tx.clone(),
                ));
            }
        } else {
            self.search = None;
        }
        self.update_preview();
        self.request_visible_sizes();
    }

    /// Vuelve a puntuar contra la consulta actual todo lo que lleva recogido
    /// el recorrido recursivo. Es la pasada cara —una `String` y una
    /// puntuación difusa por ruta—, así que quien la llama decide cuándo toca:
    /// una tecla la pide en el acto, y el goteo de lotes pasa por el freno de
    /// `on_event(Tick)`.
    fn rerank_now(&mut self) {
        let arranque = Instant::now();
        if let Mode::Search { query, results, cursor } = &mut self.mode
            && query.is_recursive()
        {
            results.ranked =
                search::rank_paths(&results.paths, &self.cwd, query.pattern(), SEARCH_RANK_LIMIT);
            *cursor = (*cursor).min(results.ranked.len().saturating_sub(1));
        }
        self.rank_pending = false;
        self.rank_cost = arranque.elapsed();
        self.last_rank = Some(Instant::now());
    }

    /// `Enter`: el filtro local se queda puesto y la consulta se memoriza para
    /// `n` / `N`; un resultado recursivo lleva a su carpeta contenedora.
    fn accept_search(&mut self) {
        // El `Enter` puede llegar antes de que el `Tick` resuelva una
        // re-puntuación pendiente, y lo que se abre tiene que ser lo que elige
        // la consulta de ahora, no lo que quedó puntuado del lote anterior.
        if self.rank_pending {
            self.rerank_now();
        }
        let Mode::Search { query, results, cursor } = &self.mode else { return };
        let recursiva = query.is_recursive();
        let patron = query.pattern().to_string();
        let elegido = if recursiva { results.ranked.get(*cursor).cloned() } else { None };

        self.mode = Mode::Normal;
        self.search = None;
        self.search_backup = None;

        if !recursiva {
            // El filtro sobrevive hasta que se cambie de carpeta.
            self.last_query = (!patron.is_empty()).then_some(patron);
            return;
        }
        if let Some(destino) = elegido
            && let Some(padre) = destino.parent()
        {
            self.goto(padre.to_path_buf());
            if self.select_path(&destino) {
                self.update_preview();
                self.request_visible_sizes();
            }
        }
    }

    /// `Esc`: se cancela el recorrido y la columna central vuelve a como estaba.
    fn cancel_search(&mut self) {
        self.mode = Mode::Normal;
        self.search = None;
        // No queda nada que puntuar: los resultados se van con el modo.
        self.rank_pending = false;
        self.restore_listing();
        self.update_preview();
        self.request_visible_sizes();
    }

    /// Deshace el filtro de la búsqueda a partir de la instantánea de paths.
    fn restore_listing(&mut self) {
        let Some((visibles, seleccionado)) = self.search_backup.take() else { return };
        let indice: HashMap<&Path, usize> =
            self.entries.iter().enumerate().map(|(i, e)| (e.path.as_path(), i)).collect();
        // Lo que ya no exista se cae solo; el resto conserva su orden.
        self.filtered = visibles.iter().filter_map(|p| indice.get(p.as_path()).copied()).collect();
        self.cursor = 0;
        if let Some(p) = seleccionado {
            self.select_path(&p);
        }
        self.clamp_cursor();
    }

    /// En búsqueda recursiva el cursor recorre los resultados; en la local, la
    /// propia columna, que ya está filtrada.
    fn move_search_cursor(&mut self, delta: isize) {
        if !matches!(&self.mode, Mode::Search { query, .. } if query.is_recursive()) {
            // `move_cursor` pasa por `set_cursor`, que ya pide la vista
            // previa: en modo local el cursor ES el de la columna normal.
            self.move_cursor(delta);
            return;
        }
        if let Mode::Search { results, cursor, .. } = &mut self.mode {
            let ultimo = results.ranked.len().saturating_sub(1) as isize;
            *cursor = (*cursor as isize).saturating_add(delta).clamp(0, ultimo) as usize;
        }
        // El cursor de un resultado recursivo vive aparte del normal, así que
        // nadie más pide la vista previa por él: sin esto se quedaba
        // congelada en el primer resultado por mucho que se bajara la lista.
        self.update_preview();
    }

    /// `n` / `N`: la siguiente o anterior coincidencia de la última consulta
    /// aceptada, sin reabrir el buscador. Se recorre la columna en su orden
    /// visible —«siguiente» es la fila de abajo, no la de mejor puntuación— y
    /// se da la vuelta al llegar al extremo.
    fn jump_match(&mut self, delta: isize) {
        let Some(consulta) = self.last_query.clone() else { return };
        if consulta.is_empty() || self.filtered.is_empty() {
            return;
        }
        let coincidencias: HashSet<usize> =
            search::filter_local(&self.entries, &consulta).into_iter().collect();
        let total = self.filtered.len() as isize;
        for salto in 1..=total {
            let i = (self.cursor as isize + delta * salto).rem_euclid(total) as usize;
            if self.filtered.get(i).is_some_and(|e| coincidencias.contains(e)) {
                self.set_cursor(i);
                return;
            }
        }
    }

    pub fn selected(&self) -> Option<&Entry> {
        self.filtered.get(self.cursor).and_then(|i| self.entries.get(*i))
    }

    /// La ruta que hay que previsualizar. Casi siempre es `selected()`, pero
    /// una búsqueda recursiva resalta un resultado de `results.ranked` con un
    /// cursor propio que no toca `filtered`/`cursor`: sin este desvío, la
    /// vista previa seguiría leyendo el listado normal —congelada en lo que
    /// hubiera antes de abrir el buscador— mientras se navegan los resultados.
    pub fn focused_path(&self) -> Option<PathBuf> {
        if let Mode::Search { query, results, cursor } = &self.mode
            && query.is_recursive()
        {
            return results.ranked.get(*cursor).cloned();
        }
        self.selected().map(|e| e.path.clone())
    }

    /// Marcados, o el del cursor si no hay marcas.
    pub fn targets(&self) -> Vec<PathBuf> {
        if self.marks.is_empty() {
            self.selected().map(|e| vec![e.path.clone()]).unwrap_or_default()
        } else {
            let mut v: Vec<PathBuf> = self.marks.iter().cloned().collect();
            v.sort();
            v
        }
    }

    pub fn move_cursor(&mut self, delta: isize) {
        if self.filtered.is_empty() {
            self.cursor = 0;
            return;
        }
        let ultimo = (self.filtered.len() - 1) as isize;
        let destino = (self.cursor as isize).saturating_add(delta).clamp(0, ultimo);
        self.set_cursor(destino as usize);
    }

    pub fn enter(&mut self) {
        let Some(e) = self.selected() else { return };
        let (path, nombre, es_dir) = (e.path.clone(), e.name.clone(), e.is_dir());
        if es_dir {
            // Las marcas las limpia `goto`: cambiar de directorio es lo único
            // que las invalida. Abrir un archivo con la aplicación de macOS no
            // cambia de directorio, así que la rama de abajo no las toca.
            self.goto(path);
        } else if self.open_files
            && let Err(err) = open::that(&path)
        {
            self.toast(format!("No se pudo abrir «{nombre}»: {err}"), Severity::Warn);
        }
    }

    pub fn leave(&mut self) {
        // El padre de una ruta relativa de un solo componente (`fm .`) es la
        // ruta vacía, que no es un directorio: sin el filtro, salir dejaría la
        // aplicación en un listado vacío del que ya no se puede volver.
        let padre = self.cwd.parent().filter(|p| !p.as_os_str().is_empty());
        let Some(padre) = padre.map(PathBuf::from) else { return };
        let desde = self.cwd.clone();
        self.goto(padre);
        // El cursor queda sobre la carpeta de la que se acaba de salir.
        if self.select_path(&desde) {
            self.update_preview();
            self.request_visible_sizes();
        }
    }

    pub fn goto(&mut self, dir: PathBuf) {
        // Cancela los escaneos en vuelo del directorio que abandonamos.
        self.sizes.bump_generation();
        self.marks.clear();
        self.last_query = None;
        self.cwd = dir;
        self.reload();
    }

    /// El ascenso automático de la spec §11: si `cwd` ya no existe, sube al
    /// primer ancestro que sí, y lo dice. Sin esto, una carpeta borrada desde
    /// fuera dejaba una columna vacía, sin mensaje, y la única salida era
    /// adivinar que había que pulsar `h`.
    fn ascend_if_gone(&mut self) {
        if self.cwd.is_dir() {
            return;
        }
        let desaparecido = nombre_de(&self.cwd);
        let mut cursor = self.cwd.parent().map(Path::to_path_buf);
        while let Some(p) = cursor {
            // El padre de una ruta relativa de un solo componente es la ruta
            // vacía: ahí ya no hay a dónde subir (mismo caso que en `leave`).
            if p.as_os_str().is_empty() {
                return;
            }
            if p.is_dir() {
                // Se cambia de directorio, con todo lo que eso implica: lo
                // marcado y la consulta eran de una carpeta que ya no está, y
                // los escaneos en vuelo tampoco valen para nada.
                self.sizes.bump_generation();
                self.marks.clear();
                self.last_query = None;
                self.cwd = p;
                self.toast(
                    format!("«{desaparecido}» ya no existe · se sube a {}", format::tilde(&self.cwd)),
                    Severity::Warn,
                );
                return;
            }
            cursor = p.parent().map(Path::to_path_buf);
        }
    }

    /// Relee `cwd` y el padre, reconstruye el filtro y pide los pesos visibles.
    pub fn reload(&mut self) {
        let anterior = self.selected().map(|e| e.path.clone());
        // Spec §11: si `cwd` ha dejado de existir bajo los pies —lo borran
        // desde otra terminal, se desmonta el volumen— se sube sola al primer
        // ancestro que siga estando. Antes de leer, para leer ya el bueno.
        self.ascend_if_gone();
        // Un directorio ilegible es un caso normal, no un fallo. Pero tampoco
        // es una carpeta vacía, y así se veía: el motivo se guarda para que la
        // columna central lo pueda decir (spec §11).
        let listado = listing::read_dir(&self.cwd, &self.opts);
        self.listing_error = listado.as_ref().err().map(motivo_de);
        self.entries = listado.unwrap_or_default();
        self.filtered = (0..self.entries.len()).collect();
        // `read_dir` ordena sin saber de pesos —le pasa `|_| None`, porque no
        // conoce la caché—, así que con la ordenación por peso puesta deja el
        // listado en orden alfabético aunque los pesos ya estén calculados. Y
        // nadie lo arreglaba después: `SizeService::request` se salta lo ya
        // cacheado, así que tampoco llegaba un `AppEvent::Size` que disparara
        // un reordenado. Se reordena aquí, contra la caché, en cuanto se relee.
        // `filtered` es la identidad en este punto, así que sus índices siguen
        // valiendo; el cursor se vuelve a anclar por path unas líneas más abajo.
        listing::sort_entries(&mut self.entries, &self.opts, |p| self.sizes.get(p).bytes());

        self.parent_entries = match self.cwd.parent() {
            Some(p) => listing::read_dir(p, &self.opts).unwrap_or_default(),
            None => Vec::new(),
        };
        // La columna del padre se ordena con el mismo criterio y la misma
        // caché: si no, enseñaría un orden distinto del que tendrá esa misma
        // carpeta en cuanto se entre en ella.
        listing::sort_entries(&mut self.parent_entries, &self.opts, |p| self.sizes.get(p).bytes());
        self.parent_cursor = self
            .parent_entries
            .iter()
            .position(|e| e.path == self.cwd)
            .unwrap_or(0);

        // El cursor se ancla al path, no al índice: así reordenar por peso no
        // lo hace saltar de elemento.
        self.cursor = anterior
            .and_then(|p| self.filtered.iter().position(|i| self.entries[*i].path == p))
            .unwrap_or(0);
        self.clamp_cursor();
        self.update_preview();
        self.request_visible_sizes();
    }

    /// Espera a que termine la operación de archivo en vuelo, si la hay.
    pub fn join_op(&mut self) {
        if let Some(h) = self.op.take() {
            let _ = h.join();
        }
    }

    pub fn toast(&mut self, text: impl Into<String>, severity: Severity) {
        self.toast = Some(Toast { text: text.into(), severity, frames: TOAST_FRAMES });
    }

    /// Solo se piden los pesos de lo que se ve, más un margen. Entrar en una
    /// carpeta con quinientas subcarpetas no debe lanzar quinientos escaneos.
    pub fn request_visible_sizes(&mut self) {
        let inicio = self.cursor.saturating_sub(SIZE_MARGIN);
        let fin = (self.cursor + self.viewport + SIZE_MARGIN).min(self.filtered.len());
        let pendientes: Vec<PathBuf> = self.filtered[inicio.min(fin)..fin]
            .iter()
            .map(|i| &self.entries[*i])
            .filter(|e| e.is_dir())
            .map(|e| e.path.clone())
            .collect();
        self.sizes.request(&pendientes);
    }

    /// Reordena con el criterio actual dejando el cursor sobre el mismo
    /// elemento: la lista se reorganiza bajo el cursor, no al revés.
    fn resort(&mut self) {
        let anterior = self.selected().map(|e| e.path.clone());
        // Con un filtro de búsqueda activo, `filtered` es un subconjunto: se
        // guarda por path, porque reordenar `entries` invalida los índices, y
        // se vuelve a tender sobre el orden nuevo. Sin él, `s` con un filtro
        // puesto lo borraría, y basta con que llegue un peso tarde —el evento
        // `Size` reordena— para perderlo sin haber tocado ninguna tecla.
        let visibles: Option<HashSet<PathBuf>> =
            self.filter_active().then(|| self.visible_paths().into_iter().collect());

        listing::sort_entries(&mut self.entries, &self.opts, |p| self.sizes.get(p).bytes());

        let todos = 0..self.entries.len();
        self.filtered = match &visibles {
            Some(paths) => todos.filter(|i| paths.contains(&self.entries[*i].path)).collect(),
            None => todos.collect(),
        };
        if let Some(p) = anterior {
            self.select_path(&p);
        }
        self.clamp_cursor();
        self.update_preview();
        self.request_visible_sizes();
    }

    /// `true` si la columna central no es el listado completo en su orden
    /// natural, es decir: hay un filtro de búsqueda puesto.
    fn filter_active(&self) -> bool {
        self.filtered.iter().copied().ne(0..self.entries.len())
    }

    /// Los paths de la columna central, en el orden en que se ven. Es la
    /// forma estable de guardarla: los índices dejan de valer en cuanto
    /// `entries` se reordena.
    fn visible_paths(&self) -> Vec<PathBuf> {
        self.filtered.iter().filter_map(|i| self.entries.get(*i)).map(|e| e.path.clone()).collect()
    }

    /// Pone el cursor sobre `path` si sigue visible. Devuelve si lo encontró.
    fn select_path(&mut self, path: &Path) -> bool {
        let encontrado = self
            .filtered
            .iter()
            .position(|i| self.entries.get(*i).is_some_and(|e| e.path == path));
        if let Some(i) = encontrado {
            self.cursor = i;
        }
        encontrado.is_some()
    }

    fn set_cursor(&mut self, i: usize) {
        self.cursor = i;
        self.clamp_cursor();
        self.update_preview();
        self.request_visible_sizes();
    }

    fn clamp_cursor(&mut self) {
        let ultimo = self.filtered.len().saturating_sub(1);
        if self.cursor > ultimo {
            self.cursor = ultimo;
        }
    }

    fn mark_all(&mut self) {
        for i in &self.filtered {
            if let Some(e) = self.entries.get(*i) {
                self.marks.insert(e.path.clone());
            }
        }
    }

    /// Pide recalcular la vista previa del elemento bajo el cursor. No la
    /// calcula al instante: solo marca el momento de la petición, y es
    /// `on_event` quien la resuelve de verdad tras `PREVIEW_DEBOUNCE` sin
    /// que llegue una petición más reciente.
    fn update_preview(&mut self) {
        self.preview_pending_since = Some(Instant::now());
    }
}

/// Por qué no se pudo leer un directorio, en castellano: el texto que trae
/// `io::Error` lo escribe el sistema operativo y viene en inglés.
fn motivo_de(err: &std::io::Error) -> String {
    match err.kind() {
        std::io::ErrorKind::PermissionDenied => "permiso denegado",
        std::io::ErrorKind::NotFound => "ya no existe",
        std::io::ErrorKind::NotADirectory => "no es una carpeta",
        _ => "no se pudo leer",
    }
    .to_string()
}

/// El nombre de archivo, o la ruta entera si no lo tiene (la raíz).
fn nombre_de(path: &Path) -> String {
    match path.file_name() {
        Some(n) => n.to_string_lossy().to_string(),
        None => path.to_string_lossy().to_string(),
    }
}

/// Dónde arranca el cursor al renombrar: justo antes de la extensión, porque
/// renombrar casi siempre es cambiar el nombre y no el sufijo. Un punto en la
/// posición 0 no cuenta —«.gitignore» es un oculto, no una extensión sin
/// nombre—, así que ahí el cursor va al final.
fn cursor_antes_de_la_extension(nombre: &str) -> usize {
    match nombre.rfind('.') {
        Some(i) if i > 0 => i,
        _ => nombre.len(),
    }
}

/// «1 movido» / «3 movidos». El participio llega en plural y aquí se pasa a
/// singular quitándole la ese a su primera palabra, que es la que concuerda
/// («enviados a la Papelera» → «enviado a la Papelera»).
fn conteo(n: usize, plural: &str) -> String {
    if n != 1 {
        return format!("{n} {plural}");
    }
    let (primera, resto) = match plural.split_once(' ') {
        Some((p, r)) => (p, format!(" {r}")),
        None => (plural, String::new()),
    };
    format!("1 {}{resto}", primera.strip_suffix('s').unwrap_or(primera))
}

// `cursor` es un índice de BYTES dentro del buffer, y el modal parte el texto
// por ahí para dibujarlo: si cayera en medio de un carácter multibyte,
// `split_at` entraría en pánico y se llevaría por delante la terminal. Estas
// tres funciones son las únicas que lo mueven, y siempre por caracteres
// enteros.

fn insertar(buffer: &mut String, cursor: &mut usize, c: char) {
    let i = (*cursor).min(buffer.len());
    if !buffer.is_char_boundary(i) {
        return;
    }
    buffer.insert(i, c);
    *cursor = i + c.len_utf8();
}

fn borrar_atras(buffer: &mut String, cursor: &mut usize) {
    let i = (*cursor).min(buffer.len());
    if !buffer.is_char_boundary(i) {
        return;
    }
    let Some(anterior) = buffer[..i].chars().next_back() else { return };
    let inicio = i - anterior.len_utf8();
    buffer.remove(inicio);
    *cursor = inicio;
}

fn mover_izquierda(buffer: &str, cursor: &mut usize) {
    let i = (*cursor).min(buffer.len());
    if !buffer.is_char_boundary(i) {
        return;
    }
    if let Some(c) = buffer[..i].chars().next_back() {
        *cursor = i - c.len_utf8();
    }
}

fn mover_derecha(buffer: &str, cursor: &mut usize) {
    let i = (*cursor).min(buffer.len());
    if !buffer.is_char_boundary(i) {
        return;
    }
    if let Some(c) = buffer[i..].chars().next() {
        *cursor = i + c.len_utf8();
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
