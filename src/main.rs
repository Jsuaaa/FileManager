//! Terminal start-up and event loop. Everything else lives in the `fm`
//! library (`src/lib.rs`), which is what `tests/` exercises.
use std::panic;
use std::path::PathBuf;

use anyhow::Result;
use ratatui::DefaultTerminal;
use ratatui_image::picker::Picker;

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

    // Before `ratatui::init()`, and not as a matter of taste: the query writes
    // to stdout and reads the terminal's answer from stdin with raw mode
    // turned on, and it turns it back off when it is done. Run after `init`,
    // that last step would leave ratatui convinced the terminal is raw when it
    // no longer is, and the application would stop reading keys.
    let picker = image_picker(std::env::var("FM_IMAGE_PROTOCOL").ok().as_deref());

    let terminal = ratatui::init();
    let _guard = TerminalGuard;
    let result = run(terminal, start, icons, picker);
    drop(_guard);
    result
}

/// How images reach the screen: the terminal is asked what it can do, which in
/// Ghostty means Kitty's graphics protocol and real pixels.
///
/// A failed query is not worth a word: with no TTY, or against a terminal that
/// never answers, it falls back to unicode halfblocks. A prettier preview is
/// not a requirement for starting a file manager, and a warning about it on
/// every launch would be.
fn image_picker(forced: Option<&str>) -> Picker {
    if forces_halfblocks(forced) {
        return Picker::halfblocks();
    }
    Picker::from_query_stdio().unwrap_or_else(|_| Picker::halfblocks())
}

/// Whether `FM_IMAGE_PROTOCOL` is asking for the compatible mode, the escape
/// hatch for a terminal where the graphics protocol misbehaves. Anything else
/// —including nothing at all— means asking the terminal.
///
/// It is split from [`image_picker`] because it is the half worth testing: the
/// other one talks to a real terminal.
fn forces_halfblocks(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim().eq_ignore_ascii_case("halfblocks"))
}

fn run(mut terminal: DefaultTerminal, start: PathBuf, icons: bool, picker: Picker) -> Result<()> {
    let events = Events::new();
    let mut app = App::new(start, icons, events.tx.clone())?;
    app.picker = picker;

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

ENVIRONMENT:
    FM_TERMINAL         command that \"T\" runs to open a terminal here, with
                        {} standing for the folder and an optional {cmd} for
                        the command to run in it. Overrides the terminal
                        detected from TERM_PROGRAM. Splits are Ghostty only;
                        anything else opens a tab and says so.
    FM_CLAUDE           command that \"C\" runs in the terminal it opens
                        (default: claude).
    FM_IMAGE_PROTOCOL   set to \"halfblocks\" to draw image previews with
                        unicode blocks instead of the terminal's graphics
                        protocol.

Inside the app, \"?\" opens the full list of shortcuts."
}

#[cfg(test)]
mod tests {
    use super::*;

    // The escape hatch has to answer to its own value and to nothing else: a
    // typo silently forcing the compatible mode would look exactly like a
    // terminal that cannot do graphics, and there would be no way to tell.
    #[test]
    fn the_image_protocol_override_only_answers_to_its_own_value() {
        assert!(forces_halfblocks(Some("halfblocks")));
        assert!(forces_halfblocks(Some("Halfblocks")));
        assert!(forces_halfblocks(Some(" halfblocks ")));
        assert!(!forces_halfblocks(None));
        assert!(!forces_halfblocks(Some("")));
        assert!(!forces_halfblocks(Some("kitty")));
        assert!(!forces_halfblocks(Some("half")));
    }

    #[test]
    fn the_help_documents_the_usage_and_both_options() {
        let t = help_text();
        assert!(t.starts_with("fm — a terminal file manager"));
        assert!(t.contains("USAGE:"));
        assert!(t.contains("fm [OPTIONS] [DIRECTORY]"));
        assert!(t.contains("--icons"));
        assert!(t.contains("-h, --help"));
    }

    // Every environment variable the application reads has to be listed here:
    // one that only exists in the source is one nobody is going to find, and
    // these three are the whole answer to "it does not do what I want on my
    // terminal".
    #[test]
    fn the_help_documents_every_environment_variable_that_is_read() {
        let t = help_text();
        for var in ["FM_TERMINAL", "FM_CLAUDE", "FM_IMAGE_PROTOCOL"] {
            assert!(t.contains(var), "--help says nothing about {var}");
        }
    }

    /// A key named here is a promise, and this text broke one without a word:
    /// `t` stopped opening a terminal the day it started running commands, and
    /// `--help` went on saying it did. This is the cheapest place to notice it
    /// the next time a key moves.
    #[test]
    fn the_help_names_the_key_that_really_opens_a_terminal() {
        let t = help_text();
        assert!(
            t.contains("\"T\" runs to open a terminal"),
            "--help has to say that FM_TERMINAL belongs to T: {t}"
        );
        assert!(
            !t.contains("\"t\" runs to open a terminal"),
            "and it must not go on promising that t opens one: {t}"
        );
    }
}
