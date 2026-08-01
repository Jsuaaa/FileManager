//! Status bar: counts, sort criterion, shortcuts and toasts.

use unicode_width::UnicodeWidthStr;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::{App, Modal, Mode};
use crate::fs::format;
use crate::fs::search::Query;
use crate::ui::theme;

pub fn render_statusbar(frame: &mut Frame, area: Rect, app: &App) {
    let [info, notice] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(area);

    // While searching, the left half is the input line: what is being typed
    // matters more than a few counts that come back when it is closed.
    let left = match &app.mode {
        Mode::Search { query, .. } => query_line(query),
        _ => summary(app),
    };

    let right = match &app.mode {
        Mode::Search { .. } => "enter accept · esc cancel",
        // While the operation thread is working, `enter` and `esc` do nothing
        // (`App::on_key_modal` ignores them in `Modal::Progress`): you can
        // neither confirm something that is already running, nor cancel it
        // yet, so the hint cannot promise either of the two.
        // What does answer is `q`, and it has to say so: a long operation
        // looks just like a hung application, and whoever does not know there
        // is a key that answers ends up killing the process from another
        // terminal. But it cannot offer it plainly: quitting kills the thread
        // on the spot, it is not a clean stop. If it was copying across
        // volumes, a truncated file or a half-copied folder is left at the
        // destination, because the cleanup that deletes them never gets to
        // run. That decision is made here, looking at this line, not by
        // reading the README.
        Mode::Modal(Modal::Progress { .. }) => "working… · q quit (leaves the job half-done)",
        Mode::Modal(_) => "enter confirm · esc cancel",
        Mode::Normal => "j/k move · / search · r rename · d trash · ? help",
    };

    let right_width = right.width() as u16 + 1;
    let [left_area, right_area] =
        Layout::horizontal([Constraint::Min(20), Constraint::Length(right_width)]).areas(info);
    frame.render_widget(Paragraph::new(Line::from(left)), left_area);
    frame.render_widget(
        Paragraph::new(Line::styled(right, Style::new().fg(Color::DarkGray)))
            .right_aligned(),
        right_area,
    );

    // Second line: the toast, if there is one.
    if let Some(t) = &app.toast {
        frame.render_widget(
            Paragraph::new(Line::styled(format!(" {}", t.text), theme::severity_style(t.severity))),
            notice,
        );
    }
}

/// The query exactly as it is being typed, with the `*` in plain sight if
/// there is one: the scope of the search is what you type, so it has to be
/// readable.
fn query_line(query: &Query) -> Vec<Span<'static>> {
    vec![
        Span::styled(" /", Style::new().fg(Color::DarkGray)),
        Span::styled(query.raw.clone(), Style::new().fg(theme::ACCENT)),
        Span::styled("▏", Style::new().fg(theme::ACCENT)),
    ]
}

/// How many there are, how much they weigh and how they are sorted.
fn summary(app: &App) -> Vec<Span<'static>> {
    let total: u64 = app
        .filtered
        .iter()
        .map(|i| {
            let e = &app.entries[*i];
            if e.is_dir() {
                app.sizes.get(&e.path).bytes().unwrap_or(0)
            } else {
                e.len
            }
        })
        .sum();

    let n = app.filtered.len();
    let mut left = vec![
        // The only noun in the bar, and therefore the only thing that
        // pluralizes here: "item" / "items".
        Span::raw(format!(" {n} item{}", if n == 1 { "" } else { "s" })),
        Span::styled(" · ", Style::new().fg(Color::DarkGray)),
        Span::styled(format::size(total), theme::size_style(Some(total))),
        Span::styled(" · ", Style::new().fg(Color::DarkGray)),
        Span::styled(app.opts.sort.label(), Style::new().fg(Color::DarkGray)),
    ];
    // "marcado/marcados" and "cortado/cortados" used to agree in number with
    // what was counted, and that is why they carried a conditional that added
    // the "s". Their English counterparts, "marked" and "cut", are invariable
    // participles: there is no agreement to settle and the conditional is
    // superfluous.
    if !app.marks.is_empty() {
        left.push(Span::styled(" · ", Style::new().fg(Color::DarkGray)));
        left.push(Span::styled(
            format!("{} marked", app.marks.len()),
            Style::new().fg(Color::Yellow),
        ));
    }
    if let Some(cut) = &app.clipboard {
        left.push(Span::styled(
            format!(" · {} cut", cut.items.len()),
            Style::new().fg(Color::Magenta),
        ));
    }
    left
}
