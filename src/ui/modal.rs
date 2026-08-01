//! Modals: confirmation, text input, permanent deletion, one-key choice,
//! progress, running command, report and help.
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
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph, Wrap};
use unicode_width::UnicodeWidthStr;

use crate::app::{Modal, Severity};
use crate::config::{
    HELP_ACTION_WIDTH, HELP_COLUMN_GAP, HELP_KEY_WIDTH, MODAL_WIDTH_CONFIRM, MODAL_WIDTH_HELP,
    MODAL_WIDTH_PROGRESS, MODAL_WIDTH_REPORT, PROGRESS_BAR_CELLS,
};
use crate::fs::format;
use crate::ui::theme;

/// Width of the key column in the choice dialog, so that every action starts
/// at the same one. It is not in `config` with the other proportions because
/// it is not a number anybody would want to tune: it is the width of a single
/// character —which is all the dialog ever asks for— plus the gap that keeps
/// it from touching the word next to it.
const CHOICE_KEY_WIDTH: usize = 4;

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
        Modal::Choice { title, options, .. } => {
            // The key of each option goes in the accent color, the same one the
            // shortcut table paints its keys with: this dialog is answered with
            // one keystroke and nothing else, so which key that is has to be
            // the first thing the eye lands on.
            let mut lines: Vec<Line> = options
                .iter()
                .map(|(key, action)| {
                    Line::from(vec![
                        Span::styled(
                            pad(&key.to_string(), CHOICE_KEY_WIDTH),
                            Style::new().fg(theme::ACCENT),
                        ),
                        Span::raw(action.clone()),
                    ])
                })
                .collect();
            lines.push(Line::raw(""));
            // No "enter confirm" here, unlike every other dialog: the key that
            // picks is the key that confirms, and an Enter that does nothing
            // would be one more thing to try before finding out it is not the
            // way out.
            lines.push(footer("esc cancel"));
            draw_modal(frame, area, title, Severity::Info, lines, MODAL_WIDTH_CONFIRM);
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
        Modal::Running { command, frames } => {
            // `frames` is counted by the tick and read here, which is what lets
            // the spinner turn without `render_modal` being handed anything but
            // the modal.
            let spin = theme::SPINNER[frames % theme::SPINNER.len()];
            let head = format!("{spin} ");
            // The command is cut to one row instead of being left to `Wrap`: a
            // `find / … | xargs …` takes four rows, and every one of them makes
            // the box taller —while it runs, in front of whoever is waiting for
            // it to end—. `wrapped_rows` charges a second row from `inner - 1`
            // columns on, so that is the budget the whole line has, and it is
            // spent in screen columns and not in bytes: a command with accents
            // or CJK in it would otherwise be cut well short of the room it
            // really takes up.
            let inner = usize::from(MODAL_WIDTH_CONFIRM.saturating_sub(4));
            let room = inner.saturating_sub(1).saturating_sub(head.width());
            let lines = vec![
                Line::from(vec![
                    Span::styled(head, Style::new().fg(theme::ACCENT)),
                    Span::raw(format::truncate_right(command, room)),
                ]),
                Line::raw(""),
                footer("esc cancel"),
            ];
            // "Running" and not "Running…": the ellipsis says the thing has not
            // finished, and the spinner right underneath says it better because
            // it actually moves. It reads as the pair it is with the "Working"
            // of `Progress`.
            draw_modal(frame, area, "Running", Severity::Info, lines, MODAL_WIDTH_CONFIRM);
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
            draw_modal(frame, area, "Shortcuts", Severity::Info, help_lines(), MODAL_WIDTH_HELP);
        }
    }
}

/// A block of the shortcut table: a heading and its key/action rows.
struct HelpSection {
    title: &'static str,
    rows: &'static [(&'static str, &'static str)],
}

// The shortcuts are data, not a pre-formatted string: `help_lines` computes the
// alignment from the column widths in `config`. The previous version was a
// single `&str` with three key/action pairs per row, padded by hand with
// spaces; any row that grazed the width of the box got split in two by `Wrap`,
// and the alignment —the only thing that said which key went with which
// action— came apart on screen. One action per line and two columns of
// sections is what a row can no longer outgrow: nothing to align by hand, and
// nothing long enough to wrap.
//
// The two halves of a block do not hold the same number of rows any more:
// "FILES" has eight against the six of "MOVE". A row whose left half is empty
// still pays for it in full, with as many blank columns as a key and an action
// would have taken, so that the key to its right lands under the keys of the
// rows above it; starting at column zero instead, the last rows of "FILES"
// would read as rows of "MOVE" with a very long key. The opposite case costs
// nothing: a row with nothing to its right stops right after its action,
// because trailing blanks add width that `Wrap` counts without adding anything
// to read.
//
// The rows say what the key does, not what the code calls it: "out / into"
// instead of "leave/enter", "delete forever" instead of "permanent deletion",
// "filter here" and "search subtree" instead of one line asking you to decode
// that a leading `*` means recursive.
//
// `t` runs a command inside `fm` and the terminal tab moved to `T`. This table
// is the only place that says so: a row still reading "t  terminal here" would
// keep sending everyone to the key that stopped doing it.
//
// Quit closes the "App" section and comes last: `q` answers even with an
// operation in progress —which is when knowing it really matters, because the
// progress bar looks a lot like a hung application— and Ctrl-C quits from any
// mode.
//
// The height of the box is still computed in `draw_modal` over already-wrapped
// rows and not over logical lines, and that is still a real defect and not a
// precaution: with the naive formula this very modal lost its last lines in a
// 90×25 terminal —the ones telling the Trash apart from irreversible deletion
// and saying how to quit— and nothing warned about it. What is gone now is the
// cause of the wrapping, not the reason for counting rows.
//
// That room is now spent, and this is measured and not estimated. The table is
// twenty-one logical lines and a 90×25 terminal —the size the test fixes— holds
// exactly twenty-one: `draw_modal` clips the box to the height of the screen
// minus two, and two of those go to the border. The margin is zero rows, and
// "t  run command" was the last one that fit.
//
// So one more row in the taller half of any block leaves "q  ^c quit" outside
// the box again, and again without a word. Whatever comes next has to take the
// place of a row that leaves, or shorten a section, and cannot simply be piled
// on top; a seventh section needs the room found for it first.
// `the_help_table_leaves_no_room_to_spare_in_a_normal_terminal` measures the
// margin against the box that actually gets drawn, so nobody has to trust this
// paragraph.
const HELP: [[HelpSection; 2]; 3] = [
    [
        HelpSection {
            title: "MOVE",
            rows: &[
                ("j  k", "down / up"),
                ("h  l", "out / into"),
                ("enter", "open"),
                ("g  G", "first / last"),
                ("^d ^u", "half page"),
                ("~", "home folder"),
            ],
        },
        HelpSection {
            title: "FILES",
            rows: &[
                ("a", "new file"),
                ("A", "new folder"),
                ("r", "rename"),
                ("y", "copy to clipboard"),
                ("x", "cut"),
                ("p", "paste here"),
                ("d", "move to Trash"),
                ("D", "delete forever"),
            ],
        },
    ],
    [
        HelpSection {
            title: "FIND",
            rows: &[
                ("/", "filter here"),
                ("/*", "search subtree"),
                ("n  N", "next / previous"),
            ],
        },
        HelpSection {
            title: "SELECT",
            rows: &[
                ("space", "select / deselect"),
                ("^a", "select all"),
                ("esc", "clear selection"),
            ],
        },
    ],
    [
        HelpSection {
            title: "VIEW",
            rows: &[(".", "hidden files"), ("s  S", "sort / reverse"), ("R", "reload")],
        },
        HelpSection {
            title: "APP",
            rows: &[
                ("t", "run command"),
                ("T", "terminal here"),
                ("C", "Claude Code here"),
                ("?", "this help"),
                ("q  ^c", "quit"),
            ],
        },
    ],
];

/// Pads `s` on the right up to `width` columns, measured by how wide it is on
/// screen and not by how many bytes it takes.
fn pad(s: &str, width: usize) -> String {
    format!("{s}{}", " ".repeat(width.saturating_sub(s.width())))
}

/// Lays the shortcut table out: the two sections of each block side by side,
/// one action per line, the headings and the keys in the accent color so the
/// eye can find a section without reading it.
///
/// It is public so the test can measure the rows it produces one by one: no
/// row may go past the inside of the box, which is what keeps `Wrap` from ever
/// splitting one again.
pub fn help_lines() -> Vec<Line<'static>> {
    let heading = Style::new().fg(theme::ACCENT).add_modifier(Modifier::BOLD);
    let key = Style::new().fg(theme::ACCENT);
    let half = HELP_KEY_WIDTH + HELP_ACTION_WIDTH + HELP_COLUMN_GAP;
    let mut lines: Vec<Line> = Vec::new();

    for (n, [left, right]) in HELP.iter().enumerate() {
        if n > 0 {
            lines.push(Line::raw(""));
        }
        lines.push(Line::from(vec![
            Span::styled(pad(left.title, half), heading),
            Span::styled(right.title, heading),
        ]));

        for i in 0..left.rows.len().max(right.rows.len()) {
            let mut spans: Vec<Span> = Vec::new();
            // The left cell is only padded out to the full half when there is
            // something to its right: trailing spaces add width to the line
            // —width that `Wrap` counts— without adding anything to read.
            match (left.rows.get(i), right.rows.get(i)) {
                (Some((k, action)), Some(_)) => {
                    spans.push(Span::styled(pad(k, HELP_KEY_WIDTH), key));
                    spans.push(Span::raw(pad(action, HELP_ACTION_WIDTH + HELP_COLUMN_GAP)));
                }
                (Some((k, action)), None) => {
                    spans.push(Span::styled(pad(k, HELP_KEY_WIDTH), key));
                    spans.push(Span::raw(*action));
                }
                (None, Some(_)) => spans.push(Span::raw(" ".repeat(half))),
                (None, None) => {}
            }
            if let Some((k, action)) = right.rows.get(i) {
                spans.push(Span::styled(pad(k, HELP_KEY_WIDTH), key));
                spans.push(Span::raw(*action));
            }
            lines.push(Line::from(spans));
        }
    }
    lines
}
