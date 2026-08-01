// --- Key map ----------------------------------------------------------------
//
// The only key-to-action translation in the application, with one map per
// mode: the one for the normal view and the one for the modals. The search
// bar's lives in `search`, next to the rest of the search. No key here
// reaches the disk on its own: the four destructive ones open a dialog and
// stop there.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::App;
use super::editing::{delete_back, insert, move_left, move_right};
use super::state::{Flow, Modal, Mode};

/// What to do with the modal after processing a key. It exists to separate
/// the buffer mutation (which needs `&mut self.mode`) from the reaction
/// (which needs all of `&mut self`).
enum Response {
    Nothing,
    Close,
    Confirm,
    Quit,
}

// What each key does and which of the two maps —normal view or modal— it
// belongs to.
impl App {
    pub(super) fn on_key(&mut self, k: KeyEvent) -> Flow {
        // Ctrl-C quits from wherever, and in particular with an operation in
        // flight: if the thread gets stuck —a network volume, a
        // `remove_dir_all` over a huge tree— this is the way out. It is safe:
        // `self.op` is a `JoinHandle` nobody is waiting on, so the thread goes
        // away with the process. What it is not, and the README says so, is a
        // cancellation: whatever the operation had already done stays done.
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
            let half = (self.viewport / 2).max(1) as isize;
            match k.code {
                KeyCode::Char('d') => self.move_cursor(half),
                KeyCode::Char('u') => self.move_cursor(-half),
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
                // The cached size of the folder (and that of its ancestors)
                // stops being valid: rereading recomputes it instead of
                // serving the copy.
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

            // The four operations that change the disk. None of these keys
            // runs anything: they all open a dialog and wait.
            KeyCode::Char('r') => self.ask_rename(),
            KeyCode::Char('x') => self.cut(),
            KeyCode::Char('p') => self.ask_paste(),
            KeyCode::Char('d') => self.ask_trash(),
            KeyCode::Char('D') => self.ask_delete_permanent(),

            _ => {}
        }
        Flow::Continue
    }

    /// The key map of the modals. `Esc` always closes without running
    /// anything; `Enter` confirms, except in `TypeToConfirm` while what has
    /// been typed does not match exactly what is expected. Any other key that
    /// is not text editing is ignored: a dialog is not accepted by a stray
    /// keypress.
    fn on_key_modal(&mut self, k: KeyEvent) -> Flow {
        // Ctrl and Alt stay free for shortcuts: they are not typed.
        let typable = !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);

        let response = {
            let Mode::Modal(modal) = &mut self.mode else { return Flow::Continue };
            match modal {
                // The help decides nothing: it closes with whatever key.
                Modal::Help => Response::Close,

                // While the thread is working there is nothing to confirm, and
                // closing the dialog would allow a second operation to be
                // opened on top of it. Quitting, though, yes: an operation
                // that cannot be cancelled must not on top of that hijack the
                // application until it finishes.
                Modal::Progress { .. } => match k.code {
                    KeyCode::Char('q') => Response::Quit,
                    _ => Response::Nothing,
                },

                Modal::Report { lines, scroll, .. } => match k.code {
                    KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => Response::Close,
                    KeyCode::Char('j') | KeyCode::Down => {
                        let last = lines.len().saturating_sub(1);
                        let last = u16::try_from(last).unwrap_or(u16::MAX);
                        *scroll = scroll.saturating_add(1).min(last);
                        Response::Nothing
                    }
                    KeyCode::Char('k') | KeyCode::Up => {
                        *scroll = scroll.saturating_sub(1);
                        Response::Nothing
                    }
                    _ => Response::Nothing,
                },

                Modal::Confirm { .. } => match k.code {
                    KeyCode::Esc => Response::Close,
                    KeyCode::Enter => Response::Confirm,
                    _ => Response::Nothing,
                },

                Modal::Input { buffer, cursor, .. } => match k.code {
                    KeyCode::Esc => Response::Close,
                    KeyCode::Enter => Response::Confirm,
                    KeyCode::Backspace => {
                        delete_back(buffer, cursor);
                        Response::Nothing
                    }
                    KeyCode::Left => {
                        move_left(buffer, cursor);
                        Response::Nothing
                    }
                    KeyCode::Right => {
                        move_right(buffer, cursor);
                        Response::Nothing
                    }
                    KeyCode::Char(c) if typable => {
                        insert(buffer, cursor, c);
                        Response::Nothing
                    }
                    _ => Response::Nothing,
                },

                // Permanent deletion is not confirmed with a single key: the
                // whole exact name has to be typed. An `Enter` with the text
                // half written, or merely similar, does absolutely nothing.
                Modal::TypeToConfirm { buffer, expected, .. } => match k.code {
                    KeyCode::Esc => Response::Close,
                    KeyCode::Enter if buffer == expected => Response::Confirm,
                    KeyCode::Backspace => {
                        buffer.pop();
                        Response::Nothing
                    }
                    KeyCode::Char(c) if typable => {
                        buffer.push(c);
                        Response::Nothing
                    }
                    _ => Response::Nothing,
                },
            }
        };

        match response {
            Response::Nothing => {}
            Response::Close => self.mode = Mode::Normal,
            Response::Confirm => self.confirm(),
            Response::Quit => return Flow::Quit,
        }
        Flow::Continue
    }
}
