//! Modals: confirmation, text input, permanent deletion, progress, report and
//! help.
//!
//! No operation that touches the disk (rename, move, Trash, permanent
//! deletion) happens without first going through one of these dialogs: they
//! are the user's last chance to stop something irreversible. The border color
//! is the severity signal: cyan to ask for text, yellow for a normal
//! confirmation, red for permanent deletion. This last one is not confirmed
//! with a single key: the exact name of the item has to be typed, and the text
//! only turns green when it matches.
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph, Wrap};

use crate::app::{Modal, Severity};
use crate::config::{
    MODAL_WIDTH_CONFIRM, MODAL_WIDTH_HELP, MODAL_WIDTH_PROGRESS, MODAL_WIDTH_REPORT,
    PROGRESS_BAR_CELLS,
};
use crate::ui::theme;

/// Centers a `w`×`h` rectangle inside `area`, splitting the leftover margin
/// evenly on each side.
pub fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let [_, middle, _] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(h), Constraint::Fill(1)])
            .areas(area);
    let [_, inner, _] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(w), Constraint::Fill(1)])
            .areas(middle);
    inner
}

/// How many rows `line` will take up once wrapped to `inner` columns of width.
/// It approximates the same split that `Wrap` will make (which breaks by word,
/// not by column): dividing by one column less than the real one leaves us a
/// safety margin so we do not fall short when a word break leaves unused space
/// at the end of a row.
fn wrapped_rows(line: &Line, inner: u16) -> u16 {
    let divisor = inner.saturating_sub(1).max(1);
    (line.width() as u16).div_ceil(divisor).max(1)
}

/// Draws the frame common to every modal: it clips the size to the available
/// room (so as not to panic on a tiny terminal) counting the rows the text
/// will take up once wrapped —a long line (a path, the help text) may need
/// more than one row and the border must not clip it without warning—, wipes
/// whatever was underneath and paints the block with its border colored
/// according to `sev`.
fn draw_modal(frame: &mut Frame, area: Rect, title: &str, sev: Severity, body: Vec<Line>, w: u16) {
    let width = w.min(area.width.saturating_sub(4));
    let inner = width.saturating_sub(4); // 2 of border + 2 of horizontal padding
    let rows: u16 = body.iter().map(|l| wrapped_rows(l, inner)).sum();
    let height = (rows + 4).min(area.height.saturating_sub(2));
    let rect = centered(area, width, height);

    // Clear wipes whatever was underneath; without it the modal looks
    // translucent and the three columns show through.
    frame.render_widget(Clear, rect);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::severity_style(sev))
        .padding(Padding::horizontal(1))
        .title(Line::styled(format!(" {title} "), theme::severity_style(sev)));

    frame.render_widget(
        Paragraph::new(body).block(block).wrap(Wrap { trim: false }),
        rect,
    );
}

fn footer(text: &str) -> Line<'static> {
    Line::styled(text.to_string(), Style::new().fg(Color::DarkGray))
}

/// Draws the active modal, whatever its variant. It is called after painting
/// the three columns and the status bar, so it always ends up on top of
/// everything.
pub fn render_modal(frame: &mut Frame, area: Rect, modal: &Modal) {
    match modal {
        Modal::Confirm { title, body, severity, .. } => {
            let mut lines: Vec<Line> = body.iter().map(|l| Line::raw(l.clone())).collect();
            lines.push(Line::raw(""));
            lines.push(footer("enter confirm · esc cancel"));
            draw_modal(frame, area, title, *severity, lines, MODAL_WIDTH_CONFIRM);
        }
        Modal::Input { title, buffer, cursor, .. } => {
            let (left, right) = buffer.split_at((*cursor).min(buffer.len()));
            let lines = vec![
                Line::from(vec![
                    Span::raw(left.to_string()),
                    Span::styled("█", Style::new().fg(theme::ACCENT)),
                    Span::raw(right.to_string()),
                ]),
                Line::raw(""),
                footer("enter confirm · esc cancel"),
            ];
            draw_modal(frame, area, title, Severity::Info, lines, MODAL_WIDTH_CONFIRM);
        }
        Modal::TypeToConfirm { title, body, expected, buffer, .. } => {
            let is_match = buffer == expected;
            // The body —names and sizes of what is about to be destroyed—
            // comes before anything else: it is the first thing that has to be
            // read, not a footnote. Without this, the most destructive action
            // of the application asked for consent without ever saying what it
            // was going to delete.
            let mut lines: Vec<Line> = body.iter().map(|l| Line::raw(l.clone())).collect();
            if !body.is_empty() {
                lines.push(Line::raw(""));
            }
            lines.push(Line::from(vec![
                Span::raw("Type "),
                Span::styled(format!("\"{expected}\""), theme::severity_style(Severity::Danger)),
                Span::raw(" to confirm:"),
            ]));
            lines.push(Line::raw(""));
            lines.push(Line::from(vec![
                Span::raw("> "),
                Span::styled(
                    buffer.clone(),
                    if is_match {
                        Style::new().fg(Color::Green)
                    } else {
                        Style::new().fg(Color::Reset)
                    },
                ),
                Span::styled("█", Style::new().fg(theme::ACCENT)),
            ]));
            lines.push(Line::raw(""));
            lines.push(footer("enter confirm · esc cancel"));
            draw_modal(frame, area, title, Severity::Danger, lines, MODAL_WIDTH_CONFIRM);
        }
        Modal::Progress { label, done, total } => {
            // `total` is measured with `tree_bytes` before the copy starts; if
            // a file grows in the meantime, `done` can end up exceeding
            // `total`. Without the cap at 100, `pct` goes above 100 and
            // "░".repeat(PROGRESS_BAR_CELLS - filled) panics on overflow as
            // soon as the excess goes past about 3 %.
            let pct = if *total == 0 { 0 } else { (done * 100 / total).min(100) };
            let filled = (pct as usize * PROGRESS_BAR_CELLS) / 100;
            let lines = vec![
                Line::raw(label.clone()),
                Line::raw(""),
                Line::from(vec![
                    Span::styled("█".repeat(filled), Style::new().fg(theme::ACCENT)),
                    Span::styled(
                        "░".repeat(PROGRESS_BAR_CELLS - filled),
                        Style::new().fg(Color::DarkGray),
                    ),
                    Span::raw(format!(" {pct}%")),
                ]),
            ];
            draw_modal(frame, area, "Working", Severity::Info, lines, MODAL_WIDTH_PROGRESS);
        }
        Modal::Report { title, lines, scroll } => {
            let body: Vec<Line> = lines
                .iter()
                .skip(*scroll as usize)
                .map(|l| Line::raw(l.clone()))
                .chain(std::iter::once(footer("j/k scroll · esc close")))
                .collect();
            draw_modal(frame, area, title, Severity::Warn, body, MODAL_WIDTH_REPORT);
        }
        Modal::Help => {
            let body: Vec<Line> = HELP.lines().map(|l| Line::raw(l.to_string())).collect();
            draw_modal(frame, area, "Shortcuts", Severity::Info, body, MODAL_WIDTH_HELP);
        }
    }
}

// "Quit" has a section of its own and comes last: `q` answers even with an
// operation in progress —which is when knowing it really matters, because the
// progress bar looks a lot like a hung application— and Ctrl-C quits from any
// mode. That is why `q quit` no longer hangs off the "View" row: it would be
// said twice and in the least useful place.
//
// The table is aligned by hand into fixed-width columns —section 10, key 8,
// description 11, key 8, description 13, key 6 and the rest— and no row goes
// past MODAL_WIDTH_HELP columns. The ones that brush against that cap get
// broken by `Wrap` (the usable interior is four columns less: two of border
// and two of padding) and that is why the height of the box is computed over
// already wrapped rows in `draw_modal`: counting logical lines would leave the
// "Quit" section out.
const HELP: &str = "\
Navigate  j k ↑↓  move       h l ←→  leave/enter  enter open
          g G     top/bottom ^d ^u   half page    ~     go home
View      .       hidden     s       sort         S     reverse
          R       reload     ?       help
Search    /       search (* at the start = recursive)
          n N     next / previous match
Mark      space   mark       ^a      mark all     esc   unmark all
Operate   r       rename     x       cut          p     paste here
          d       to Trash   D       permanent deletion
Quit      q       quit, even with an operation in progress
          ^c      quit from any mode";
