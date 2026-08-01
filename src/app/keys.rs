// --- Key map ----------------------------------------------------------------
//
// The only key-to-action translation in the application, with one map per
// mode: the one for the normal view and the one for the modals. The search
// bar's lives in `search`, next to the rest of the search. No key here
// reaches the disk on its own: the six that touch it open a dialog and
// stop there.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::config::{CLAUDE_COMMAND, NEW_FILE_EXTENSIONS};

use super::App;
use super::editing::{delete_back, insert, move_left, move_right};
use super::state::{Flow, Modal, Mode, PendingAction};

/// What to do with the modal after processing a key. It exists to separate
/// the buffer mutation (which needs `&mut self.mode`) from the reaction
/// (which needs all of `&mut self`).
enum Response {
    Nothing,
    Close,
    Confirm,
    /// `Esc` over a command that is running. It is not a `Close`: what it ends
    /// is the command, and the box comes down when the report of what it wrote
    /// arrives.
    Cancel,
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

            // A command run in the folder of the middle column, with its
            // output brought back inside `fm` instead of into a terminal
            // nobody asked to be taken to. Like the six that change the disk,
            // the key only opens the dialog and stops there: what is typed is
            // the action, and it only runs after an `Enter` on it.
            KeyCode::Char('t') => self.ask_run_command(),

            // The terminal tab `t` used to open, now asking where it goes.
            // Nothing is opened here either: `T` and `C` share one dialog, and
            // the key that answers it is the one that opens the terminal.
            KeyCode::Char('T') => self.ask_terminal("Open terminal here", None),

            // That same terminal with Claude Code already running in it, which
            // is `T` plus the command that gets typed into it every day.
            KeyCode::Char('C') => self.ask_terminal("Claude Code here", Some(claude_command())),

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

            // The five operations that change the disk, over seven keys: `a`
            // and `A` are two doors into the same `create` —a file and a
            // folder— and `x` and `p` the two halves of a move. Not one of
            // them reaches the disk here: they open a dialog and wait.
            KeyCode::Char('a') => self.ask_create(),
            KeyCode::Char('A') => self.ask_create_dir(),
            KeyCode::Char('r') => self.ask_rename(),
            KeyCode::Char('x') => self.cut(),
            KeyCode::Char('p') => self.ask_paste(),
            KeyCode::Char('d') => self.ask_trash(),
            KeyCode::Char('D') => self.ask_delete_permanent(),

            // Copying to the system pasteboard is not one of them, and that is
            // why it opens no dialog: it reads the paths and hands them to the
            // operating system, and everything that was on the disk before is
            // still there afterwards.
            KeyCode::Char('y') => self.copy_to_pasteboard(),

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

                // One key, one answer: the key that picks is the key that
                // confirms, and there is no `Enter` to press afterwards. Only
                // the keys of its own options are taken —the dialog's, not a
                // list written out again here— and any other one leaves it
                // exactly as it was: a dialog is not accepted by a stray
                // keypress, which is the rule the other five already follow.
                Modal::Choice { options, picked, .. } => match k.code {
                    KeyCode::Esc => Response::Close,
                    KeyCode::Char(c) if typable && options.iter().any(|(key, _)| *key == c) => {
                        *picked = Some(c);
                        Response::Confirm
                    }
                    _ => Response::Nothing,
                },

                // While the command runs, `Esc` kills it. The box is not
                // closed here: it stays up until the report of what the
                // command had written arrives, which is what keeps that report
                // from landing on top of a dialog opened in the meantime.
                // Anything else is ignored, and Ctrl-C —handled above, from
                // any mode— is still the way out of the application.
                Modal::Running { .. } => match k.code {
                    KeyCode::Esc => Response::Cancel,
                    _ => Response::Nothing,
                },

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

                Modal::Input { buffer, cursor, action, .. } => match k.code {
                    KeyCode::Esc => Response::Close,
                    KeyCode::Enter => Response::Confirm,
                    // Picking the extension without leaving the dialog, and
                    // only in the one that makes files: `Create` and nothing
                    // else. In the rename dialog the name already carries the
                    // extension of its file, and in the folder one there is no
                    // extension to offer at all; swapping it for the next one
                    // on a list is not what anybody was asking for by pressing
                    // Tab in either of them.
                    KeyCode::Tab if matches!(action, PendingAction::Create(_)) => {
                        cycle_extension(buffer, cursor);
                        Response::Nothing
                    }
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
            Response::Cancel => self.cancel_command(),
            Response::Quit => return Flow::Quit,
        }
        Flow::Continue
    }
}

/// What `C` runs in the tab it opens: `FM_CLAUDE` when it says something and
/// `CLAUDE_COMMAND` when it does not. An `FM_CLAUDE` that is there but empty
/// —`FM_CLAUDE= fm`— is not an override, read exactly as `terminal::detect`
/// reads an empty `FM_TERMINAL`: honouring it would open a tab with nothing to
/// run in it, the default that did know what to run already discarded.
fn claude_command() -> String {
    std::env::var("FM_CLAUDE")
        .ok()
        .map(|command| command.trim().to_string())
        .filter(|command| !command.is_empty())
        .unwrap_or_else(|| CLAUDE_COMMAND.to_string())
}

/// Swaps the name's extension for the next one in `NEW_FILE_EXTENSIONS`, and
/// adds the first one if it does not carry any yet. It is what `Tab` does in
/// the "New file" dialog: choosing the extension without leaving it, without
/// remembering how it is spelled and without a second menu.
fn cycle_extension(buffer: &mut String, cursor: &mut usize) {
    let next = match NEW_FILE_EXTENSIONS.iter().position(|e| ends_with_extension(buffer, e)) {
        Some(i) => {
            // The one it has comes off before the next one goes on: without
            // this, Tab would pile them up ("notes.md.txt"). The list wraps
            // around, so holding Tab down goes over it again and again.
            let current = NEW_FILE_EXTENSIONS[i];
            buffer.truncate(buffer.len() - current.len() - 1);
            NEW_FILE_EXTENSIONS[(i + 1) % NEW_FILE_EXTENSIONS.len()]
        }
        None => NEW_FILE_EXTENSIONS[0],
    };
    buffer.push('.');
    buffer.push_str(next);
    // Right before the dot, which is where the name goes on being written:
    // the same place `text::cursor_before_extension` leaves it when renaming.
    // It is computed from the extension just written instead of asking that
    // function because of the name that is still empty: on ".md" the rename
    // rule reads the leading dot as a hidden file —and it is right to, that is
    // what ".gitignore" is— and sends the cursor to the end, where whatever
    // gets typed would land after the extension (".mdnotes").
    *cursor = buffer.len() - next.len() - 1;
}

/// Does this name end in this extension? The dot is part of the question: "sh"
/// is the extension of "run.sh", but not of "bash".
fn ends_with_extension(name: &str, extension: &str) -> bool {
    name.strip_suffix(extension).is_some_and(|rest| rest.ends_with('.'))
}
