# `fm` — Plan de implementación

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Construir `fm`, un gestor de archivos de terminal manejado por teclado que muestra el peso recursivo de cada carpeta calculado en segundo plano, con búsqueda fuzzy y operaciones de renombrar, mover y borrar siempre confirmadas.

**Architecture:** Tres capas sin ciclos: `fs/` es núcleo puro sin dependencia de terminal y testeable con `tempfile`; `ui/` solo lee estado y dibuja; `app.rs` es el único punto donde se traducen eventos a mutaciones. La tarea 1 crea **todo el esqueleto de tipos y firmas con cuerpos `todo!()`**, de modo que el proyecto compila desde el minuto cero y las tareas posteriores solo rellenan cuerpos en archivos disjuntos, sin bloquearse entre sí.

**Tech Stack:** Rust edition 2024 · ratatui 0.30.2 · crossterm 0.29 · crossbeam-channel · ignore · nucleo-matcher · trash · jiff · unicode-width

**Spec:** `docs/superpowers/specs/2026-07-29-file-manager-tui-design.md`

## Global Constraints

- **Toolchain:** Rust 1.96.1, edition 2024. macOS. El repositorio vive en `/Volumes/T9`, un volumen **exFAT**.
- **Cargo.toml ya está completo y fijado. Ninguna tarea salvo la 1 debe tocarlo.** Dependencias exactas: `ratatui 0.30.2`, `crossterm 0.29.0`, `crossbeam-channel 0.5.16`, `ignore 0.4.31`, `nucleo-matcher 0.3.1`, `trash 5.2.6`, `open 5.4.0`, `anyhow 1.0.104`, `thiserror 2.0.19`, `unicode-width 0.2.2`, `dirs 6.0.0`, `jiff 0.2.35`; dev: `tempfile 3.27.0`. El binario se llama `fm`.
- **Usa siempre `ratatui::crossterm`**, nunca el crate `crossterm` directamente, para que la versión no se desincronice del backend.
- **API verificada por sonda compilada.** Estas firmas son reales, no supuestas: `Layout::horizontal([...]).areas::<N>(area) -> [Rect; N]`, `Block::bordered().border_type(BorderType::Rounded).title(Line)`, `frame.render_stateful_widget(list, area, &mut state)`, `frame.area()`, `terminal.backend().buffer()` indexado con `buf[(x, y)].symbol()`, `ratatui::init()`/`ratatui::restore()`/`ratatui::DefaultTerminal`, `Padding::horizontal(1)`.
- **`std::io::ErrorKind::CrossesDevices` es estable** en esta toolchain. Se usa tal cual para detectar `EXDEV`; no metas `libc`.
- **`std::fs::DirEntry::metadata()` NO sigue enlaces simbólicos** (semántica `lstat`). Es la que hay que usar al recorrer.
- **Todo texto visible al usuario va en español**, con acentos correctos. Los identificadores de código, en inglés.
- **Nada de `unwrap()` ni `expect()` en rutas que dependan del sistema de archivos.** Un directorio ilegible es un caso normal, no un fallo del programa.
- **Commits:** si tu tarea corre en paralelo con otras, **no hagas commit**; deja los cambios en el árbol y repórtalo. El orquestador agrupa el commit al cerrar cada ola, para no colisionar en el índice de git. Las tareas secuenciales sí commitean.
- **Verificación:** `cargo test` y `cargo clippy --all-targets -- -D warnings` deben pasar limpios al terminar tu tarea.

---

## Contratos compartidos

Todo lo de esta sección lo crea la **Tarea 1**. Las demás tareas **rellenan cuerpos, nunca redefinen tipos**. Si tu tarea necesita un tipo de aquí, ya existe: impórtalo.

```rust
// ─────────────── src/fs/entry.rs ───────────────
pub enum EntryKind { Dir, File, Symlink { to_dir: bool, broken: bool } }

pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub kind: EntryKind,
    pub len: u64,                       // tamaño propio; en carpetas NO es el recursivo
    pub modified: Option<SystemTime>,
    pub mode: u32,
    pub hidden: bool,
    pub executable: bool,
}
impl Entry {
    pub fn from_dir_entry(d: &std::fs::DirEntry) -> std::io::Result<Entry>;
    pub fn from_path(path: &Path) -> std::io::Result<Entry>;
    pub fn is_dir(&self) -> bool;       // Dir, o Symlink { to_dir: true }
    pub fn extension(&self) -> String;  // en minúsculas, "" si no tiene
}

// ─────────────── src/fs/listing.rs ───────────────
pub enum SortKey { Name, Size, Modified, Kind }
impl SortKey {
    pub fn next(self) -> SortKey;       // Name → Size → Modified → Kind → Name
    pub fn label(self) -> &'static str; // "nombre" | "peso" | "fecha" | "tipo"
}
pub struct ListOptions { pub show_hidden: bool, pub sort: SortKey, pub reverse: bool }

pub fn read_dir(path: &Path, opts: &ListOptions) -> std::io::Result<Vec<Entry>>;
pub fn sort_entries(entries: &mut [Entry], opts: &ListOptions, size_of: impl Fn(&Path) -> Option<u64>);

// ─────────────── src/fs/format.rs ───────────────
pub fn size(bytes: u64) -> String;                  // "82 B" · "1.0 KB" · "4.2 MB" · "1.1 GB"
pub fn size_state(state: SizeState, frame: usize) -> String;
pub fn modified(t: Option<SystemTime>) -> String;   // "hoy 20:12" · "ayer 09:03" · "12 mar 2025"
pub fn mode(mode: u32) -> String;                   // "rw-r--r--"
pub fn truncate_left(s: &str, max: usize) -> String;
pub fn truncate_right(s: &str, max: usize) -> String;
pub fn tilde(path: &Path) -> String;                // /Users/x/p → ~/p

// ─────────────── src/fs/sizer.rs ───────────────
pub enum SizeState { Pending, Computing(u64), Done { bytes: u64, approx: bool }, Partial(u64), Failed }
impl SizeState { pub fn bytes(self) -> Option<u64>; }   // solo Done

pub struct SizeService { /* privado */ }
impl SizeService {
    pub fn new(threads: usize, tx: Sender<AppEvent>) -> SizeService;
    pub fn request(&self, paths: &[PathBuf]);
    pub fn bump_generation(&self);
    pub fn get(&self, path: &Path) -> SizeState;
    pub fn set(&self, path: &Path, state: SizeState);
    pub fn invalidate(&self, path: &Path);
    pub fn active_jobs(&self) -> usize;
}
pub fn dir_size(root: &Path, cancel: &dyn Fn() -> bool, progress: &mut dyn FnMut(u64)) -> (u64, bool);

// ─────────────── src/fs/search.rs ───────────────
pub const SEARCH_PATH_LIMIT: usize = 200_000;
pub struct Query { pub raw: String }
impl Query {
    pub fn new(raw: impl Into<String>) -> Query;
    pub fn is_recursive(&self) -> bool;  // empieza por '*'
    pub fn pattern(&self) -> &str;       // sin el '*'
    pub fn is_empty(&self) -> bool;      // pattern() vacío
}
pub fn filter_local(entries: &[Entry], pattern: &str) -> Vec<usize>;
pub fn rank_paths(paths: &[PathBuf], root: &Path, pattern: &str, limit: usize) -> Vec<PathBuf>;
pub struct RecursiveSearch { /* privado */ }
impl RecursiveSearch {
    pub fn start(root: PathBuf, show_hidden: bool, tx: Sender<AppEvent>) -> RecursiveSearch;
    pub fn cancel(&self);
}

// ─────────────── src/fs/ops.rs ───────────────
pub enum OpError { AlreadyExists(PathBuf), IntoOwnDescendant, NotFound(PathBuf), InvalidName(String), Io(std::io::Error) }
pub struct OpOutcome { pub path: PathBuf, pub error: Option<String> }
pub struct Progress<'a> { pub done: u64, pub total: u64, pub sink: &'a mut dyn FnMut(u64, u64) }
impl Progress<'_> { pub fn add(&mut self, bytes: u64); pub fn set(&mut self, done: u64); }

pub fn validate_name(name: &str) -> Result<(), OpError>;
pub fn rename(from: &Path, new_name: &str) -> Result<PathBuf, OpError>;
pub fn move_items(items: &[PathBuf], dest_dir: &Path, sink: &mut dyn FnMut(u64, u64)) -> Vec<OpOutcome>;
pub fn trash(items: &[PathBuf]) -> Vec<OpOutcome>;
pub fn delete_permanent(items: &[PathBuf]) -> Vec<OpOutcome>;
pub fn copy_tree(src: &Path, dst: &Path, p: &mut Progress) -> Result<(), OpError>;
pub fn is_descendant(child: &Path, ancestor: &Path) -> bool;

// ─────────────── src/event.rs ───────────────
pub enum AppEvent {
    Key(ratatui::crossterm::event::KeyEvent),
    Resize(u16, u16),
    Size { path: PathBuf, state: SizeState },
    SearchBatch { paths: Vec<PathBuf>, done: bool },
    OpProgress { done: u64, total: u64 },
    OpDone { outcomes: Vec<OpOutcome>, label: String },
    Tick,
}
pub struct Events { pub tx: Sender<AppEvent>, rx: Receiver<AppEvent> }
impl Events {
    pub fn new() -> Events;                 // arranca el hilo de teclado y el de tick (120 ms)
    pub fn next(&self) -> anyhow::Result<AppEvent>;
    pub fn try_next(&self) -> Option<AppEvent>;
}

// ─────────────── src/app.rs ───────────────
pub enum Flow { Continue, Quit }
pub enum Severity { Info, Warn, Danger }
pub enum PendingAction {
    Rename(PathBuf),
    Paste { items: Vec<PathBuf>, dest: PathBuf },
    Trash(Vec<PathBuf>),
    DeletePermanent(Vec<PathBuf>),
}
pub enum Modal {
    Confirm { title: String, body: Vec<String>, action: PendingAction, severity: Severity },
    Input { title: String, buffer: String, cursor: usize, action: PendingAction },
    TypeToConfirm { title: String, expected: String, buffer: String, action: PendingAction },
    Progress { label: String, done: u64, total: u64 },
    Report { title: String, lines: Vec<String>, scroll: u16 },
    Help,
}
pub struct SearchResults { pub paths: Vec<PathBuf>, pub ranked: Vec<PathBuf>, pub done: bool, pub truncated: bool }
pub enum Mode { Normal, Search { query: Query, results: SearchResults, cursor: usize }, Modal(Modal) }
pub struct Toast { pub text: String, pub severity: Severity, pub frames: u16 }
pub struct Cut { pub items: Vec<PathBuf>, pub origin: PathBuf }

pub struct App {
    pub cwd: PathBuf,
    pub entries: Vec<Entry>,
    pub filtered: Vec<usize>,      // índices de `entries` visibles; sin filtro, 0..len
    pub cursor: usize,             // índice dentro de `filtered`
    pub list_state: ListState,
    pub parent_entries: Vec<Entry>,
    pub parent_cursor: usize,
    pub preview: Preview,
    pub marks: HashSet<PathBuf>,
    pub clipboard: Option<Cut>,
    pub mode: Mode,
    pub sizes: SizeService,
    pub opts: ListOptions,
    pub toast: Option<Toast>,
    pub last_query: Option<String>,
    pub search: Option<RecursiveSearch>,
    pub icons: bool,
    pub frame: usize,              // contador para animar el spinner
    pub viewport: usize,           // filas visibles de la columna central
    pub tx: Sender<AppEvent>,
}
impl App {
    pub fn new(cwd: PathBuf, icons: bool, tx: Sender<AppEvent>) -> anyhow::Result<App>;
    pub fn on_event(&mut self, ev: AppEvent) -> Flow;
    pub fn selected(&self) -> Option<&Entry>;
    pub fn targets(&self) -> Vec<PathBuf>;   // marcados, o el del cursor si no hay marcas
    pub fn move_cursor(&mut self, delta: isize);
    pub fn enter(&mut self);
    pub fn leave(&mut self);
    pub fn goto(&mut self, dir: PathBuf);
    pub fn reload(&mut self);
    pub fn toast(&mut self, text: impl Into<String>, severity: Severity);
    pub fn request_visible_sizes(&mut self);
}

// ─────────────── src/ui/theme.rs ───────────────
pub const SPINNER: [&str; 10];
pub fn entry_style(e: &Entry, marked: bool) -> Style;
pub fn size_style(bytes: Option<u64>) -> Style;
pub fn border_style(focused: bool) -> Style;
pub fn title_style(focused: bool) -> Style;
pub fn severity_style(s: Severity) -> Style;
pub fn icon(e: &Entry, nerd: bool) -> &'static str;

// ─────────────── src/ui/preview.rs ───────────────
pub enum Preview { None, Dir(Vec<Entry>), Text(Vec<String>), Binary { kind: String }, Empty, Denied }
pub fn compute(entry: &Entry, opts: &ListOptions, max_lines: usize) -> Preview;
pub fn render_preview(frame: &mut Frame, area: Rect, app: &App);

// ─────────────── src/ui/{mod,panes,statusbar,modal}.rs ───────────────
pub fn render(frame: &mut Frame, app: &mut App);              // ui/mod.rs
pub fn render_panes(frame: &mut Frame, area: Rect, app: &mut App);
pub fn render_statusbar(frame: &mut Frame, area: Rect, app: &App);
pub fn render_modal(frame: &mut Frame, area: Rect, modal: &Modal);
pub fn centered(area: Rect, w: u16, h: u16) -> Rect;           // ui/modal.rs
```

## Olas de ejecución

| Ola | Tareas | Paralelo | Archivos tocados (disjuntos) |
|---|---|---|---|
| 0 | 1 | no | esqueleto entero |
| A | 2, 3, 4, 5 | **4 agentes** | `format.rs` · `entry.rs`+`listing.rs` · `ops.rs` · `theme.rs` |
| B | 6, 7 | **2 agentes** | `sizer.rs` · `search.rs` |
| C | 8 | no | `app.rs` |
| D | 9, 10, 11, 12 | **4 agentes** | `panes.rs` · `preview.rs` · `statusbar.rs` · `modal.rs` |
| E | 13, 14, 15 | no | `app.rs`, `main.rs`, `README.md` |

---

## Task 1: Esqueleto compilable con toda la superficie de API

**Files:**
- Modify: `Cargo.toml` (solo si falta algo de Global Constraints)
- Create: `src/main.rs`, `src/app.rs`, `src/event.rs`
- Create: `src/fs/mod.rs`, `src/fs/entry.rs`, `src/fs/listing.rs`, `src/fs/format.rs`, `src/fs/sizer.rs`, `src/fs/search.rs`, `src/fs/ops.rs`
- Create: `src/ui/mod.rs`, `src/ui/theme.rs`, `src/ui/panes.rs`, `src/ui/preview.rs`, `src/ui/statusbar.rs`, `src/ui/modal.rs`

**Interfaces:**
- Consumes: nada.
- Produces: **todos los tipos y firmas de la sección «Contratos compartidos»**, con `todo!()` en los cuerpos que no se implementan aquí. Esta tarea es el contrato del que dependen todas las demás.

Lo que sí queda **implementado de verdad** en esta tarea: `event.rs` entero, el guard de terminal y el panic hook de `main.rs`, `ui/mod.rs::render` (que solo delega), y lo mínimo de `App` para que la aplicación arranque, dibuje un marco vacío y salga con `q`.

- [ ] **Step 1: Declarar los módulos y el guard de terminal**

`src/main.rs`:

```rust
mod app;
mod event;
mod fs;
mod ui;

use std::panic;
use std::path::PathBuf;

use anyhow::Result;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::KeyCode;

use crate::app::{App, Flow};
use crate::event::{AppEvent, Events};

/// Restaura la terminal pase lo que pase. Sin esto, un panic deja la shell inutilizable.
struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

fn main() -> Result<()> {
    let icons = std::env::args().any(|a| a == "--icons");
    let start = std::env::args()
        .find(|a| !a.starts_with("--"))
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or(std::env::current_dir()?);

    // El hook corre ANTES de desenrollar, así que primero devolvemos la terminal
    // a su estado normal y solo después dejamos que el panic se imprima.
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        ratatui::restore();
        previous(info);
    }));

    let terminal = ratatui::init();
    let _guard = TerminalGuard;
    let result = run(terminal, start, icons);
    drop(_guard);
    result
}

fn run(mut terminal: DefaultTerminal, start: PathBuf, icons: bool) -> Result<()> {
    let events = Events::new();
    let mut app = App::new(start, icons, events.tx.clone())?;

    loop {
        terminal.draw(|frame| ui::render(frame, &mut app))?;

        // Bloquea hasta el primer evento y luego drena la ráfaga, para no
        // redibujar una vez por cada tecla o por cada mensaje de los workers.
        let mut flow = app.on_event(events.next()?);
        while let Some(ev) = events.try_next() {
            if matches!(app.on_event(ev), Flow::Quit) {
                flow = Flow::Quit;
            }
        }
        if matches!(flow, Flow::Quit) {
            return Ok(());
        }
    }
}
```

- [ ] **Step 2: Implementar el canal unificado de eventos**

`src/event.rs`:

```rust
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, unbounded};
use ratatui::crossterm::event::{self, Event, KeyEvent, KeyEventKind};

use crate::fs::ops::OpOutcome;
use crate::fs::sizer::SizeState;

pub enum AppEvent {
    Key(KeyEvent),
    Resize(u16, u16),
    Size { path: PathBuf, state: SizeState },
    SearchBatch { paths: Vec<PathBuf>, done: bool },
    OpProgress { done: u64, total: u64 },
    OpDone { outcomes: Vec<OpOutcome>, label: String },
    Tick,
}

pub struct Events {
    pub tx: Sender<AppEvent>,
    rx: Receiver<AppEvent>,
}

impl Events {
    pub fn new() -> Events {
        let (tx, rx) = unbounded();

        let keys = tx.clone();
        thread::spawn(move || {
            loop {
                match event::read() {
                    // Sin el filtro de Press, cada tecla llega dos veces en las
                    // terminales que reportan también el Release.
                    Ok(Event::Key(k)) if k.kind == KeyEventKind::Press => {
                        if keys.send(AppEvent::Key(k)).is_err() {
                            break;
                        }
                    }
                    Ok(Event::Resize(w, h)) => {
                        if keys.send(AppEvent::Resize(w, h)).is_err() {
                            break;
                        }
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        });

        let ticks = tx.clone();
        thread::spawn(move || {
            while ticks.send(AppEvent::Tick).is_ok() {
                thread::sleep(Duration::from_millis(120));
            }
        });

        Events { tx, rx }
    }

    pub fn next(&self) -> anyhow::Result<AppEvent> {
        Ok(self.rx.recv()?)
    }

    pub fn try_next(&self) -> Option<AppEvent> {
        self.rx.try_recv().ok()
    }
}
```

- [ ] **Step 3: Crear los stubs de `fs/` y `ui/`**

Crea cada archivo con **exactamente** los tipos de «Contratos compartidos», derives razonables (`Debug`, `Clone`, `Copy` donde aplique, `PartialEq`/`Eq` en enums de datos) y `todo!()` en los cuerpos. `src/fs/mod.rs` contiene solo:

```rust
pub mod entry;
pub mod format;
pub mod listing;
pub mod ops;
pub mod search;
pub mod sizer;
```

y `src/ui/mod.rs`:

```rust
pub mod modal;
pub mod panes;
pub mod preview;
pub mod statusbar;
pub mod theme;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout};

use crate::app::{App, Mode};

pub fn render(frame: &mut Frame, app: &mut App) {
    let [body, status] =
        Layout::vertical([Constraint::Min(3), Constraint::Length(2)]).areas(frame.area());

    app.viewport = body.height.saturating_sub(2) as usize;

    panes::render_panes(frame, body, app);
    statusbar::render_statusbar(frame, status, app);

    if let Mode::Modal(modal) = &app.mode {
        modal::render_modal(frame, frame.area(), modal);
    }
}
```

Marca los stubs con `#[allow(unused_variables, dead_code)]` a nivel de módulo donde haga falta para que `cargo build` salga limpio.

- [ ] **Step 4: Implementar el mínimo de `App` para que arranque**

En `src/app.rs`, `App::new` lee el directorio con `listing::read_dir` (que todavía es `todo!()`, así que de momento inicializa `entries: Vec::new()` y deja un `// TAREA 8` marcando dónde va), y `on_event` solo reconoce salir:

```rust
impl App {
    pub fn on_event(&mut self, ev: AppEvent) -> Flow {
        match ev {
            AppEvent::Key(k) => match k.code {
                KeyCode::Char('q') | KeyCode::Esc => Flow::Quit,
                _ => Flow::Continue,
            },
            AppEvent::Tick => {
                self.frame = self.frame.wrapping_add(1);
                Flow::Continue
            }
            _ => Flow::Continue,
        }
    }
}
```

- [ ] **Step 5: Verificar que compila y arranca**

```bash
cargo build 2>&1 | tail -20
cargo clippy --all-targets -- -D warnings 2>&1 | tail -20
```

Esperado: cero errores y cero warnings. Comprobación manual de que la terminal se restaura:

```bash
printf 'q' | cargo run --quiet ; echo "exit=$? terminal viva"
```

- [ ] **Step 6: Commit**

```bash
git add -A
git commit -m "feat: esqueleto de fm con guard de terminal y canal de eventos"
```

---

## Task 2: Formateo de tamaños, fechas y truncado

**Files:**
- Modify: `src/fs/format.rs` (tests inline en el mismo archivo)

**Interfaces:**
- Consumes: `SizeState` de `crate::fs::sizer` (ya definido por la Tarea 1) y `SPINNER` de `crate::ui::theme`.
- Produces: `size`, `size_state`, `modified`, `mode`, `truncate_left`, `truncate_right`, `tilde`, tal como aparecen en Contratos compartidos. Las tareas 9, 10 y 11 los consumen.

**Paralela con:** 3, 4, 5. **No hagas commit.**

- [ ] **Step 1: Escribir los tests que fallan**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatea_tamanos_con_una_decimal_solo_por_debajo_de_diez() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(82), "82 B");
        assert_eq!(size(1023), "1023 B");
        assert_eq!(size(1024), "1.0 KB");
        assert_eq!(size(12_345), "12 KB");
        assert_eq!(size(4_404_019), "4.2 MB");
        assert_eq!(size(1_181_116_006), "1.1 GB");
    }

    #[test]
    fn trunca_por_la_izquierda_respetando_el_ancho_visual() {
        assert_eq!(truncate_left("/Users/juan/proyectos", 21), "/Users/juan/proyectos");
        assert_eq!(truncate_left("/Users/juan/proyectos", 10), "…proyectos");
        // Un CJK ocupa dos celdas: cuatro caracteres más la elipsis son nueve.
        assert_eq!(truncate_right("日本語のファイル.txt", 9), "日本語の…");
    }

    #[test]
    fn formatea_permisos_unix() {
        assert_eq!(mode(0o100644), "rw-r--r--");
        assert_eq!(mode(0o040755), "rwxr-xr-x");
    }

    #[test]
    fn el_estado_de_tamano_distingue_calculado_de_parcial_y_aproximado() {
        assert_eq!(size_state(SizeState::Done { bytes: 82, approx: false }, 0), "82 B");
        assert_eq!(size_state(SizeState::Done { bytes: 82, approx: true }, 0), "~82 B");
        assert_eq!(size_state(SizeState::Partial(1024), 0), ">1.0 KB");
        assert_eq!(size_state(SizeState::Failed, 0), "—");
        assert!(size_state(SizeState::Computing(1024), 3).ends_with("1.0 KB"));
    }
}
```

- [ ] **Step 2: Verificar que fallan**

Run: `cargo test fs::format 2>&1 | tail -20`
Esperado: FAIL, los cuerpos son `todo!()`.

- [ ] **Step 3: Implementar**

```rust
use std::path::Path;
use std::time::SystemTime;

use jiff::{Timestamp, Zoned};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::fs::sizer::SizeState;
use crate::ui::theme::SPINNER;

pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value < 10.0 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}

pub fn size_state(state: SizeState, frame: usize) -> String {
    match state {
        SizeState::Pending => "·".to_string(),
        SizeState::Computing(bytes) => {
            let spin = SPINNER[frame % SPINNER.len()];
            format!("{spin} {}", size(bytes))
        }
        SizeState::Done { bytes, approx } => {
            if approx {
                format!("~{}", size(bytes))
            } else {
                size(bytes)
            }
        }
        SizeState::Partial(bytes) => format!(">{}", size(bytes)),
        SizeState::Failed => "—".to_string(),
    }
}

pub fn modified(t: Option<SystemTime>) -> String {
    let Some(t) = t else { return "—".to_string() };
    let Ok(ts) = Timestamp::try_from(t) else {
        return "—".to_string();
    };
    let zoned = ts.to_zoned(jiff::tz::TimeZone::system());
    let now = Zoned::now();
    let dias = now.date().since(zoned.date()).map(|s| s.get_days()).unwrap_or(0);
    match dias {
        0 => format!("hoy {}", zoned.strftime("%H:%M")),
        1 => format!("ayer {}", zoned.strftime("%H:%M")),
        2..=6 => format!("hace {dias} días"),
        _ => zoned.strftime("%d %b %Y").to_string(),
    }
}

pub fn mode(mode: u32) -> String {
    let bits = mode & 0o777;
    let mut out = String::with_capacity(9);
    for shift in [6, 3, 0] {
        let g = (bits >> shift) & 0o7;
        out.push(if g & 0b100 != 0 { 'r' } else { '-' });
        out.push(if g & 0b010 != 0 { 'w' } else { '-' });
        out.push(if g & 0b001 != 0 { 'x' } else { '-' });
    }
    out
}

pub fn truncate_left(s: &str, max: usize) -> String {
    if s.width() <= max {
        return s.to_string();
    }
    if max <= 1 {
        return "…".to_string();
    }
    let budget = max - 1;
    let mut w = 0;
    let mut taken = String::new();
    for ch in s.chars().rev() {
        let cw = ch.width().unwrap_or(0);
        if w + cw > budget {
            break;
        }
        taken.push(ch);
        w += cw;
    }
    let tail: String = taken.chars().rev().collect();
    format!("…{tail}")
}

pub fn truncate_right(s: &str, max: usize) -> String {
    if s.width() <= max {
        return s.to_string();
    }
    if max <= 1 {
        return "…".to_string();
    }
    let budget = max - 1;
    let mut w = 0;
    let mut out = String::new();
    for ch in s.chars() {
        let cw = ch.width().unwrap_or(0);
        if w + cw > budget {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}

pub fn tilde(path: &Path) -> String {
    let text = path.to_string_lossy().to_string();
    match dirs::home_dir() {
        Some(home) => match path.strip_prefix(&home) {
            Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => text,
        },
        None => text,
    }
}
```

- [ ] **Step 4: Verificar que pasan**

Run: `cargo test fs::format 2>&1 | tail -20`
Esperado: `test result: ok. 4 passed`

Run: `cargo clippy --all-targets -- -D warnings 2>&1 | tail -10`
Esperado: sin warnings.

- [ ] **Step 5: Reportar sin commitear**

Tarea paralela: deja los cambios en el árbol y reporta qué tests pasan. El orquestador commitea la ola.

---

## Task 3: Entradas de directorio, listado y ordenación

**Files:**
- Modify: `src/fs/entry.rs`, `src/fs/listing.rs` (tests inline)

**Interfaces:**
- Consumes: nada de otras tareas.
- Produces: `Entry`, `EntryKind`, `Entry::from_dir_entry`, `Entry::from_path`, `Entry::is_dir`, `Entry::extension`, `SortKey`, `ListOptions`, `read_dir`, `sort_entries`. Los consumen las tareas 7, 8, 9, 10, 11.

**Paralela con:** 2, 4, 5. **No hagas commit.**

- [ ] **Step 1: Escribir los tests que fallan**

En `src/fs/listing.rs`:

```rust
#[cfg(test)]
mod tests {
    use std::fs;
    use tempfile::TempDir;
    use super::*;

    fn arbol() -> TempDir {
        let d = TempDir::new().unwrap();
        fs::create_dir(d.path().join("zeta")).unwrap();
        fs::create_dir(d.path().join("alfa")).unwrap();
        fs::write(d.path().join("medio.txt"), vec![b'x'; 500]).unwrap();
        fs::write(d.path().join("grande.bin"), vec![b'x'; 5000]).unwrap();
        fs::write(d.path().join(".oculto"), b"x").unwrap();
        fs::write(d.path().join("._sidecar"), b"x").unwrap();
        fs::write(d.path().join(".DS_Store"), b"x").unwrap();
        d
    }

    fn nombres(v: &[Entry]) -> Vec<&str> {
        v.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn oculta_los_puntos_y_el_ruido_de_macos_por_defecto() {
        let d = arbol();
        let opts = ListOptions::default();
        let v = read_dir(d.path(), &opts).unwrap();
        assert_eq!(nombres(&v), vec!["alfa", "zeta", "grande.bin", "medio.txt"]);
    }

    #[test]
    fn muestra_los_ocultos_cuando_se_pide() {
        let d = arbol();
        let opts = ListOptions { show_hidden: true, ..Default::default() };
        let v = read_dir(d.path(), &opts).unwrap();
        assert!(v.iter().any(|e| e.name == ".DS_Store"));
        assert!(v.iter().any(|e| e.name == "._sidecar"));
        assert_eq!(v.len(), 7);
    }

    #[test]
    fn las_carpetas_van_primero_incluso_al_invertir() {
        let d = arbol();
        let opts = ListOptions { reverse: true, ..Default::default() };
        let v = read_dir(d.path(), &opts).unwrap();
        assert!(v[0].is_dir() && v[1].is_dir());
        assert_eq!(nombres(&v), vec!["zeta", "alfa", "medio.txt", "grande.bin"]);
    }

    #[test]
    fn ordena_por_peso_dejando_al_final_lo_que_aun_no_se_ha_calculado() {
        let d = arbol();
        let opts = ListOptions { sort: SortKey::Size, ..Default::default() };
        let mut v = read_dir(d.path(), &opts).unwrap();
        // "alfa" tiene peso conocido, "zeta" todavía no: alfa debe ir antes.
        let alfa = d.path().join("alfa");
        sort_entries(&mut v, &opts, |p| if p == alfa { Some(9_000) } else { None });
        assert_eq!(nombres(&v), vec!["alfa", "zeta", "grande.bin", "medio.txt"]);
    }

    #[test]
    fn no_sigue_los_enlaces_simbolicos_al_clasificar() {
        let d = TempDir::new().unwrap();
        fs::create_dir(d.path().join("destino")).unwrap();
        std::os::unix::fs::symlink(d.path().join("destino"), d.path().join("enlace")).unwrap();
        let v = read_dir(d.path(), &ListOptions::default()).unwrap();
        let enlace = v.iter().find(|e| e.name == "enlace").unwrap();
        assert!(matches!(enlace.kind, EntryKind::Symlink { to_dir: true, broken: false }));
    }
}
```

- [ ] **Step 2: Verificar que fallan**

Run: `cargo test fs::listing 2>&1 | tail -20`
Esperado: FAIL con `not yet implemented`.

- [ ] **Step 3: Implementar `entry.rs`**

```rust
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Dir,
    File,
    Symlink { to_dir: bool, broken: bool },
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub kind: EntryKind,
    pub len: u64,
    pub modified: Option<SystemTime>,
    pub mode: u32,
    pub hidden: bool,
    pub executable: bool,
}

impl Entry {
    pub fn from_dir_entry(d: &std::fs::DirEntry) -> std::io::Result<Entry> {
        // DirEntry::metadata usa semántica lstat: no sigue el enlace.
        let md = d.metadata()?;
        Entry::build(d.path(), md)
    }

    pub fn from_path(path: &Path) -> std::io::Result<Entry> {
        let md = std::fs::symlink_metadata(path)?;
        Entry::build(path.to_path_buf(), md)
    }

    fn build(path: PathBuf, md: std::fs::Metadata) -> std::io::Result<Entry> {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string());

        let ft = md.file_type();
        let kind = if ft.is_symlink() {
            // Resolver a dónde apunta requiere seguirlo explícitamente.
            match std::fs::metadata(&path) {
                Ok(target) => EntryKind::Symlink { to_dir: target.is_dir(), broken: false },
                Err(_) => EntryKind::Symlink { to_dir: false, broken: true },
            }
        } else if ft.is_dir() {
            EntryKind::Dir
        } else {
            EntryKind::File
        };

        let mode = md.permissions().mode();
        Ok(Entry {
            hidden: name.starts_with('.'),
            executable: matches!(kind, EntryKind::File) && mode & 0o111 != 0,
            name,
            path,
            kind,
            len: md.len(),
            modified: md.modified().ok(),
            mode,
        })
    }

    pub fn is_dir(&self) -> bool {
        matches!(self.kind, EntryKind::Dir | EntryKind::Symlink { to_dir: true, .. })
    }

    pub fn extension(&self) -> String {
        Path::new(&self.name)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    }
}
```

Nota: `hidden` con `starts_with('.')` ya cubre `.DS_Store` y los sidecars `._*` del exFAT del T9; no hace falta un caso especial, pero el test lo fija para que nadie lo rompa.

- [ ] **Step 4: Implementar `listing.rs`**

```rust
use std::cmp::Ordering;
use std::path::Path;

use crate::fs::entry::Entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Modified,
    Kind,
}

impl SortKey {
    pub fn next(self) -> SortKey {
        match self {
            SortKey::Name => SortKey::Size,
            SortKey::Size => SortKey::Modified,
            SortKey::Modified => SortKey::Kind,
            SortKey::Kind => SortKey::Name,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SortKey::Name => "nombre",
            SortKey::Size => "peso",
            SortKey::Modified => "fecha",
            SortKey::Kind => "tipo",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ListOptions {
    pub show_hidden: bool,
    pub sort: SortKey,
    pub reverse: bool,
}

pub fn read_dir(path: &Path, opts: &ListOptions) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for dirent in std::fs::read_dir(path)? {
        // Una entrada ilegible se salta: es un caso normal, no un fallo.
        let Ok(dirent) = dirent else { continue };
        let Ok(entry) = Entry::from_dir_entry(&dirent) else { continue };
        if entry.hidden && !opts.show_hidden {
            continue;
        }
        out.push(entry);
    }
    sort_entries(&mut out, opts, |_| None);
    Ok(out)
}

fn name_cmp(a: &str, b: &str) -> Ordering {
    a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b))
}

pub fn sort_entries(entries: &mut [Entry], opts: &ListOptions, size_of: impl Fn(&Path) -> Option<u64>) {
    entries.sort_by(|a, b| {
        // Las carpetas van siempre primero, y esto NO se invierte con `reverse`.
        let by_kind = b.is_dir().cmp(&a.is_dir());
        if by_kind != Ordering::Equal {
            return by_kind;
        }

        let ord = match opts.sort {
            SortKey::Name => name_cmp(&a.name, &b.name),
            SortKey::Modified => b.modified.cmp(&a.modified),
            SortKey::Kind => a.extension().cmp(&b.extension()).then_with(|| name_cmp(&a.name, &b.name)),
            SortKey::Size => {
                let sa = if a.is_dir() { size_of(&a.path) } else { Some(a.len) };
                let sb = if b.is_dir() { size_of(&b.path) } else { Some(b.len) };
                match (sa, sb) {
                    (Some(x), Some(y)) => y.cmp(&x),
                    // Lo que todavía no se ha calculado va al final.
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => name_cmp(&a.name, &b.name),
                }
            }
        };

        if opts.reverse { ord.reverse() } else { ord }
    });
}
```

- [ ] **Step 5: Verificar que pasan**

Run: `cargo test fs:: 2>&1 | tail -20`
Esperado: los cinco tests de `listing` en verde.

Run: `cargo clippy --all-targets -- -D warnings 2>&1 | tail -10`

- [ ] **Step 6: Reportar sin commitear**

---

## Task 4: Operaciones de archivo

**Files:**
- Modify: `src/fs/ops.rs` (tests inline)

**Interfaces:**
- Consumes: nada de otras tareas. **`tree_bytes` se implementa privado aquí**, sin llamar a `sizer::dir_size`: son requisitos distintos (aquí no hace falta cancelación) y así esta tarea no se bloquea con la 6.
- Produces: `OpError`, `OpOutcome`, `Progress`, `validate_name`, `rename`, `move_items`, `trash`, `delete_permanent`, `copy_tree`, `is_descendant`. Los consume la tarea 14.

**Paralela con:** 2, 3, 5. **No hagas commit.**

- [ ] **Step 1: Escribir los tests que fallan**

```rust
#[cfg(test)]
mod tests {
    use std::fs;
    use tempfile::TempDir;
    use super::*;

    #[test]
    fn rechaza_nombres_invalidos() {
        assert!(validate_name("").is_err());
        assert!(validate_name(".").is_err());
        assert!(validate_name("..").is_err());
        assert!(validate_name("a/b").is_err());
        assert!(validate_name("normal.txt").is_ok());
    }

    #[test]
    fn renombrar_rechaza_si_el_destino_ya_existe() {
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("a.txt"), b"a").unwrap();
        fs::write(d.path().join("b.txt"), b"b").unwrap();
        let err = rename(&d.path().join("a.txt"), "b.txt").unwrap_err();
        assert!(matches!(err, OpError::AlreadyExists(_)));
    }

    #[test]
    fn renombrar_solo_la_capitalizacion_funciona_en_sistemas_insensibles() {
        // APFS y exFAT son insensibles a mayúsculas: sin el paso por un
        // temporal, este rename sería un no-op silencioso.
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("foo.txt"), b"x").unwrap();
        let nuevo = rename(&d.path().join("foo.txt"), "FOO.txt").unwrap();
        let leidos: Vec<String> = fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(leidos, vec!["FOO.txt"]);
        assert!(nuevo.ends_with("FOO.txt"));
    }

    #[test]
    fn no_deja_mover_una_carpeta_dentro_de_si_misma() {
        let d = TempDir::new().unwrap();
        let padre = d.path().join("padre");
        let hijo = padre.join("hijo");
        fs::create_dir_all(&hijo).unwrap();
        let out = move_items(&[padre.clone()], &hijo, &mut |_, _| {});
        assert!(out[0].error.is_some());
        assert!(padre.exists(), "el origen no se ha tocado");
    }

    #[test]
    fn copy_tree_replica_el_arbol_entero_y_reporta_bytes() {
        let d = TempDir::new().unwrap();
        let src = d.path().join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), vec![b'x'; 100]).unwrap();
        fs::write(src.join("sub/b.txt"), vec![b'y'; 200]).unwrap();

        let mut visto = 0u64;
        let mut sink = |done: u64, _total: u64| visto = done;
        let mut p = Progress { done: 0, total: 300, sink: &mut sink };
        copy_tree(&src, &d.path().join("dst"), &mut p).unwrap();

        assert_eq!(fs::read(d.path().join("dst/a.txt")).unwrap().len(), 100);
        assert_eq!(fs::read(d.path().join("dst/sub/b.txt")).unwrap().len(), 200);
        assert_eq!(visto, 300);
    }

    #[test]
    fn mover_dentro_del_mismo_volumen_conserva_el_contenido() {
        let d = TempDir::new().unwrap();
        let destino = d.path().join("destino");
        fs::create_dir(&destino).unwrap();
        fs::write(d.path().join("a.txt"), b"hola").unwrap();

        let out = move_items(&[d.path().join("a.txt")], &destino, &mut |_, _| {});
        assert!(out[0].error.is_none(), "{:?}", out[0].error);
        assert!(!d.path().join("a.txt").exists());
        assert_eq!(fs::read(destino.join("a.txt")).unwrap(), b"hola");
    }

    #[test]
    fn detecta_descendencia() {
        let d = TempDir::new().unwrap();
        let hijo = d.path().join("a/b");
        fs::create_dir_all(&hijo).unwrap();
        assert!(is_descendant(&hijo, d.path()));
        assert!(is_descendant(d.path(), d.path()));
        assert!(!is_descendant(d.path(), &hijo));
    }

    #[test]
    fn borrado_permanente_elimina_de_verdad() {
        let d = TempDir::new().unwrap();
        let f = d.path().join("a.txt");
        fs::write(&f, b"x").unwrap();
        let out = delete_permanent(&[f.clone()]);
        assert!(out[0].error.is_none());
        assert!(!f.exists());
    }
}
```

- [ ] **Step 2: Verificar que fallan**

Run: `cargo test fs::ops 2>&1 | tail -20`
Esperado: FAIL con `not yet implemented`.

- [ ] **Step 3: Implementar**

```rust
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum OpError {
    #[error("«{0}» ya existe")]
    AlreadyExists(PathBuf),
    #[error("no se puede mover una carpeta dentro de sí misma")]
    IntoOwnDescendant,
    #[error("no existe: {0}")]
    NotFound(PathBuf),
    #[error("nombre inválido: «{0}»")]
    InvalidName(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct OpOutcome {
    pub path: PathBuf,
    pub error: Option<String>,
}

/// Acumulador de progreso. Existe para que copiar un árbol pueda reportar
/// bytes sin que cada nivel de recursión tenga que capturar closures anidadas.
pub struct Progress<'a> {
    pub done: u64,
    pub total: u64,
    pub sink: &'a mut dyn FnMut(u64, u64),
}

impl Progress<'_> {
    pub fn add(&mut self, bytes: u64) {
        self.set(self.done + bytes);
    }

    pub fn set(&mut self, done: u64) {
        self.done = done;
        let (d, t) = (self.done, self.total);
        (self.sink)(d, t);
    }
}

pub fn validate_name(name: &str) -> Result<(), OpError> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\0') {
        return Err(OpError::InvalidName(name.to_string()));
    }
    Ok(())
}

pub fn rename(from: &Path, new_name: &str) -> Result<PathBuf, OpError> {
    validate_name(new_name)?;
    if !from.exists() {
        return Err(OpError::NotFound(from.to_path_buf()));
    }
    let parent = from.parent().ok_or_else(|| OpError::NotFound(from.to_path_buf()))?;
    let to = parent.join(new_name);

    let old_name = from.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    if old_name == new_name {
        return Ok(to);
    }

    // En APFS y exFAT «Foo» y «foo» son el mismo archivo, así que `to.exists()`
    // daría un falso positivo y el rename directo sería un no-op.
    let solo_capitalizacion = old_name.to_lowercase() == new_name.to_lowercase();

    if solo_capitalizacion {
        let tmp = parent.join(format!(".fm-rename-{}", std::process::id()));
        std::fs::rename(from, &tmp)?;
        std::fs::rename(&tmp, &to)?;
    } else {
        if to.exists() {
            return Err(OpError::AlreadyExists(to));
        }
        std::fs::rename(from, &to)?;
    }
    Ok(to)
}

pub fn is_descendant(child: &Path, ancestor: &Path) -> bool {
    let c = child.canonicalize().unwrap_or_else(|_| child.to_path_buf());
    let a = ancestor.canonicalize().unwrap_or_else(|_| ancestor.to_path_buf());
    c.starts_with(&a)
}

fn tree_bytes(path: &Path) -> u64 {
    let Ok(md) = std::fs::symlink_metadata(path) else { return 0 };
    if md.file_type().is_symlink() {
        return 0;
    }
    if !md.is_dir() {
        return md.len();
    }
    let Ok(rd) = std::fs::read_dir(path) else { return 0 };
    rd.filter_map(|e| e.ok()).map(|e| tree_bytes(&e.path())).sum()
}

pub fn copy_tree(src: &Path, dst: &Path, p: &mut Progress) -> Result<(), OpError> {
    let md = std::fs::symlink_metadata(src)?;

    if md.file_type().is_symlink() {
        let target = std::fs::read_link(src)?;
        std::os::unix::fs::symlink(target, dst)?;
        return Ok(());
    }

    if md.is_dir() {
        std::fs::create_dir_all(dst)?;
        for e in std::fs::read_dir(src)? {
            let e = e?;
            copy_tree(&e.path(), &dst.join(e.file_name()), p)?;
        }
        // En exFAT esto puede no aplicar nada; no es un error.
        let _ = std::fs::set_permissions(dst, md.permissions());
        return Ok(());
    }

    let n = std::fs::copy(src, dst)?;
    p.add(n);
    Ok(())
}

fn move_one(src: &Path, dest_dir: &Path, p: &mut Progress) -> Result<(), OpError> {
    let name = src.file_name().ok_or_else(|| OpError::NotFound(src.to_path_buf()))?;
    if !src.exists() {
        return Err(OpError::NotFound(src.to_path_buf()));
    }
    if src.parent() == Some(dest_dir) {
        return Ok(());
    }
    if src.is_dir() && is_descendant(dest_dir, src) {
        return Err(OpError::IntoOwnDescendant);
    }
    let dst = dest_dir.join(name);
    if dst.exists() {
        return Err(OpError::AlreadyExists(dst));
    }

    match std::fs::rename(src, &dst) {
        Ok(()) => Ok(()),
        // T9 → disco interno cae aquí: rename no cruza sistemas de archivos.
        Err(e) if e.kind() == ErrorKind::CrossesDevices => {
            copy_tree(src, &dst, p)?;
            // El origen solo se borra si la copia terminó entera.
            if src.is_dir() {
                std::fs::remove_dir_all(src)?;
            } else {
                std::fs::remove_file(src)?;
            }
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

pub fn move_items(items: &[PathBuf], dest_dir: &Path, sink: &mut dyn FnMut(u64, u64)) -> Vec<OpOutcome> {
    let sizes: Vec<u64> = items.iter().map(|p| tree_bytes(p)).collect();
    let total: u64 = sizes.iter().sum();
    let mut p = Progress { done: 0, total, sink };
    let mut out = Vec::with_capacity(items.len());

    for (item, size) in items.iter().zip(&sizes) {
        let base = p.done;
        let res = move_one(item, dest_dir, &mut p);
        // Un rename instantáneo no reporta bytes: normalizamos el acumulado.
        p.set(base + size);
        out.push(OpOutcome {
            path: item.clone(),
            error: res.err().map(|e| e.to_string()),
        });
    }
    out
}

pub fn trash(items: &[PathBuf]) -> Vec<OpOutcome> {
    items
        .iter()
        .map(|p| OpOutcome {
            path: p.clone(),
            error: trash::delete(p).err().map(|e| e.to_string()),
        })
        .collect()
}

pub fn delete_permanent(items: &[PathBuf]) -> Vec<OpOutcome> {
    items
        .iter()
        .map(|p| {
            let res = if p.is_dir() && !p.is_symlink() {
                std::fs::remove_dir_all(p)
            } else {
                std::fs::remove_file(p)
            };
            OpOutcome {
                path: p.clone(),
                error: res.err().map(|e| e.to_string()),
            }
        })
        .collect()
}
```

- [ ] **Step 4: Verificar que pasan**

Run: `cargo test fs::ops 2>&1 | tail -20`
Esperado: `8 passed`.

Run: `cargo clippy --all-targets -- -D warnings 2>&1 | tail -10`

- [ ] **Step 5: Reportar sin commitear**

---

## Task 5: Tema visual

**Files:**
- Modify: `src/ui/theme.rs` (tests inline)

**Interfaces:**
- Consumes: `Entry` de `crate::fs::entry` y `Severity` de `crate::app` (ambos ya definidos por la Tarea 1).
- Produces: `SPINNER`, `entry_style`, `size_style`, `border_style`, `title_style`, `severity_style`, `icon`. Los consumen las tareas 2, 9, 10, 11, 12.

**Paralela con:** 2, 3, 4. **No hagas commit.**

- [ ] **Step 1: Escribir los tests que fallan**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::entry::EntryKind;
    use std::path::PathBuf;

    fn entrada(name: &str, kind: EntryKind, executable: bool) -> Entry {
        Entry {
            name: name.to_string(),
            path: PathBuf::from(name),
            kind,
            len: 0,
            modified: None,
            mode: 0o644,
            hidden: name.starts_with('.'),
            executable,
        }
    }

    #[test]
    fn el_color_del_tamano_escala_con_la_magnitud() {
        // Lo pesado tiene que saltar a la vista sin necesidad de ordenar.
        assert_eq!(size_style(Some(1024)).fg, Some(Color::DarkGray));
        assert_eq!(size_style(Some(2 * 1024 * 1024 * 1024)).fg, Some(Color::Yellow));
        assert_eq!(size_style(Some(20 * 1024 * 1024 * 1024)).fg, Some(Color::Red));
        assert_eq!(size_style(None).fg, Some(Color::DarkGray));
    }

    #[test]
    fn cada_tipo_de_entrada_tiene_su_color() {
        assert_eq!(entry_style(&entrada("src", EntryKind::Dir, false), false).fg, Some(Color::Blue));
        assert_eq!(entry_style(&entrada("run.sh", EntryKind::File, true), false).fg, Some(Color::Green));
        let enlace = entrada("l", EntryKind::Symlink { to_dir: false, broken: false }, false);
        assert_eq!(entry_style(&enlace, false).fg, Some(Color::Cyan));
        let roto = entrada("l", EntryKind::Symlink { to_dir: false, broken: true }, false);
        assert_eq!(entry_style(&roto, false).fg, Some(Color::Red));
    }

    #[test]
    fn lo_marcado_se_distingue_de_lo_no_marcado() {
        let e = entrada("a.txt", EntryKind::File, false);
        assert_ne!(entry_style(&e, true), entry_style(&e, false));
    }

    #[test]
    fn hay_diez_fotogramas_de_spinner() {
        assert_eq!(SPINNER.len(), 10);
    }
}
```

- [ ] **Step 2: Verificar que fallan**

Run: `cargo test ui::theme 2>&1 | tail -20`

- [ ] **Step 3: Implementar**

```rust
use ratatui::style::{Color, Modifier, Style};

use crate::app::Severity;
use crate::fs::entry::{Entry, EntryKind};

pub const ACCENT: Color = Color::Cyan;
pub const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

const GB: u64 = 1024 * 1024 * 1024;

pub fn entry_style(e: &Entry, marked: bool) -> Style {
    let base = match e.kind {
        EntryKind::Dir => Style::new().fg(Color::Blue).add_modifier(Modifier::BOLD),
        EntryKind::Symlink { broken: true, .. } => Style::new().fg(Color::Red).add_modifier(Modifier::ITALIC),
        EntryKind::Symlink { .. } => Style::new().fg(Color::Cyan).add_modifier(Modifier::ITALIC),
        EntryKind::File if e.executable => Style::new().fg(Color::Green),
        EntryKind::File => Style::new().fg(Color::Reset),
    };
    let base = if e.hidden { base.add_modifier(Modifier::DIM) } else { base };
    if marked { base.bg(Color::Rgb(60, 55, 20)) } else { base }
}

pub fn size_style(bytes: Option<u64>) -> Style {
    match bytes {
        Some(b) if b >= 10 * GB => Style::new().fg(Color::Red),
        Some(b) if b >= GB => Style::new().fg(Color::Yellow),
        _ => Style::new().fg(Color::DarkGray),
    }
}

pub fn border_style(focused: bool) -> Style {
    if focused { Style::new().fg(ACCENT) } else { Style::new().fg(Color::DarkGray) }
}

pub fn title_style(focused: bool) -> Style {
    if focused {
        Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(Color::DarkGray)
    }
}

pub fn severity_style(s: Severity) -> Style {
    match s {
        Severity::Info => Style::new().fg(ACCENT),
        Severity::Warn => Style::new().fg(Color::Yellow),
        Severity::Danger => Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
    }
}

pub fn icon(e: &Entry, nerd: bool) -> &'static str {
    if !nerd {
        return if e.is_dir() { "▸" } else { " " };
    }
    if e.is_dir() {
        return "\u{f07b}";
    }
    match e.extension().as_str() {
        "rs" => "\u{e7a8}",
        "toml" | "yaml" | "yml" | "json" => "\u{e615}",
        "md" => "\u{f48a}",
        "png" | "jpg" | "jpeg" | "gif" | "webp" => "\u{f1c5}",
        "zip" | "gz" | "tar" | "7z" => "\u{f1c6}",
        _ => "\u{f15b}",
    }
}
```

- [ ] **Step 4: Verificar que pasan**

Run: `cargo test ui::theme 2>&1 | tail -20`
Esperado: `4 passed`.

- [ ] **Step 5: Reportar sin commitear**

---

## Task 6: Servicio de pesos en segundo plano

**Files:**
- Modify: `src/fs/sizer.rs` (tests inline)

**Interfaces:**
- Consumes: `AppEvent` de `crate::event`.
- Produces: `SizeState`, `SizeState::bytes`, `SizeService` con `new`/`request`/`bump_generation`/`get`/`set`/`invalidate`/`active_jobs`, y `dir_size`. Los consumen las tareas 8, 9, 10, 11.

**Paralela con:** 7. **No hagas commit.**

Diseño: **el paralelismo es entre trabajos, no dentro de uno.** Cuatro hilos calculan cuatro carpetas a la vez, y cada uno recorre su carpeta secuencialmente. Así `dir_size` es una función pura y testeable, y no se satura el disco externo con E/S aleatoria.

- [ ] **Step 1: Escribir los tests que fallan**

```rust
#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tempfile::TempDir;
    use super::*;

    fn arbol() -> TempDir {
        let d = TempDir::new().unwrap();
        fs::create_dir_all(d.path().join("a/b")).unwrap();
        fs::write(d.path().join("raiz.bin"), vec![0u8; 1000]).unwrap();
        fs::write(d.path().join("a/uno.bin"), vec![0u8; 2000]).unwrap();
        fs::write(d.path().join("a/b/dos.bin"), vec![0u8; 3000]).unwrap();
        d
    }

    #[test]
    fn suma_el_arbol_completo() {
        let d = arbol();
        let (bytes, approx) = dir_size(d.path(), &|| false, &mut |_| {});
        assert_eq!(bytes, 6000);
        assert!(!approx);
    }

    #[test]
    fn no_sigue_enlaces_simbolicos_y_evita_los_ciclos() {
        let d = arbol();
        // Un enlace al propio directorio colgaría un recorrido que lo siguiera.
        std::os::unix::fs::symlink(d.path(), d.path().join("bucle")).unwrap();
        let (bytes, _) = dir_size(d.path(), &|| false, &mut |_| {});
        assert_eq!(bytes, 6000);
    }

    #[test]
    fn la_cancelacion_devuelve_lo_acumulado_hasta_ese_punto() {
        let d = arbol();
        let cancelado = AtomicBool::new(true);
        let (bytes, _) = dir_size(d.path(), &|| cancelado.load(Ordering::Relaxed), &mut |_| {});
        assert!(bytes <= 6000);
    }

    #[test]
    fn reporta_progreso_al_menos_una_vez() {
        let d = arbol();
        let mut avisos = 0;
        dir_size(d.path(), &|| false, &mut |_| avisos += 1);
        assert!(avisos >= 1);
    }

    #[test]
    fn el_servicio_calcula_y_cachea() {
        let d = arbol();
        let (tx, rx) = crossbeam_channel::unbounded();
        let svc = SizeService::new(2, tx);
        svc.request(&[d.path().join("a")]);

        // Esperamos al Done sin dormir a ciegas.
        let esperado = d.path().join("a");
        let mut visto = None;
        for _ in 0..200 {
            if let Ok(crate::event::AppEvent::Size { path, state }) =
                rx.recv_timeout(std::time::Duration::from_millis(50))
            {
                if path == esperado && matches!(state, SizeState::Done { .. }) {
                    visto = Some(state);
                    break;
                }
            }
        }
        assert_eq!(visto, Some(SizeState::Done { bytes: 5000, approx: false }));
        assert_eq!(svc.get(&esperado), SizeState::Done { bytes: 5000, approx: false });
    }

    #[test]
    fn invalidar_borra_la_entrada_y_sus_ancestros() {
        let (tx, _rx) = crossbeam_channel::unbounded();
        let svc = SizeService::new(1, tx);
        let raiz = std::path::PathBuf::from("/tmp/x");
        let hoja = std::path::PathBuf::from("/tmp/x/y/z");
        svc.set(&raiz, SizeState::Done { bytes: 1, approx: false });
        svc.set(&hoja, SizeState::Done { bytes: 2, approx: false });
        svc.invalidate(&hoja);
        assert_eq!(svc.get(&hoja), SizeState::Pending);
        assert_eq!(svc.get(&raiz), SizeState::Pending, "el ancestro también se invalida");
    }
}
```

- [ ] **Step 2: Verificar que fallan**

Run: `cargo test fs::sizer 2>&1 | tail -20`

- [ ] **Step 3: Implementar `dir_size`**

```rust
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Instant, SystemTime};

use crossbeam_channel::{Receiver, Sender, unbounded};

use crate::event::AppEvent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeState {
    Pending,
    Computing(u64),
    Done { bytes: u64, approx: bool },
    Partial(u64),
    Failed,
}

impl SizeState {
    pub fn bytes(self) -> Option<u64> {
        match self {
            SizeState::Done { bytes, .. } => Some(bytes),
            _ => None,
        }
    }
}

/// Recorre `root` sumando el tamaño lógico de los archivos.
/// Devuelve `(bytes, approx)`; `approx` es true si hubo algo ilegible.
/// Consulta `cancel()` periódicamente y aborta devolviendo lo acumulado.
pub fn dir_size(root: &Path, cancel: &dyn Fn() -> bool, progress: &mut dyn FnMut(u64)) -> (u64, bool) {
    let mut total = 0u64;
    let mut approx = false;
    let mut stack = vec![root.to_path_buf()];
    let mut contador = 0usize;
    let mut ultimo = Instant::now();

    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            // Sin permiso de lectura: se omite y el total queda marcado.
            approx = true;
            continue;
        };

        for e in rd {
            let Ok(e) = e else {
                approx = true;
                continue;
            };
            // DirEntry::metadata no sigue enlaces: así no hay ciclos.
            let Ok(md) = e.metadata() else {
                approx = true;
                continue;
            };
            if md.file_type().is_symlink() {
                continue;
            }
            if md.is_dir() {
                stack.push(e.path());
            } else {
                total += md.len();
            }

            contador += 1;
            if contador % 512 == 0 {
                if cancel() {
                    return (total, approx);
                }
                if ultimo.elapsed().as_millis() >= 100 {
                    progress(total);
                    ultimo = Instant::now();
                }
            }
        }
    }

    progress(total);
    (total, approx)
}
```

- [ ] **Step 4: Implementar `SizeService`**

```rust
struct Job {
    path: PathBuf,
    generation: u64,
}

struct CacheEntry {
    state: SizeState,
    mtime: Option<SystemTime>,
}

pub struct SizeService {
    tx_job: Sender<Job>,
    cache: Arc<Mutex<HashMap<PathBuf, CacheEntry>>>,
    queued: Arc<Mutex<HashSet<PathBuf>>>,
    generation: Arc<AtomicU64>,
    active: Arc<AtomicUsize>,
}

fn mtime_of(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok().and_then(|m| m.modified().ok())
}

impl SizeService {
    pub fn new(threads: usize, tx: Sender<AppEvent>) -> SizeService {
        let (tx_job, rx_job): (Sender<Job>, Receiver<Job>) = unbounded();
        let cache = Arc::new(Mutex::new(HashMap::new()));
        let queued = Arc::new(Mutex::new(HashSet::new()));
        let generation = Arc::new(AtomicU64::new(0));
        let active = Arc::new(AtomicUsize::new(0));

        for _ in 0..threads.max(1) {
            let rx_job = rx_job.clone();
            let tx = tx.clone();
            let cache = Arc::clone(&cache);
            let queued = Arc::clone(&queued);
            let generation = Arc::clone(&generation);
            let active = Arc::clone(&active);

            thread::spawn(move || {
                while let Ok(job) = rx_job.recv() {
                    // El trabajo pudo quedar obsoleto mientras esperaba en la cola.
                    if generation.load(Ordering::Relaxed) != job.generation {
                        queued.lock().unwrap().remove(&job.path);
                        continue;
                    }
                    active.fetch_add(1, Ordering::Relaxed);

                    let cancel = {
                        let generation = Arc::clone(&generation);
                        let mia = job.generation;
                        move || generation.load(Ordering::Relaxed) != mia
                    };

                    let mut ultimo_reporte = 0u64;
                    let (bytes, approx) = {
                        let tx = tx.clone();
                        let path = job.path.clone();
                        let mut progress = |parcial: u64| {
                            if parcial != ultimo_reporte {
                                ultimo_reporte = parcial;
                                let _ = tx.send(AppEvent::Size {
                                    path: path.clone(),
                                    state: SizeState::Computing(parcial),
                                });
                            }
                        };
                        dir_size(&job.path, &cancel, &mut progress)
                    };

                    let cancelado = generation.load(Ordering::Relaxed) != job.generation;
                    let state = if cancelado {
                        SizeState::Partial(bytes)
                    } else {
                        SizeState::Done { bytes, approx }
                    };

                    cache.lock().unwrap().insert(
                        job.path.clone(),
                        CacheEntry { state, mtime: mtime_of(&job.path) },
                    );
                    queued.lock().unwrap().remove(&job.path);
                    active.fetch_sub(1, Ordering::Relaxed);
                    let _ = tx.send(AppEvent::Size { path: job.path, state });
                }
            });
        }

        SizeService { tx_job, cache, queued, generation, active }
    }

    /// Encola solo lo que hace falta: lo ya calculado y vigente se salta, y lo
    /// que ya está en cola no se duplica.
    pub fn request(&self, paths: &[PathBuf]) {
        let generation = self.generation.load(Ordering::Relaxed);
        for path in paths {
            {
                let cache = self.cache.lock().unwrap();
                if let Some(entry) = cache.get(path) {
                    let vigente = entry.mtime == mtime_of(path);
                    if vigente && matches!(entry.state, SizeState::Done { .. }) {
                        continue;
                    }
                }
            }
            if !self.queued.lock().unwrap().insert(path.clone()) {
                continue;
            }
            let _ = self.tx_job.send(Job { path: path.clone(), generation });
        }
    }

    /// Invalida todo el trabajo en vuelo. Se llama al cambiar de directorio
    /// para que un escaneo enorme no siga machacando el disco.
    pub fn bump_generation(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.queued.lock().unwrap().clear();
    }

    pub fn get(&self, path: &Path) -> SizeState {
        self.cache
            .lock()
            .unwrap()
            .get(path)
            .map(|e| e.state)
            .unwrap_or(SizeState::Pending)
    }

    pub fn set(&self, path: &Path, state: SizeState) {
        self.cache.lock().unwrap().insert(
            path.to_path_buf(),
            CacheEntry { state, mtime: mtime_of(path) },
        );
    }

    pub fn invalidate(&self, path: &Path) {
        let mut cache = self.cache.lock().unwrap();
        cache.remove(path);
        // El peso de los ancestros ya no es válido si cambió un descendiente.
        let mut cursor = path.parent();
        while let Some(p) = cursor {
            cache.remove(p);
            cursor = p.parent();
        }
    }

    pub fn active_jobs(&self) -> usize {
        self.active.load(Ordering::Relaxed)
    }
}
```

- [ ] **Step 5: Verificar que pasan**

Run: `cargo test fs::sizer 2>&1 | tail -25`
Esperado: `6 passed`.

Run: `cargo clippy --all-targets -- -D warnings 2>&1 | tail -10`

- [ ] **Step 6: Reportar sin commitear**

---

## Task 7: Búsqueda local y recursiva

**Files:**
- Modify: `src/fs/search.rs` (tests inline)

**Interfaces:**
- Consumes: `Entry` de `crate::fs::entry`, `AppEvent` de `crate::event`.
- Produces: `SEARCH_PATH_LIMIT`, `Query`, `filter_local`, `rank_paths`, `RecursiveSearch`. Los consume la tarea 13.

**Paralela con:** 6. **No hagas commit.**

- [ ] **Step 1: Escribir los tests que fallan**

```rust
#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use tempfile::TempDir;
    use super::*;
    use crate::fs::entry::Entry;
    use crate::fs::listing::{ListOptions, read_dir};

    #[test]
    fn el_asterisco_inicial_marca_la_busqueda_recursiva() {
        let local = Query::new("carg");
        assert!(!local.is_recursive());
        assert_eq!(local.pattern(), "carg");

        let global = Query::new("*carg");
        assert!(global.is_recursive());
        assert_eq!(global.pattern(), "carg");

        assert!(Query::new("*").is_empty());
        assert!(Query::new("").is_empty());
    }

    fn entradas(d: &TempDir) -> Vec<Entry> {
        for n in ["Cargo.toml", "Cargo.lock", "README.md", "carga.rs"] {
            fs::write(d.path().join(n), b"x").unwrap();
        }
        read_dir(d.path(), &ListOptions::default()).unwrap()
    }

    #[test]
    fn el_filtro_local_puntua_y_descarta() {
        let d = TempDir::new().unwrap();
        let v = entradas(&d);
        let idx = filter_local(&v, "carg");
        let nombres: Vec<&str> = idx.iter().map(|i| v[*i].name.as_str()).collect();
        assert!(nombres.contains(&"Cargo.toml"));
        assert!(nombres.contains(&"carga.rs"));
        assert!(!nombres.contains(&"README.md"));
    }

    #[test]
    fn el_patron_vacio_no_filtra_nada() {
        let d = TempDir::new().unwrap();
        let v = entradas(&d);
        assert_eq!(filter_local(&v, "").len(), v.len());
    }

    #[test]
    fn rank_paths_ordena_por_puntuacion_y_respeta_el_limite() {
        let raiz = PathBuf::from("/r");
        let paths = vec![
            raiz.join("src/carga.rs"),
            raiz.join("README.md"),
            raiz.join("Cargo.toml"),
        ];
        let out = rank_paths(&paths, &raiz, "carg", 10);
        assert_eq!(out.len(), 2);
        assert!(!out.contains(&raiz.join("README.md")));

        let recortado = rank_paths(&paths, &raiz, "carg", 1);
        assert_eq!(recortado.len(), 1);
    }

    #[test]
    fn el_recorrido_recursivo_encuentra_lo_que_esta_en_subcarpetas() {
        let d = TempDir::new().unwrap();
        fs::create_dir_all(d.path().join("uno/dos")).unwrap();
        fs::write(d.path().join("uno/dos/perdido.txt"), b"x").unwrap();

        let (tx, rx) = crossbeam_channel::unbounded();
        let _s = RecursiveSearch::start(d.path().to_path_buf(), false, tx);

        let mut todas: Vec<PathBuf> = Vec::new();
        loop {
            match rx.recv_timeout(std::time::Duration::from_secs(5)) {
                Ok(crate::event::AppEvent::SearchBatch { paths, done }) => {
                    todas.extend(paths);
                    if done {
                        break;
                    }
                }
                Ok(_) => {}
                Err(_) => panic!("el recorrido no terminó"),
            }
        }
        assert!(todas.iter().any(|p| p.ends_with("perdido.txt")));
    }
}
```

- [ ] **Step 2: Verificar que fallan**

Run: `cargo test fs::search 2>&1 | tail -20`

- [ ] **Step 3: Implementar el parseo y el filtro fuzzy**

```rust
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use ignore::{WalkBuilder, WalkState};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use crate::event::AppEvent;
use crate::fs::entry::Entry;

pub const SEARCH_PATH_LIMIT: usize = 200_000;

#[derive(Debug, Clone, Default)]
pub struct Query {
    pub raw: String,
}

impl Query {
    pub fn new(raw: impl Into<String>) -> Query {
        Query { raw: raw.into() }
    }

    /// El prefijo `*` es la regla acordada: sin él se filtra la carpeta actual,
    /// con él se recorre todo el subárbol.
    pub fn is_recursive(&self) -> bool {
        self.raw.starts_with('*')
    }

    pub fn pattern(&self) -> &str {
        self.raw.strip_prefix('*').unwrap_or(&self.raw)
    }

    pub fn is_empty(&self) -> bool {
        self.pattern().is_empty()
    }
}

fn puntuar(candidatos: impl Iterator<Item = (usize, String)>, pattern: &str) -> Vec<(usize, u32)> {
    let mut matcher = Matcher::new(Config::DEFAULT);
    let pat = Pattern::parse(pattern, CaseMatching::Smart, Normalization::Smart);
    let mut buf = Vec::new();
    let mut scored: Vec<(usize, u32)> = candidatos
        .filter_map(|(i, texto)| {
            pat.score(Utf32Str::new(&texto, &mut buf), &mut matcher).map(|s| (i, s))
        })
        .collect();
    // A igual puntuación, el orden original manda: así el listado no baila.
    scored.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    scored
}

pub fn filter_local(entries: &[Entry], pattern: &str) -> Vec<usize> {
    if pattern.is_empty() {
        return (0..entries.len()).collect();
    }
    let candidatos = entries.iter().enumerate().map(|(i, e)| (i, e.name.clone()));
    puntuar(candidatos, pattern).into_iter().map(|(i, _)| i).collect()
}

pub fn rank_paths(paths: &[PathBuf], root: &Path, pattern: &str, limit: usize) -> Vec<PathBuf> {
    if pattern.is_empty() {
        return paths.iter().take(limit).cloned().collect();
    }
    let candidatos = paths.iter().enumerate().map(|(i, p)| {
        let rel = p.strip_prefix(root).unwrap_or(p);
        (i, rel.to_string_lossy().to_string())
    });
    puntuar(candidatos, pattern)
        .into_iter()
        .take(limit)
        .map(|(i, _)| paths[i].clone())
        .collect()
}
```

- [ ] **Step 4: Implementar el recorrido recursivo**

```rust
pub struct RecursiveSearch {
    cancelled: Arc<AtomicBool>,
}

impl RecursiveSearch {
    pub fn start(root: PathBuf, show_hidden: bool, tx: Sender<AppEvent>) -> RecursiveSearch {
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancelled);

        thread::spawn(move || {
            let contador = Arc::new(AtomicUsize::new(0));
            let (tx_path, rx_path) = crossbeam_channel::unbounded::<PathBuf>();

            let recolector = {
                let tx = tx.clone();
                let flag = Arc::clone(&flag);
                thread::spawn(move || {
                    let mut lote = Vec::with_capacity(2048);
                    let mut ultimo = Instant::now();
                    for p in rx_path.iter() {
                        lote.push(p);
                        if lote.len() >= 2048 || ultimo.elapsed() >= Duration::from_millis(100) {
                            let paths = std::mem::take(&mut lote);
                            ultimo = Instant::now();
                            if tx.send(AppEvent::SearchBatch { paths, done: false }).is_err() {
                                return;
                            }
                        }
                    }
                    let _ = tx.send(AppEvent::SearchBatch {
                        paths: lote,
                        done: !flag.load(Ordering::Relaxed),
                    });
                })
            };

            let mut builder = WalkBuilder::new(&root);
            builder
                .hidden(!show_hidden)
                // Un gestor de archivos debe encontrar todo lo que existe en
                // disco: .gitignore no tiene voto aquí.
                .git_ignore(false)
                .git_exclude(false)
                .git_global(false)
                .ignore(false)
                .parents(false)
                .follow_links(false)
                .filter_entry(|e| e.file_name() != ".git")
                .threads(4);

            builder.build_parallel().run(|| {
                let tx_path = tx_path.clone();
                let flag = Arc::clone(&flag);
                let contador = Arc::clone(&contador);
                Box::new(move |entry| {
                    if flag.load(Ordering::Relaxed) {
                        return WalkState::Quit;
                    }
                    if contador.fetch_add(1, Ordering::Relaxed) >= SEARCH_PATH_LIMIT {
                        return WalkState::Quit;
                    }
                    if let Ok(entry) = entry {
                        if entry.depth() > 0 && tx_path.send(entry.into_path()).is_err() {
                            return WalkState::Quit;
                        }
                    }
                    WalkState::Continue
                })
            });

            drop(tx_path);
            let _ = recolector.join();
        });

        RecursiveSearch { cancelled }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Drop for RecursiveSearch {
    fn drop(&mut self) {
        self.cancel();
    }
}
```

- [ ] **Step 5: Verificar que pasan**

Run: `cargo test fs::search 2>&1 | tail -25`
Esperado: `5 passed`.

Run: `cargo clippy --all-targets -- -D warnings 2>&1 | tail -10`

- [ ] **Step 6: Reportar sin commitear**

---

## Task 8: Estado de la aplicación y navegación

**Files:**
- Modify: `src/app.rs`
- Test: `tests/navegacion.rs` (test de integración, porque construye `App` de verdad)

**Interfaces:**
- Consumes: todo lo de las tareas 2–7.
- Produces: `App` completo en modo Normal, `Flow`, `Mode`, `Modal`, `PendingAction`, `Severity`, `Toast`, `Cut`, `SearchResults`. Lo consumen las tareas 9–15.

**Secuencial.** Sí commitea.

- [ ] **Step 1: Escribir el test de integración que falla**

`tests/navegacion.rs`:

```rust
use std::fs;
use std::path::PathBuf;

use crossbeam_channel::unbounded;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tempfile::TempDir;

// El binario se llama `fm`; para poder testearlo hay que exponerlo como lib.
use fm::app::{App, Flow};
use fm::event::AppEvent;

fn tecla(c: char) -> AppEvent {
    AppEvent::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
}

fn app_en(dir: &PathBuf) -> App {
    let (tx, _rx) = unbounded();
    App::new(dir.clone(), false, tx).unwrap()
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

    app.on_event(tecla('l'));
    assert!(app.marks.is_empty(), "las marcas se limpian al cambiar de carpeta");
}

#[test]
fn q_sale_y_las_demas_teclas_no() {
    let d = arbol();
    let mut app = app_en(&d.path().to_path_buf());
    assert!(matches!(app.on_event(tecla('j')), Flow::Continue));
    assert!(matches!(app.on_event(tecla('q')), Flow::Quit));
}
```

- [ ] **Step 2: Exponer el crate como librería**

Para que `tests/` pueda importar el código, añade a `Cargo.toml`:

```toml
[lib]
name = "fm"
path = "src/lib.rs"
```

Crea `src/lib.rs` con las declaraciones de módulos, y reduce `src/main.rs` a usar `fm::…`:

```rust
// src/lib.rs
pub mod app;
pub mod event;
pub mod fs;
pub mod ui;
```

En `src/main.rs`, sustituye los `mod app; mod event; mod fs; mod ui;` por `use fm::{app, event, ui};`.

- [ ] **Step 3: Verificar que fallan**

Run: `cargo test --test navegacion 2>&1 | tail -20`
Esperado: FAIL.

- [ ] **Step 4: Implementar `App`**

Puntos que el test fija y que hay que respetar:

```rust
impl App {
    pub fn new(cwd: PathBuf, icons: bool, tx: Sender<AppEvent>) -> anyhow::Result<App> {
        let (tx_sizer, opts) = (tx.clone(), ListOptions::default());
        let mut app = App {
            cwd: cwd.clone(),
            entries: Vec::new(),
            filtered: Vec::new(),
            cursor: 0,
            list_state: ListState::default(),
            parent_entries: Vec::new(),
            parent_cursor: 0,
            preview: Preview::None,
            marks: HashSet::new(),
            clipboard: None,
            mode: Mode::Normal,
            sizes: SizeService::new(4, tx_sizer),
            opts,
            toast: None,
            last_query: None,
            search: None,
            icons,
            frame: 0,
            viewport: 20,
            tx,
        };
        app.reload();
        Ok(app)
    }

    /// Relee `cwd` y el padre, reconstruye el filtro y pide los pesos visibles.
    pub fn reload(&mut self) {
        let anterior = self.selected().map(|e| e.path.clone());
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

    /// Solo se piden los pesos de lo que se ve, más un margen. Entrar en una
    /// carpeta con quinientas subcarpetas no debe lanzar quinientos escaneos.
    pub fn request_visible_sizes(&mut self) {
        let margen = 10;
        let inicio = self.cursor.saturating_sub(margen);
        let fin = (self.cursor + self.viewport + margen).min(self.filtered.len());
        let pendientes: Vec<PathBuf> = self.filtered[inicio.min(fin)..fin]
            .iter()
            .map(|i| &self.entries[*i])
            .filter(|e| e.is_dir())
            .map(|e| e.path.clone())
            .collect();
        self.sizes.request(&pendientes);
    }

    pub fn goto(&mut self, dir: PathBuf) {
        // Cancela los escaneos en vuelo del directorio que abandonamos.
        self.sizes.bump_generation();
        self.marks.clear();
        self.last_query = None;
        self.cwd = dir;
        self.reload();
    }

    pub fn targets(&self) -> Vec<PathBuf> {
        if self.marks.is_empty() {
            self.selected().map(|e| vec![e.path.clone()]).unwrap_or_default()
        } else {
            let mut v: Vec<PathBuf> = self.marks.iter().cloned().collect();
            v.sort();
            v
        }
    }
}
```

Mapa de teclas del modo Normal que hay que cablear en `on_event`, todas sobre `KeyCode`:

| Tecla | Acción |
|---|---|
| `j`, `Down` | `move_cursor(1)` |
| `k`, `Up` | `move_cursor(-1)` |
| `h`, `Left` | `leave()` — sube al padre y deja el cursor sobre la carpeta de la que sale |
| `l`, `Right`, `Enter` | `enter()` — entra si es carpeta, si no `open::that(path)` |
| `g` / `G` | primera / última fila |
| `Ctrl+d` / `Ctrl+u` | ± media `viewport` |
| `~` | `goto(dirs::home_dir())` |
| `.` | alterna `opts.show_hidden` y `reload()` |
| `s` | `opts.sort = opts.sort.next()`, reordena anclando el cursor |
| `S` | alterna `opts.reverse` y reordena |
| `R` | `sizes.invalidate(&cwd)` y `reload()` |
| `Espacio` | marca/desmarca el del cursor y baja una fila |
| `Ctrl+a` | marca todos los visibles |
| `Esc` | limpia marcas |
| `?` | `mode = Modal(Modal::Help)` |
| `q` | `Flow::Quit` |

Al ordenar (`s`/`S`) hay que llamar a `listing::sort_entries` pasándole `|p| self.sizes.get(p).bytes()`, y reanclar el cursor al mismo path que estaba seleccionado.

`AppEvent::Size` actualiza el estado y, **solo si `opts.sort == SortKey::Size`**, reordena reanclando el cursor. `AppEvent::Tick` incrementa `frame` y decrementa `toast.frames`, retirando el toast al llegar a cero (4 s ≈ 33 ticks).

- [ ] **Step 5: Verificar que pasan**

Run: `cargo test 2>&1 | tail -25`
Esperado: los cinco tests de `navegacion` en verde y los de las tareas 2–7 sin romperse.

Run: `cargo clippy --all-targets -- -D warnings 2>&1 | tail -10`

- [ ] **Step 6: Comprobación manual**

```bash
cargo run --quiet -- ~
```
Navega con `j`/`k`/`h`/`l`, pulsa `.`, `s`, `q`. La terminal debe quedar intacta al salir.

- [ ] **Step 7: Commit**

```bash
git add -A
git commit -m "feat: navegación por teclado y estado de la aplicación"
```

---

## Task 9: Las tres columnas

**Files:**
- Modify: `src/ui/panes.rs`
- Test: `tests/ui_panes.rs`

**Interfaces:**
- Consumes: `App`, `theme::*`, `format::*`, `SizeService::get`.
- Produces: `render_panes(frame, area, app)`.

**Paralela con:** 10, 11, 12. **No hagas commit.**

- [ ] **Step 1: Escribir el test que falla**

`tests/ui_panes.rs`:

```rust
use std::fs;

use crossbeam_channel::unbounded;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;

use fm::app::App;

fn lineas(t: &Terminal<TestBackend>) -> Vec<String> {
    let buf = t.backend().buffer();
    let area = buf.area();
    (0..area.height)
        .map(|y| (0..area.width).map(|x| buf[(x, y)].symbol()).collect())
        .collect()
}

#[test]
fn dibuja_tres_columnas_con_bordes_redondeados_y_los_nombres_dentro() {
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
    assert_eq!(out[0].matches('╭').count(), 3, "tres columnas");
    assert!(todo.contains("carpeta"));
    assert!(todo.contains("archivo.txt"));
    assert!(todo.contains("82 B"), "el peso de los archivos se muestra siempre");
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
    assert!(lineas(&t).join("\n").contains('…'), "se ve la elipsis del truncado");
}
```

- [ ] **Step 2: Verificar que falla**

Run: `cargo test --test ui_panes 2>&1 | tail -20`

- [ ] **Step 3: Implementar**

```rust
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, List, ListItem, Padding};

use crate::app::App;
use crate::fs::entry::Entry;
use crate::fs::format;
use crate::fs::sizer::SizeState;
use crate::ui::preview;
use crate::ui::theme;

pub fn render_panes(frame: &mut Frame, area: Rect, app: &mut App) {
    let [izq, centro, der] = Layout::horizontal([
        Constraint::Percentage(20),
        Constraint::Percentage(45),
        Constraint::Percentage(35),
    ])
    .areas(area);

    render_parent(frame, izq, app);
    render_current(frame, centro, app);
    preview::render_preview(frame, der, app);
}

fn marco(titulo: String, focused: bool, ancho: u16) -> Block<'static> {
    // El título se trunca por la izquierda: de una ruta, lo que importa es el final.
    let disponible = ancho.saturating_sub(4) as usize;
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::border_style(focused))
        .padding(Padding::horizontal(1))
        .title(Line::styled(
            format!(" {} ", format::truncate_left(&titulo, disponible)),
            theme::title_style(focused),
        ))
}

/// Una fila: nombre a la izquierda, peso pegado a la derecha.
fn fila(app: &App, e: &Entry, ancho: u16, marked: bool) -> ListItem<'static> {
    let peso = if e.is_dir() {
        format::size_state(app.sizes.get(&e.path), app.frame)
    } else {
        format::size(e.len)
    };
    let bytes = if e.is_dir() { app.sizes.get(&e.path).bytes() } else { Some(e.len) };

    let icono = theme::icon(e, app.icons);
    let marca = if marked { "●" } else { " " };
    let fijo = 1 + 1 + icono.chars().count() + 1 + peso.chars().count() + 1;
    let para_nombre = (ancho as usize).saturating_sub(fijo).max(1);
    let nombre = format::truncate_right(&e.name, para_nombre);

    let relleno = para_nombre.saturating_sub(
        unicode_width::UnicodeWidthStr::width(nombre.as_str()),
    );

    ListItem::new(Line::from(vec![
        Span::styled(marca.to_string(), Style::new().fg(ratatui::style::Color::Yellow)),
        Span::styled(format!("{icono} "), theme::entry_style(e, marked)),
        Span::styled(nombre, theme::entry_style(e, marked)),
        Span::raw(" ".repeat(relleno + 1)),
        Span::styled(peso, theme::size_style(bytes)),
    ]))
}

fn render_current(frame: &mut Frame, area: Rect, app: &mut App) {
    let ancho_interior = area.width.saturating_sub(4);
    let items: Vec<ListItem> = app
        .filtered
        .iter()
        .map(|i| {
            let e = &app.entries[*i];
            fila(app, e, ancho_interior, app.marks.contains(&e.path))
        })
        .collect();

    let bloque = marco(format::tilde(&app.cwd), true, area.width);
    let list = List::new(items)
        .block(bloque)
        .highlight_style(Style::new().bg(theme::ACCENT).fg(ratatui::style::Color::Black));

    app.list_state.select(if app.filtered.is_empty() { None } else { Some(app.cursor) });
    frame.render_stateful_widget(list, area, &mut app.list_state);
}

fn render_parent(frame: &mut Frame, area: Rect, app: &App) {
    let titulo = app
        .cwd
        .parent()
        .map(format::tilde)
        .unwrap_or_else(|| "/".to_string());

    let ancho_interior = area.width.saturating_sub(4);
    let items: Vec<ListItem> = app
        .parent_entries
        .iter()
        .map(|e| {
            let nombre = format::truncate_right(&e.name, ancho_interior as usize);
            ListItem::new(Line::styled(nombre, theme::entry_style(e, false)))
        })
        .collect();

    let mut state = ratatui::widgets::ListState::default();
    state.select(Some(app.parent_cursor));
    let list = List::new(items)
        .block(marco(titulo, false, area.width))
        .highlight_style(Style::new().bg(ratatui::style::Color::DarkGray));
    frame.render_stateful_widget(list, area, &mut state);
}
```

Nota: `SizeState` se importa aunque solo se use vía `app.sizes.get`; si clippy se queja de import sin usar, quítalo.

- [ ] **Step 4: Verificar que pasa**

Run: `cargo test --test ui_panes 2>&1 | tail -20`
Esperado: `2 passed`.

- [ ] **Step 5: Reportar sin commitear**

---

## Task 10: Vista previa

**Files:**
- Modify: `src/ui/preview.rs`
- Test: tests inline en el mismo archivo

**Interfaces:**
- Consumes: `Entry`, `ListOptions`, `read_dir`, `theme::*`, `format::*`, `App`.
- Produces: `Preview`, `compute`, `render_preview`. La tarea 8 llama a `compute` desde `App::update_preview`.

**Paralela con:** 9, 11, 12. **No hagas commit.**

- [ ] **Step 1: Escribir los tests que fallan**

```rust
#[cfg(test)]
mod tests {
    use std::fs;
    use tempfile::TempDir;
    use super::*;
    use crate::fs::entry::Entry;
    use crate::fs::listing::ListOptions;

    #[test]
    fn una_carpeta_se_previsualiza_con_su_contenido() {
        let d = TempDir::new().unwrap();
        fs::create_dir(d.path().join("dir")).unwrap();
        fs::write(d.path().join("dir/dentro.txt"), b"x").unwrap();
        let e = Entry::from_path(&d.path().join("dir")).unwrap();
        match compute(&e, &ListOptions::default(), 50) {
            Preview::Dir(v) => assert_eq!(v[0].name, "dentro.txt"),
            otro => panic!("se esperaba Dir, hay {otro:?}"),
        }
    }

    #[test]
    fn un_texto_se_previsualiza_recortado_al_maximo_de_lineas() {
        let d = TempDir::new().unwrap();
        let contenido: String = (0..500).map(|i| format!("linea {i}\n")).collect();
        fs::write(d.path().join("a.txt"), contenido).unwrap();
        let e = Entry::from_path(&d.path().join("a.txt")).unwrap();
        match compute(&e, &ListOptions::default(), 10) {
            Preview::Text(v) => {
                assert_eq!(v.len(), 10);
                assert_eq!(v[0], "linea 0");
            }
            otro => panic!("se esperaba Text, hay {otro:?}"),
        }
    }

    #[test]
    fn un_binario_no_se_intenta_leer_como_texto() {
        let d = TempDir::new().unwrap();
        // Un byte nulo basta para clasificarlo como binario.
        fs::write(d.path().join("a.bin"), [0x00, 0xff, 0x42, 0x00]).unwrap();
        let e = Entry::from_path(&d.path().join("a.bin")).unwrap();
        assert!(matches!(compute(&e, &ListOptions::default(), 10), Preview::Binary { .. }));
    }

    #[test]
    fn un_archivo_vacio_se_marca_como_tal() {
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("vacio.txt"), b"").unwrap();
        let e = Entry::from_path(&d.path().join("vacio.txt")).unwrap();
        assert!(matches!(compute(&e, &ListOptions::default(), 10), Preview::Empty));
    }
}
```

- [ ] **Step 2: Verificar que fallan**

Run: `cargo test ui::preview 2>&1 | tail -20`

- [ ] **Step 3: Implementar `compute`**

```rust
use std::io::Read;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Padding, Paragraph};

use crate::app::App;
use crate::fs::entry::Entry;
use crate::fs::format;
use crate::fs::listing::{ListOptions, read_dir};
use crate::ui::theme;

const SNIFF: usize = 8 * 1024;

#[derive(Debug, Clone, Default)]
pub enum Preview {
    #[default]
    None,
    Dir(Vec<Entry>),
    Text(Vec<String>),
    Binary { kind: String },
    Empty,
    Denied,
}

pub fn compute(entry: &Entry, opts: &ListOptions, max_lines: usize) -> Preview {
    if entry.is_dir() {
        return match read_dir(&entry.path, opts) {
            Ok(v) => Preview::Dir(v),
            Err(_) => Preview::Denied,
        };
    }
    if entry.len == 0 {
        return Preview::Empty;
    }

    let Ok(mut f) = std::fs::File::open(&entry.path) else {
        return Preview::Denied;
    };
    let mut buf = vec![0u8; SNIFF.min(entry.len as usize)];
    let Ok(n) = f.read(&mut buf) else {
        return Preview::Denied;
    };
    buf.truncate(n);

    // Un byte nulo o UTF-8 inválido: no es texto, y leerlo como tal ensuciaría
    // la terminal con caracteres de control.
    let binario = buf.contains(&0) || std::str::from_utf8(&buf).is_err();
    if binario {
        let kind = match entry.extension().as_str() {
            "" => "binario".to_string(),
            ext => format!("archivo {}", ext.to_uppercase()),
        };
        return Preview::Binary { kind };
    }

    let texto = String::from_utf8_lossy(&buf);
    Preview::Text(
        texto
            .lines()
            .take(max_lines)
            .map(|l| l.replace('\t', "    "))
            .collect(),
    )
}
```

- [ ] **Step 4: Implementar el render**

```rust
pub fn render_preview(frame: &mut Frame, area: Rect, app: &App) {
    let titulo = app
        .selected()
        .map(|e| e.name.clone())
        .unwrap_or_else(|| "vista previa".to_string());

    let disponible = area.width.saturating_sub(4) as usize;
    let bloque = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::border_style(false))
        .padding(Padding::horizontal(1))
        .title(Line::styled(
            format!(" {} ", format::truncate_right(&titulo, disponible)),
            theme::title_style(false),
        ));

    let cuerpo: Vec<Line> = match &app.preview {
        Preview::None => vec![Line::raw("")],
        Preview::Empty => vec![Line::styled("(vacío)", theme::border_style(false))],
        Preview::Denied => vec![Line::styled(
            "sin permiso de lectura",
            theme::severity_style(crate::app::Severity::Warn),
        )],
        Preview::Binary { kind } => {
            let e = app.selected();
            vec![
                Line::styled(kind.clone(), theme::title_style(false)),
                Line::raw(""),
                Line::from(vec![
                    Span::raw("Tamaño   "),
                    Span::raw(e.map(|e| format::size(e.len)).unwrap_or_default()),
                ]),
                Line::from(vec![
                    Span::raw("Modif.   "),
                    Span::raw(e.and_then(|e| Some(format::modified(e.modified))).unwrap_or_default()),
                ]),
                Line::from(vec![
                    Span::raw("Permisos "),
                    Span::raw(e.map(|e| format::mode(e.mode)).unwrap_or_default()),
                ]),
            ]
        }
        Preview::Text(lineas) => lineas
            .iter()
            .map(|l| Line::raw(format::truncate_right(l, disponible)))
            .collect(),
        Preview::Dir(entries) => entries
            .iter()
            .map(|e| {
                let peso = if e.is_dir() {
                    format::size_state(app.sizes.get(&e.path), app.frame)
                } else {
                    format::size(e.len)
                };
                Line::from(vec![
                    Span::styled(
                        format::truncate_right(&e.name, disponible.saturating_sub(10)),
                        theme::entry_style(e, false),
                    ),
                    Span::raw("  "),
                    Span::styled(peso, theme::size_style(Some(e.len))),
                ])
            })
            .collect(),
    };

    frame.render_widget(Paragraph::new(cuerpo).block(bloque), area);
}
```

- [ ] **Step 5: Verificar que pasan**

Run: `cargo test ui::preview 2>&1 | tail -20`
Esperado: `4 passed`.

- [ ] **Step 6: Reportar sin commitear**

---

## Task 11: Barra de estado y toasts

**Files:**
- Modify: `src/ui/statusbar.rs`
- Test: `tests/ui_statusbar.rs`

**Interfaces:**
- Consumes: `App`, `Toast`, `Severity`, `Mode`, `theme::*`, `format::*`.
- Produces: `render_statusbar(frame, area, app)`.

**Paralela con:** 9, 10, 12. **No hagas commit.**

- [ ] **Step 1: Escribir el test que falla**

`tests/ui_statusbar.rs`:

```rust
use std::fs;

use crossbeam_channel::unbounded;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;

use fm::app::{App, Severity};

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
```

- [ ] **Step 2: Verificar que falla**

Run: `cargo test --test ui_statusbar 2>&1 | tail -20`

- [ ] **Step 3: Implementar**

```rust
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::{App, Mode};
use crate::fs::format;
use crate::ui::theme;

pub fn render_statusbar(frame: &mut Frame, area: Rect, app: &App) {
    let [info, aviso] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(area);

    // Izquierda: cuántos hay, cuánto pesan y cómo están ordenados.
    let total: u64 = app
        .filtered
        .iter()
        .map(|i| {
            let e = &app.entries[*i];
            if e.is_dir() {
                app.sizes.get(&e.path).bytes().unwrap_or(0)
            } else {
                e.len
            }
        })
        .sum();

    let mut izquierda = vec![
        Span::raw(format!(" {} elementos", app.filtered.len())),
        Span::styled(" · ", Style::new().fg(Color::DarkGray)),
        Span::styled(format::size(total), theme::size_style(Some(total))),
        Span::styled(" · ", Style::new().fg(Color::DarkGray)),
        Span::styled(app.opts.sort.label(), Style::new().fg(Color::DarkGray)),
    ];
    if !app.marks.is_empty() {
        izquierda.push(Span::styled(" · ", Style::new().fg(Color::DarkGray)));
        izquierda.push(Span::styled(
            format!("{} marcado{}", app.marks.len(), if app.marks.len() == 1 { "" } else { "s" }),
            Style::new().fg(Color::Yellow),
        ));
    }
    if let Some(cut) = &app.clipboard {
        izquierda.push(Span::styled(
            format!(" · {} cortado{}", cut.items.len(), if cut.items.len() == 1 { "" } else { "s" }),
            Style::new().fg(Color::Magenta),
        ));
    }

    let derecha = match &app.mode {
        Mode::Search { .. } => "enter aceptar · esc cancelar",
        Mode::Modal(_) => "enter confirmar · esc cancelar",
        Mode::Normal => "j/k mover · / buscar · r renombrar · d papelera · ? ayuda",
    };

    let [zi, zd] = Layout::horizontal([Constraint::Min(20), Constraint::Length(derecha.len() as u16 + 1)])
        .areas(info);
    frame.render_widget(Paragraph::new(Line::from(izquierda)), zi);
    frame.render_widget(
        Paragraph::new(Line::styled(derecha, Style::new().fg(Color::DarkGray)))
            .right_aligned(),
        zd,
    );

    // Segunda línea: el toast, si lo hay.
    if let Some(t) = &app.toast {
        frame.render_widget(
            Paragraph::new(Line::styled(format!(" {}", t.text), theme::severity_style(t.severity))),
            aviso,
        );
    }
}
```

- [ ] **Step 4: Verificar que pasa**

Run: `cargo test --test ui_statusbar 2>&1 | tail -20`
Esperado: `3 passed`.

- [ ] **Step 5: Reportar sin commitear**

---

## Task 12: Modales

**Files:**
- Modify: `src/ui/modal.rs`
- Test: `tests/ui_modal.rs`

**Interfaces:**
- Consumes: `Modal`, `Severity`, `theme::*`.
- Produces: `render_modal(frame, area, modal)`, `centered(area, w, h)`. Los consume la tarea 14.

**Paralela con:** 9, 10, 11. **No hagas commit.**

- [ ] **Step 1: Escribir el test que falla**

`tests/ui_modal.rs`:

```rust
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
```

- [ ] **Step 2: Verificar que falla**

Run: `cargo test --test ui_modal 2>&1 | tail -20`

- [ ] **Step 3: Implementar**

```rust
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph, Wrap};

use crate::app::{Modal, Severity};
use crate::ui::theme;

pub fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let [_, medio, _] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(h), Constraint::Fill(1)])
            .areas(area);
    let [_, dentro, _] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(w), Constraint::Fill(1)])
            .areas(medio);
    dentro
}

fn pintar(frame: &mut Frame, area: Rect, titulo: &str, sev: Severity, cuerpo: Vec<Line>, w: u16) {
    let alto = (cuerpo.len() as u16 + 4).min(area.height.saturating_sub(2));
    let ancho = w.min(area.width.saturating_sub(4));
    let zona = centered(area, ancho, alto);

    // Clear borra lo que hubiera debajo; sin él el modal se ve translúcido.
    frame.render_widget(Clear, zona);
    let bloque = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::severity_style(sev))
        .padding(Padding::horizontal(1))
        .title(Line::styled(format!(" {titulo} "), theme::severity_style(sev)));

    frame.render_widget(
        Paragraph::new(cuerpo).block(bloque).wrap(Wrap { trim: false }),
        zona,
    );
}

fn pie(texto: &str) -> Line<'static> {
    Line::styled(texto.to_string(), Style::new().fg(Color::DarkGray))
}

pub fn render_modal(frame: &mut Frame, area: Rect, modal: &Modal) {
    match modal {
        Modal::Confirm { title, body, severity, .. } => {
            let mut cuerpo: Vec<Line> = body.iter().map(|l| Line::raw(l.clone())).collect();
            cuerpo.push(Line::raw(""));
            cuerpo.push(pie("enter confirmar · esc cancelar"));
            pintar(frame, area, title, *severity, cuerpo, 60);
        }
        Modal::Input { title, buffer, cursor, .. } => {
            let (izq, der) = buffer.split_at((*cursor).min(buffer.len()));
            let cuerpo = vec![
                Line::from(vec![
                    Span::raw(izq.to_string()),
                    Span::styled("█", Style::new().fg(theme::ACCENT)),
                    Span::raw(der.to_string()),
                ]),
                Line::raw(""),
                pie("enter confirmar · esc cancelar"),
            ];
            pintar(frame, area, title, Severity::Info, cuerpo, 60);
        }
        Modal::TypeToConfirm { title, expected, buffer, .. } => {
            let coincide = buffer == expected;
            let cuerpo = vec![
                Line::from(vec![
                    Span::raw("Escribe "),
                    Span::styled(
                        format!("«{expected}»"),
                        theme::severity_style(Severity::Danger),
                    ),
                    Span::raw(" para confirmar:"),
                ]),
                Line::raw(""),
                Line::from(vec![
                    Span::raw("> "),
                    Span::styled(
                        buffer.clone(),
                        if coincide {
                            Style::new().fg(Color::Green)
                        } else {
                            Style::new().fg(Color::Reset)
                        },
                    ),
                    Span::styled("█", Style::new().fg(theme::ACCENT)),
                ]),
                Line::raw(""),
                pie("enter confirmar · esc cancelar"),
            ];
            pintar(frame, area, title, Severity::Danger, cuerpo, 60);
        }
        Modal::Progress { label, done, total } => {
            let pct = if *total == 0 { 0 } else { done * 100 / total };
            let llenas = (pct as usize * 40) / 100;
            let cuerpo = vec![
                Line::raw(label.clone()),
                Line::raw(""),
                Line::from(vec![
                    Span::styled("█".repeat(llenas), Style::new().fg(theme::ACCENT)),
                    Span::styled("░".repeat(40 - llenas), Style::new().fg(Color::DarkGray)),
                    Span::raw(format!(" {pct}%")),
                ]),
            ];
            pintar(frame, area, "Trabajando", Severity::Info, cuerpo, 50);
        }
        Modal::Report { title, lines, scroll } => {
            let cuerpo: Vec<Line> = lines
                .iter()
                .skip(*scroll as usize)
                .map(|l| Line::raw(l.clone()))
                .chain(std::iter::once(pie("j/k desplazar · esc cerrar")))
                .collect();
            pintar(frame, area, title, Severity::Warn, cuerpo, 70);
        }
        Modal::Help => {
            let cuerpo: Vec<Line> = AYUDA.lines().map(|l| Line::raw(l.to_string())).collect();
            pintar(frame, area, "Atajos", Severity::Info, cuerpo, 66);
        }
    }
}

const AYUDA: &str = "\
Navegar   j k ↑↓  mover        h l ←→  salir/entrar   enter  abrir
          g G     inicio/fin   ^d ^u   media página   ~      ir a home
Vista     .       ocultos      s       ordenar        S      invertir
          R       recargar     ?       ayuda          q      salir
Buscar    /       buscar (* al principio = recursivo)
          n N     siguiente / anterior coincidencia
Marcar    espacio marcar       ^a      marcar todo    esc    limpiar
Operar    r       renombrar    x       cortar         p      pegar aquí
          d       a la Papelera         D             borrado permanente";
```

- [ ] **Step 4: Verificar que pasa**

Run: `cargo test --test ui_modal 2>&1 | tail -20`
Esperado: `4 passed`.

- [ ] **Step 5: Reportar sin commitear**

---

## Task 13: Cablear la búsqueda

**Files:**
- Modify: `src/app.rs`
- Test: `tests/busqueda.rs`

**Interfaces:**
- Consumes: `Query`, `filter_local`, `rank_paths`, `RecursiveSearch` (Tarea 7); `App` (Tarea 8).
- Produces: modo `Search` funcional.

**Secuencial.** Sí commitea.

- [ ] **Step 1: Escribir el test que falla**

`tests/busqueda.rs`:

```rust
use std::fs;

use crossbeam_channel::unbounded;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tempfile::TempDir;

use fm::app::{App, Mode};
use fm::event::AppEvent;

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
```

- [ ] **Step 2: Verificar que falla**

Run: `cargo test --test busqueda 2>&1 | tail -20`

- [ ] **Step 3: Implementar**

Reglas exactas a cablear en `App::on_event`:

1. `/` en modo Normal → `mode = Mode::Search { query: Query::default(), results: SearchResults::default(), cursor: 0 }`. Guarda el `filtered` original para poder restaurarlo con `Esc`.
2. En modo `Search`, cada carácter se añade a `query.raw`; `Backspace` quita el último.
3. Tras cada cambio de `query`:
   - Si **no** es recursiva: `self.filtered = filter_local(&self.entries, query.pattern())`, `cursor = 0`. Si había un `RecursiveSearch` vivo, cancélalo y ponlo a `None`.
   - Si **es** recursiva y `self.search.is_none()`: lanza `RecursiveSearch::start(self.cwd.clone(), self.opts.show_hidden, self.tx.clone())`. El recorrido se hace **una sola vez** por sesión de búsqueda; los caracteres siguientes solo refiltran en memoria con `rank_paths(&results.paths, &self.cwd, query.pattern(), 500)`.
4. `AppEvent::SearchBatch` acumula en `results.paths`, marca `results.done`, pone `results.truncated = results.paths.len() >= SEARCH_PATH_LIMIT`, y recalcula `results.ranked`.
5. `Enter`:
   - Búsqueda local: `mode = Normal`, `last_query = Some(pattern)`, el cursor se queda donde está y `filtered` conserva el filtro hasta que se cambie de carpeta.
   - Búsqueda recursiva: toma `results.ranked[cursor]`, hace `goto(parent)` y deja el cursor sobre ese archivo.
6. `Esc`: cancela el `RecursiveSearch`, restaura `filtered` al original y vuelve a `Mode::Normal`.
7. En modo Normal, `n` / `N` saltan a la siguiente / anterior coincidencia de `last_query` usando `filter_local` sobre `entries`, sin abrir el buscador. `goto` limpia `last_query`.

El renderizado del buscador es una línea de entrada dibujada sobre la barra de estado; en modo recursivo, la columna central muestra `results.ranked` en vez de `filtered`, con la cabecera indicando el conteo y, si `truncated`, el aviso de límite alcanzado.

- [ ] **Step 4: Verificar que pasa**

Run: `cargo test 2>&1 | tail -25`
Esperado: los cuatro tests de `busqueda` en verde y ninguno de los anteriores roto.

- [ ] **Step 5: Commit**

```bash
git add -A
git commit -m "feat: búsqueda local y recursiva con prefijo asterisco"
```

---

## Task 14: Cablear las operaciones y sus confirmaciones

**Files:**
- Modify: `src/app.rs`
- Test: `tests/operaciones.rs`

**Interfaces:**
- Consumes: `ops::*` (Tarea 4), `Modal`/`PendingAction` (Tarea 8), `render_modal` (Tarea 12).
- Produces: renombrar, cortar/pegar, papelera y borrado permanente, todos tras modal.

**Secuencial.** Sí commitea.

- [ ] **Step 1: Escribir el test que falla**

`tests/operaciones.rs`:

```rust
use std::fs;

use crossbeam_channel::unbounded;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tempfile::TempDir;

use fm::app::{App, Modal, Mode};
use fm::event::AppEvent;

fn tecla(c: char) -> AppEvent {
    AppEvent::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
}
fn especial(k: KeyCode) -> AppEvent {
    AppEvent::Key(KeyEvent::new(k, KeyModifiers::NONE))
}

#[test]
fn renombrar_pide_confirmacion_antes_de_tocar_el_disco() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("viejo.txt"), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(tecla('r'));
    match &app.mode {
        Mode::Modal(Modal::Input { buffer, cursor, .. }) => {
            assert_eq!(buffer, "viejo.txt");
            assert_eq!(*cursor, 5, "el cursor va justo antes de la extensión");
        }
        _ => panic!("debería haber abierto el modal de entrada"),
    }
    assert!(d.path().join("viejo.txt").exists(), "nada se ha tocado todavía");

    for _ in 0..9 {
        app.on_event(especial(KeyCode::Backspace));
    }
    for c in "nuevo.txt".chars() {
        app.on_event(tecla(c));
    }
    app.on_event(especial(KeyCode::Enter));

    assert!(d.path().join("nuevo.txt").exists());
    assert!(!d.path().join("viejo.txt").exists());
    assert!(matches!(app.mode, Mode::Normal));
}

#[test]
fn escape_en_el_modal_no_ejecuta_nada() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(tecla('d'));
    assert!(matches!(app.mode, Mode::Modal(Modal::Confirm { .. })));
    app.on_event(especial(KeyCode::Esc));

    assert!(matches!(app.mode, Mode::Normal));
    assert!(d.path().join("a.txt").exists(), "el archivo sigue ahí");
}

#[test]
fn cortar_y_pegar_mueve_a_la_carpeta_destino() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"hola").unwrap();
    fs::create_dir(d.path().join("destino")).unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    // El cursor arranca en "destino" (las carpetas van primero); bajamos a "a.txt".
    app.on_event(tecla('j'));
    assert_eq!(app.selected().unwrap().name, "a.txt");
    app.on_event(tecla('x'));
    assert_eq!(app.clipboard.as_ref().unwrap().items.len(), 1);

    app.on_event(tecla('k'));
    app.on_event(tecla('l')); // entra en "destino"
    app.on_event(tecla('p'));
    assert!(matches!(app.mode, Mode::Modal(Modal::Confirm { .. })));
    app.on_event(especial(KeyCode::Enter));

    assert_eq!(fs::read(d.path().join("destino/a.txt")).unwrap(), b"hola");
    assert!(!d.path().join("a.txt").exists());
    assert!(app.clipboard.is_none(), "el portapapeles se vacía tras pegar");
}

#[test]
fn el_borrado_permanente_exige_escribir_el_nombre_exacto() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("importante.txt"), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(AppEvent::Key(KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT)));
    match &app.mode {
        Mode::Modal(Modal::TypeToConfirm { expected, .. }) => {
            assert_eq!(expected, "importante.txt");
        }
        _ => panic!("debería pedir escribir el nombre"),
    }

    // Con el nombre incompleto, enter no hace nada.
    for c in "impor".chars() {
        app.on_event(tecla(c));
    }
    app.on_event(especial(KeyCode::Enter));
    assert!(d.path().join("importante.txt").exists(), "no se borra sin el nombre completo");

    for c in "tante.txt".chars() {
        app.on_event(tecla(c));
    }
    app.on_event(especial(KeyCode::Enter));
    assert!(!d.path().join("importante.txt").exists());
}
```

- [ ] **Step 2: Verificar que falla**

Run: `cargo test --test operaciones 2>&1 | tail -20`

- [ ] **Step 3: Implementar**

Reglas exactas:

1. **`r`** → `Modal::Input` con `buffer` = nombre actual y `cursor` = posición del último `.` (o final si no hay extensión), `action: PendingAction::Rename(path)`.
2. **`x`** → `clipboard = Some(Cut { items: targets(), origin: cwd.clone() })`, limpia marcas, toast informativo.
3. **`p`** → si hay `clipboard`, `Modal::Confirm` con `PendingAction::Paste { items, dest: cwd }`, cuerpo mostrando origen, destino y conteo.
4. **`d`** → `Modal::Confirm` severidad `Warn`, título «Mover a la Papelera», cuerpo con cada nombre y su peso, `PendingAction::Trash(targets())`.
5. **`D`** → `Modal::TypeToConfirm` severidad `Danger`; `expected` es el nombre del elemento si es uno solo, o la palabra `borrar` si son varios.
6. En modo `Modal`: `Esc` siempre cierra sin ejecutar; `Enter` ejecuta salvo en `TypeToConfirm` con `buffer != expected`, donde no hace nada. `Input` acepta caracteres y `Backspace` moviendo `cursor`.
7. **Ejecución**: las operaciones corren en un hilo aparte y reportan por `AppEvent::OpProgress` / `AppEvent::OpDone`. Mientras corren, `mode = Modal(Modal::Progress { .. })`. Al recibir `OpDone`:
   - `sizes.invalidate()` sobre cada ruta afectada y sobre `cwd`,
   - `reload()`,
   - toast resumen: «3 movidos» o «3 movidos, 1 falló»,
   - si hubo errores, `Modal::Report` con una línea por elemento fallido.
8. `rename` es lo bastante rápido para ejecutarse en línea, sin hilo ni modal de progreso.

- [ ] **Step 4: Verificar que pasa**

Run: `cargo test 2>&1 | tail -25`
Esperado: todo verde.

- [ ] **Step 5: Comprobación manual sobre el T9**

```bash
cargo run --quiet -- /Volumes/T9/projects
```
Crea una carpeta de pruebas, renombra algo, córtalo y pégalo en otra carpeta, mándalo a la Papelera y comprueba en Finder que aparece ahí.

- [ ] **Step 6: Commit**

```bash
git add -A
git commit -m "feat: renombrar, mover, papelera y borrado permanente con confirmación"
```

---

## Task 15: Pulido y documentación

**Files:**
- Modify: `src/main.rs`, `src/app.rs`
- Create: `README.md`

**Interfaces:**
- Consumes: todo.
- Produces: el binario terminado.

**Secuencial.** Sí commitea.

- [ ] **Step 1: Verificar la suite completa**

```bash
cargo test 2>&1 | tail -30
cargo clippy --all-targets -- -D warnings 2>&1 | tail -20
cargo build --release 2>&1 | tail -5
```
Esperado: todo verde, cero warnings.

- [ ] **Step 2: Añadir `--help` y `--icons`**

En `main.rs`, si los argumentos incluyen `--help` o `-h`, imprime por stdout y sale con 0 **sin entrar en la TUI**:

```
fm — gestor de archivos para terminal

USO:
    fm [OPCIONES] [DIRECTORIO]

OPCIONES:
    --icons     usa iconos de Nerd Font en vez de glifos unicode
    -h, --help  muestra esta ayuda

Dentro de la aplicación, «?» abre la lista completa de atajos.
```

- [ ] **Step 3: Escribir el README**

`README.md` con: qué es, captura del layout en bloque de código, instalación (`cargo install --path .`), tabla de atajos idéntica a la del modal de ayuda, y la nota de que `*` al principio de una búsqueda la vuelve recursiva.

- [ ] **Step 4: Prueba manual final**

```bash
cargo run --release --quiet -- ~
```
Recorre: navegación, `.`, ordenar por peso y ver los spinners llenarse, `/` local, `/` con `*`, marcar con espacio, renombrar, cortar/pegar, papelera, `?`, `q`. La terminal debe quedar intacta.

- [ ] **Step 5: Commit**

```bash
git add -A
git commit -m "feat: ayuda por línea de comandos, iconos opcionales y README"
```

---

## Autorrevisión del plan

**Cobertura del spec.** Cada sección tiene tarea asignada: §5 arquitectura → T1; §6 pesos → T6 (`dir_size`, generación, caché, parcial, `approx`, no seguir enlaces) y T8 (encolado solo de lo visible, reanclado del cursor al reordenar); §7 búsqueda → T7 + T13, incluida la regla del `*`, el recorrido único por sesión y el límite de 200 000; §8 operaciones → T4 + T14, incluidos `CrossesDevices`, el renombrado que solo cambia capitalización, mover dentro de sí misma y los fallos parciales; §9 interfaz → T5, T9, T10, T11, T12, con el debounce de la vista previa dentro de T8; §10 atajos → tabla de T8 y modal de ayuda de T12; §11 errores → panic hook y guard en T1, toasts en T11, `Modal::Report` en T12 y T14; §12 pruebas → tests en cada tarea; §14 riesgos → los dos primeros ya están retirados por sonda (la Papelera funciona en el exFAT del T9 y `rename` entre volúmenes falla de verdad con `CrossesDevices`).

**Sin marcadores de posición.** No queda ningún «TBD», «pendiente» ni «similar a la tarea N». Las tareas 13 y 14 describen reglas numeradas en vez de código porque son cableado sobre `App`, cuya forma exacta la fija la tarea 8; sus tests sí son código completo y son el contrato real.

**Consistencia de tipos.** `SizeState` se usa igual en T2, T6, T8, T9 y T10. `Progress` solo aparece en T4. `filter_local` devuelve `Vec<usize>` en T7 y así se consume en T13. `Entry::is_dir` se usa en T3, T5, T9, T10 y T11 con la misma semántica de enlace a carpeta. `App::targets` lo definen T8 y lo consumen T13 y T14.

**Ajuste hecho durante la revisión:** la tarea 8 añade `[lib]` a `Cargo.toml` y crea `src/lib.rs`, porque los tests de integración de las tareas 9 a 14 necesitan importar el crate. Sin eso, `tests/*.rs` no compilaría. Es la única excepción a «solo la tarea 1 toca `Cargo.toml`».
