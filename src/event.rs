//! Canal unificado de eventos: teclado, redimensionado, tick y los mensajes
//! que mandan los hilos de fondo (pesos, búsqueda y operaciones).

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
    /// Un lote de rutas de la búsqueda recursiva. `truncated` lo dice el
    /// propio recorrido cuando topa con el tope de rutas: deducirlo de
    /// `paths.len()` no funciona —el recorrido para *al* alcanzarlo, así que
    /// la cuenta que llega nunca lo supera— y el aviso quedaba inalcanzable.
    SearchBatch { paths: Vec<PathBuf>, done: bool, truncated: bool },
    OpProgress { done: u64, total: u64 },
    OpDone { outcomes: Vec<OpOutcome>, label: String },
    Tick,
}

pub struct Events {
    pub tx: Sender<AppEvent>,
    rx: Receiver<AppEvent>,
}

// `Events::new()` no toma argumentos, así que clippy pediría un `Default`.
// Un `Default` que arranca dos hilos sería peor: se queda el allow.
#[allow(clippy::new_without_default)]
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
