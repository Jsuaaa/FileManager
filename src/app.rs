//! Estado de la aplicación y traducción de eventos a mutaciones.
//!
//! TAREA 8: aquí están todos los tipos ya definitivos, pero de los métodos de
//! `App` solo están hechos `new` (lo mínimo para arrancar) y `on_event` (salir
//! con `q`). El resto son cuerpos por rellenar.
#![allow(dead_code, unused_variables)]

use std::collections::HashSet;
use std::path::PathBuf;

use crossbeam_channel::Sender;
use ratatui::crossterm::event::KeyCode;
use ratatui::widgets::ListState;

use crate::event::AppEvent;
use crate::fs::entry::Entry;
use crate::fs::listing::ListOptions;
use crate::fs::search::{Query, RecursiveSearch};
use crate::fs::sizer::SizeService;
use crate::ui::preview::Preview;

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
    pub marks: HashSet<PathBuf>,
    pub clipboard: Option<Cut>,
    pub mode: Mode,
    pub sizes: SizeService,
    pub opts: ListOptions,
    pub toast: Option<Toast>,
    pub last_query: Option<String>,
    pub search: Option<RecursiveSearch>,
    pub icons: bool,
    /// Contador para animar el spinner.
    pub frame: usize,
    /// Filas visibles de la columna central.
    pub viewport: usize,
    pub tx: Sender<AppEvent>,
}

impl App {
    pub fn new(cwd: PathBuf, icons: bool, tx: Sender<AppEvent>) -> anyhow::Result<App> {
        let sizes = SizeService::new(4, tx.clone());
        let app = App {
            cwd,
            // TAREA 8: aquí va `reload()`, que llena `entries`, `filtered`,
            // el listado del padre, la vista previa y pide los pesos visibles.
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
            sizes,
            opts: ListOptions::default(),
            toast: None,
            last_query: None,
            search: None,
            icons,
            frame: 0,
            viewport: 20,
            tx,
        };
        Ok(app)
    }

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

    pub fn selected(&self) -> Option<&Entry> {
        todo!("TAREA 8")
    }

    /// Marcados, o el del cursor si no hay marcas.
    pub fn targets(&self) -> Vec<PathBuf> {
        todo!("TAREA 8")
    }

    pub fn move_cursor(&mut self, delta: isize) {
        todo!("TAREA 8")
    }

    pub fn enter(&mut self) {
        todo!("TAREA 8")
    }

    pub fn leave(&mut self) {
        todo!("TAREA 8")
    }

    pub fn goto(&mut self, dir: PathBuf) {
        todo!("TAREA 8")
    }

    pub fn reload(&mut self) {
        todo!("TAREA 8")
    }

    pub fn toast(&mut self, text: impl Into<String>, severity: Severity) {
        todo!("TAREA 8")
    }

    pub fn request_visible_sizes(&mut self) {
        todo!("TAREA 8")
    }
}
