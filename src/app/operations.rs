// --- Operaciones de archivo -------------------------------------------------
//
// Este bloque es el único de la aplicación que puede llegar a `fs::ops`, y
// solo tiene una puerta: [`App::confirm`], a la que únicamente se llega
// desde `on_key_modal` con un `Enter` aceptado. Las teclas de la vista
// normal (`r`, `x`, `p`, `d`, `D`) construyen el diálogo y paran ahí.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::Instant;

use crate::config::{DIALOG_LIST_MAX, PROGRESS_THROTTLE};
use crate::event::AppEvent;
use crate::fs::format;
use crate::fs::ops;

use super::App;
use super::state::{Cut, Modal, Mode, PendingAction, Severity};
// `text` entra también sin desglosar porque `items` se llama igual que varias
// variables locales de este archivo, y una función y un valor comparten
// espacio de nombres: `text::items(n)` es lo que evita la colisión.
use super::text::{self, cursor_antes_de_la_extension, nombre_de};

/// El trabajo que un hilo aparte va a ejecutar sobre un lote de rutas. Es lo
/// que queda de una `PendingAction` **ya confirmada**: construir uno solo es
/// posible desde [`App::confirm`].
enum Job {
    Move { dest: PathBuf },
    Trash,
    Delete,
}

// Los diálogos de las cuatro operaciones, la puerta que las autoriza y el
// hilo que las ejecuta.
impl App {
    /// `r`: pide el nombre nuevo. El buffer arranca con el actual y el cursor
    /// justo antes de la extensión, que es donde se escribe casi siempre.
    pub(super) fn ask_rename(&mut self) {
        let Some(e) = self.selected() else { return };
        let (path, nombre) = (e.path.clone(), e.name.clone());
        self.mode = Mode::Modal(Modal::Input {
            title: format!("Rename \"{nombre}\""),
            cursor: cursor_antes_de_la_extension(&nombre),
            buffer: nombre,
            action: PendingAction::Rename(path),
        });
    }

    /// `x`: guarda los objetivos en el portapapeles. No toca el disco; lo que
    /// mueve es `p`, y solo tras confirmarlo.
    pub(super) fn cut(&mut self) {
        let items = self.targets();
        if items.is_empty() {
            self.toast("Nothing to cut", Severity::Warn);
            return;
        }
        let n = items.len();
        self.clipboard = Some(Cut { items, origin: self.cwd.clone() });
        self.marks.clear();
        // «cut» es invariable, así que solo la cifra cambia con el número.
        self.toast(format!("{n} cut · p to paste here"), Severity::Info);
    }

    /// `p`: confirmación del pegado, con origen, destino y cuántos son.
    pub(super) fn ask_paste(&mut self) {
        let Some(cut) = self.clipboard.clone() else {
            self.toast("Nothing has been cut", Severity::Warn);
            return;
        };
        if cut.origin == self.cwd {
            // `ops::move_one` trataría esto como un éxito que no mueve nada, y
            // el resumen diría «3 moved» sin haber movido ninguno.
            self.toast("Source and destination are the same folder", Severity::Warn);
            return;
        }
        // Las dos etiquetas van rellenas hasta la misma columna para que el
        // origen y el destino queden alineados uno debajo del otro.
        let body = vec![
            format!("From  {}", format::tilde(&cut.origin)),
            format!("To    {}", format::tilde(&self.cwd)),
            String::new(),
            text::items(cut.items.len()),
        ];
        self.mode = Mode::Modal(Modal::Confirm {
            title: "Move here".to_string(),
            body,
            action: PendingAction::Paste { items: cut.items, dest: self.cwd.clone() },
            severity: Severity::Warn,
        });
    }

    /// `d`: confirmación de la Papelera, enumerando qué se va y cuánto pesa.
    pub(super) fn ask_trash(&mut self) {
        let items = self.targets();
        if items.is_empty() {
            return;
        }
        self.mode = Mode::Modal(Modal::Confirm {
            title: "Move to Trash".to_string(),
            body: self.describir(&items),
            action: PendingAction::Trash(items),
            severity: Severity::Warn,
        });
    }

    /// `D`: borrado permanente. Es la única operación que no acepta una tecla
    /// como consentimiento: hay que escribir el nombre exacto del elemento, o
    /// la palabra «delete» cuando son varios. Es también la más destructiva
    /// de las cuatro, así que el cuerpo nombra cada elemento con su peso
    /// exactamente igual que `ask_trash`: un recuento sin nombres no es pedir
    /// consentimiento de verdad.
    pub(super) fn ask_delete_permanent(&mut self) {
        let items = self.targets();
        let Some(primero) = items.first() else { return };
        let (title, expected) = if items.len() == 1 {
            ("PERMANENT deletion".to_string(), nombre_de(primero))
        } else {
            (
                format!("PERMANENT deletion of {}", text::items(items.len())),
                "delete".to_string(),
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
    pub(super) fn confirm(&mut self) {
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
                    format!("Moving {}…", text::items(n)),
                    "moved",
                );
            }
            (PendingAction::Trash(items), _) => {
                let n = items.len();
                self.spawn_op(
                    Job::Trash,
                    items,
                    format!("Moving {} to Trash…", text::items(n)),
                    "moved to Trash",
                );
            }
            (PendingAction::DeletePermanent(items), _) => {
                let n = items.len();
                self.spawn_op(
                    Job::Delete,
                    items,
                    format!("Deleting {}…", text::items(n)),
                    "deleted",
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
                self.toast(format!("Renamed to \"{}\"", nombre_de(&destino)), Severity::Info);
            }
            Err(err) => self.toast(format!("Could not rename: {err}"), Severity::Danger),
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
    /// corta a `DIALOG_LIST_MAX` para que el diálogo siga cabiendo en la
    /// pantalla.
    fn describir(&self, paths: &[PathBuf]) -> Vec<String> {
        let mut lineas: Vec<String> = paths
            .iter()
            .take(DIALOG_LIST_MAX)
            .map(|p| {
                let barra = if self.es_dir(p) { "/" } else { "" };
                format!("{}{barra}  ({})", nombre_de(p), self.peso_de(p))
            })
            .collect();
        if paths.len() > DIALOG_LIST_MAX {
            lineas.push(format!("… and {} more", paths.len() - DIALOG_LIST_MAX));
        }
        lineas
    }

    fn es_dir(&self, path: &Path) -> bool {
        self.entries.iter().any(|e| e.path == path && e.is_dir())
    }

    /// El peso que se enseña junto al nombre en un diálogo. El de una carpeta
    /// puede no estar calculado todavía; más vale decir «folder» que enseñar
    /// el punto con el que la lista dibuja un peso pendiente.
    fn peso_de(&self, path: &Path) -> String {
        match self.entries.iter().find(|e| e.path == path) {
            Some(e) if !e.is_dir() => format::size(e.len),
            Some(_) => self
                .sizes
                .get(path)
                .bytes()
                .map_or_else(|| "folder".to_string(), format::size),
            None => "?".to_string(),
        }
    }

    /// Espera a que termine la operación de archivo en vuelo, si la hay.
    pub fn join_op(&mut self) {
        if let Some(h) = self.op.take() {
            let _ = h.join();
        }
    }
}
