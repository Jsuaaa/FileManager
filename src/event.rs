//! Unified event channel: keyboard, resize, tick and the messages sent by the
//! background threads (sizes, search and operations).

use std::path::PathBuf;
use std::thread;

use crossbeam_channel::{Receiver, Sender, unbounded};
use ratatui::crossterm::event::{self, Event, KeyEvent, KeyEventKind};

use crate::command::Output;
use crate::config::TICK;
use crate::fs::ops::OpOutcome;
use crate::fs::sizer::SizeState;

pub enum AppEvent {
    Key(KeyEvent),
    Resize(u16, u16),
    Size { path: PathBuf, state: SizeState },
    /// A batch of paths from the recursive search. `truncated` is reported by
    /// the walk itself when it hits the path cap: deducing it from
    /// `paths.len()` does not work —the walk stops *on* reaching it, so the
    /// count that arrives never exceeds it— and the warning was unreachable.
    SearchBatch { paths: Vec<PathBuf>, done: bool, truncated: bool },
    OpProgress { done: u64, total: u64 },
    OpDone { outcomes: Vec<OpOutcome>, label: String },
    /// What the command `t` launched left behind. It comes back through this
    /// channel and not as a return value for the same reason the file
    /// operations do: the loop goes on drawing —and answering `Esc`— while a
    /// build that takes three minutes runs.
    CommandDone { output: Output },
    Tick,
}

pub struct Events {
    pub tx: Sender<AppEvent>,
    rx: Receiver<AppEvent>,
}

// `Events::new()` takes no arguments, so clippy would ask for a `Default`.
// A `Default` that spawns two threads would be worse: the allow stays.
#[allow(clippy::new_without_default)]
impl Events {
    pub fn new() -> Events {
        let (tx, rx) = unbounded();

        let keys = tx.clone();
        thread::spawn(move || {
            loop {
                match event::read() {
                    // Without the Press filter, every key arrives twice on the
                    // terminals that also report the Release.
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
                thread::sleep(TICK);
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
