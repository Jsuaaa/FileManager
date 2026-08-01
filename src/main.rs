//! Terminal start-up and event loop. Everything else lives in the `fm`
//! library (`src/lib.rs`), which is what `tests/` exercises.
use std::panic;
use std::path::PathBuf;

use anyhow::Result;
use ratatui::DefaultTerminal;

use fm::app::{App, Flow};
use fm::event::Events;
use fm::ui;

/// Restores the terminal no matter what. Without this, a panic leaves the shell unusable.
struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

fn main() -> Result<()> {
    // `--help` / `-h` ends here, before touching the terminal: neither the
    // guard nor the panic hook are needed to print two lines and exit with 0.
    if std::env::args().any(|a| a == "--help" || a == "-h") {
        println!("{}", help_text());
        return Ok(());
    }

    let icons = std::env::args().any(|a| a == "--icons");
    // `skip(1)` leaves out the name of the binary itself, which would
    // otherwise always be the first argument "that does not start with --".
    let start = std::env::args()
        .skip(1)
        .find(|a| !a.starts_with("--"))
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or(std::env::current_dir()?);

    // The hook runs BEFORE unwinding, so we first put the terminal back into
    // its normal state and only then let the panic print itself.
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

        // Blocks until the first event and then drains the burst, so as not to
        // redraw once per key or per message from the workers.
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

/// The text of `--help` / `-h`, kept apart from `main` so it can be checked
/// without having to capture stdout.
fn help_text() -> &'static str {
    "\
fm — a terminal file manager

USAGE:
    fm [OPTIONS] [DIRECTORY]

OPTIONS:
    --icons     use Nerd Font icons instead of unicode glyphs
    -h, --help  show this help

Inside the app, \"?\" opens the full list of shortcuts."
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_help_documents_the_usage_and_both_options() {
        let t = help_text();
        assert!(t.starts_with("fm — a terminal file manager"));
        assert!(t.contains("USAGE:"));
        assert!(t.contains("fm [OPTIONS] [DIRECTORY]"));
        assert!(t.contains("--icons"));
        assert!(t.contains("-h, --help"));
    }
}
