// --- Mapa de teclas ---------------------------------------------------------
//
// La única traducción de tecla a acción que hay en la aplicación, con un
// mapa por modo: el de la vista normal y el de los modales. El del buscador
// vive en `search`, junto al resto de la búsqueda. Ninguna tecla de aquí
// llega al disco por su cuenta: las cuatro destructivas abren un diálogo y
// se paran ahí.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::App;
use super::editing::{borrar_atras, insertar, mover_derecha, mover_izquierda};
use super::state::{Flow, Modal, Mode};

/// Qué hacer con el modal tras procesar una tecla. Existe para separar la
/// mutación del buffer (que necesita `&mut self.mode`) de la reacción (que
/// necesita `&mut self` entero).
enum Respuesta {
    Nada,
    Cerrar,
    Confirmar,
    Salir,
}

// Qué hace cada tecla y a cuál de los dos mapas —vista normal o modal— va.
impl App {
    pub(super) fn on_key(&mut self, k: KeyEvent) -> Flow {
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
}
