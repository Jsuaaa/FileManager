//! Arranque de la terminal y bucle de eventos. Todo lo demás vive en la
//! librería `fm` (`src/lib.rs`), que es lo que testea `tests/`.
use std::panic;
use std::path::PathBuf;

use anyhow::Result;
use ratatui::DefaultTerminal;

use fm::app::{App, Flow};
use fm::event::Events;
use fm::ui;

/// Restaura la terminal pase lo que pase. Sin esto, un panic deja la shell inutilizable.
struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

fn main() -> Result<()> {
    // `--help` / `-h` termina aquí, antes de tocar la terminal: ni guard ni
    // hook de panic hacen falta para imprimir dos líneas y salir con 0.
    if std::env::args().any(|a| a == "--help" || a == "-h") {
        println!("{}", help_text());
        return Ok(());
    }

    let icons = std::env::args().any(|a| a == "--icons");
    // `skip(1)` deja fuera el nombre del propio binario, que si no sería
    // siempre el primer argumento «que no empieza por --».
    let start = std::env::args()
        .skip(1)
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

/// El texto de `--help` / `-h`, aparte de `main` para poder comprobarlo sin
/// tener que capturar stdout.
fn help_text() -> &'static str {
    "\
fm — gestor de archivos para terminal

USO:
    fm [OPCIONES] [DIRECTORIO]

OPCIONES:
    --icons     usa iconos de Nerd Font en vez de glifos unicode
    -h, --help  muestra esta ayuda

Dentro de la aplicación, «?» abre la lista completa de atajos."
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_ayuda_documenta_el_uso_y_las_dos_opciones() {
        let t = help_text();
        assert!(t.starts_with("fm — gestor de archivos para terminal"));
        assert!(t.contains("USO:"));
        assert!(t.contains("fm [OPCIONES] [DIRECTORIO]"));
        assert!(t.contains("--icons"));
        assert!(t.contains("-h, --help"));
    }
}
