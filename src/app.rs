//! Estado de la aplicación y traducción de eventos a mutaciones.
//!
//! El modo normal (navegar, marcar, ordenar) y el de búsqueda están completos.
//! Los modales (tarea 14) todavía no tienen mapa de teclas: hasta que lo
//! tengan, cualquier tecla los cierra para que la aplicación no se quede
//! atrapada en ellos.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::ListState;

use crate::event::AppEvent;
use crate::fs::entry::Entry;
use crate::fs::listing::{self, ListOptions, SortKey};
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
    pub icons: bool,
    /// Si es `false`, `enter()` no entrega los archivos a la aplicación por
    /// defecto del sistema. Los tests lo apagan: una suite no debe abrir
    /// ventanas en el escritorio de quien la ejecuta.
    pub open_files: bool,
    /// Contador para animar el spinner.
    pub frame: usize,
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
            icons,
            open_files: true,
            frame: 0,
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
                // Reordenar solo si cambió la clave de ordenación de ese path.
                // Los avisos de progreso llegan cada 100 ms por worker y no
                // aportan bytes (`bytes()` solo es `Some` en `Done`), así que
                // reordenar con cada uno sería reordenar la carpeta entera
                // decenas de veces por segundo para dejarla igual.
                if self.opts.sort == SortKey::Size && antes != state.bytes() {
                    self.resort();
                }
                Flow::Continue
            }
            AppEvent::SearchBatch { paths, done } => {
                // Solo se acumula mientras haya una búsqueda recursiva abierta:
                // los lotes rezagados de un recorrido ya cancelado —cancelar
                // levanta la bandera, pero el hilo aún puede tener un envío en
                // vuelo— no deben resucitar unos resultados que ya no existen.
                if let Mode::Search { query, results, cursor } = &mut self.mode
                    && query.is_recursive()
                {
                    results.paths.extend(paths);
                    results.done |= done;
                    results.truncated = results.paths.len() >= SEARCH_PATH_LIMIT;
                    // Lo que llega se puntúa contra la consulta actual: el
                    // listado crece ya ordenado por relevancia.
                    results.ranked = search::rank_paths(
                        &results.paths,
                        &self.cwd,
                        query.pattern(),
                        SEARCH_RANK_LIMIT,
                    );
                    *cursor = (*cursor).min(results.ranked.len().saturating_sub(1));
                }
                Flow::Continue
            }
            // TAREA 14: el progreso y el informe de las operaciones de archivo.
            AppEvent::OpProgress { .. } | AppEvent::OpDone { .. } => Flow::Continue,
            AppEvent::Tick => {
                self.frame = self.frame.wrapping_add(1);
                if let Some(t) = &mut self.toast {
                    t.frames = t.frames.saturating_sub(1);
                    if t.frames == 0 {
                        self.toast = None;
                    }
                }
                // Solo se recalcula si ha pasado el debounce desde la última
                // petición: mientras el cursor se sigue moviendo, cada nueva
                // petición reinicia `preview_pending_since` y esta rama no se
                // cumple, así que una ráfaga de teclas no dispara ni un solo
                // cálculo hasta que el cursor se asienta.
                if self.preview_pending_since.is_some_and(|since| since.elapsed() >= PREVIEW_DEBOUNCE) {
                    self.preview = match self.selected() {
                        Some(e) => preview::compute(e, &self.opts, self.viewport),
                        None => Preview::None,
                    };
                    self.preview_pending_since = None;
                }
                Flow::Continue
            }
        }
    }

    fn on_key(&mut self, k: KeyEvent) -> Flow {
        if matches!(self.mode, Mode::Search { .. }) {
            return self.on_key_search(k);
        }
        if !matches!(self.mode, Mode::Normal) {
            // TAREA 14: los modales traen su propio mapa de teclas. Hasta
            // entonces cualquier tecla los cierra, para que `?` no deje la
            // aplicación encerrada en la ayuda.
            self.mode = Mode::Normal;
            return Flow::Continue;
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

            _ => {}
        }
        Flow::Continue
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
    }

    /// Recalcula lo que se ve tras cada cambio de la consulta.
    fn refresh_search(&mut self) {
        let Mode::Search { query, results, cursor } = &mut self.mode else { return };
        *cursor = 0;
        if query.is_recursive() {
            // En memoria y nada más: `results.paths` ya está recogido.
            results.ranked =
                search::rank_paths(&results.paths, &self.cwd, query.pattern(), SEARCH_RANK_LIMIT);
            // La regla que sostiene toda la búsqueda recursiva: si el
            // recorrido ya está en marcha, escribir no vuelve a tocar el disco.
            if self.search.is_none() {
                self.search = Some(RecursiveSearch::start(
                    self.cwd.clone(),
                    self.opts.show_hidden,
                    self.tx.clone(),
                ));
            }
        } else {
            self.filtered = search::filter_local(&self.entries, query.pattern());
            self.cursor = 0;
            // Volver al alcance local invalida lo recogido: el recorrido que
            // lo llenaba se corta aquí y lo dejaría a medias. `Drop` levanta la
            // bandera de cancelación: nada de dejar un recorrido girando un
            // disco externo que ya no le importa a nadie.
            *results = SearchResults::default();
            self.search = None;
        }
        self.update_preview();
        self.request_visible_sizes();
    }

    /// `Enter`: el filtro local se queda puesto y la consulta se memoriza para
    /// `n` / `N`; un resultado recursivo lleva a su carpeta contenedora.
    fn accept_search(&mut self) {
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
            self.move_cursor(delta);
            return;
        }
        if let Mode::Search { results, cursor, .. } = &mut self.mode {
            let ultimo = results.ranked.len().saturating_sub(1) as isize;
            *cursor = (*cursor as isize).saturating_add(delta).clamp(0, ultimo) as usize;
        }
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

    /// Relee `cwd` y el padre, reconstruye el filtro y pide los pesos visibles.
    pub fn reload(&mut self) {
        let anterior = self.selected().map(|e| e.path.clone());
        // Un directorio ilegible es un caso normal, no un fallo: se queda vacío.
        self.entries = listing::read_dir(&self.cwd, &self.opts).unwrap_or_default();
        self.filtered = (0..self.entries.len()).collect();

        self.parent_entries = match self.cwd.parent() {
            Some(p) => listing::read_dir(p, &self.opts).unwrap_or_default(),
            None => Vec::new(),
        };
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
