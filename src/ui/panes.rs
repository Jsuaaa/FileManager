//! The three columns: parent, current folder and preview.
//!
//! The parent one and the current one are drawn here; the third —the preview—
//! is drawn by `ui::preview::render_preview`.
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, List, ListItem, Padding, Paragraph, Wrap};

use crate::app::{App, Mode, SearchResults, Severity};
use crate::config::{PANE_CURRENT_PCT, PANE_PARENT_PCT, PANE_PREVIEW_PCT, SEARCH_RANK_LIMIT};
use crate::fs::entry::Entry;
use crate::fs::format;
use crate::ui::preview;
use crate::ui::theme;

pub fn render_panes(frame: &mut Frame, area: Rect, app: &mut App) {
    let [left, middle, right] = Layout::horizontal([
        Constraint::Percentage(PANE_PARENT_PCT),
        Constraint::Percentage(PANE_CURRENT_PCT),
        Constraint::Percentage(PANE_PREVIEW_PCT),
    ])
    .areas(area);

    render_parent(frame, left, app);
    render_current(frame, middle, app);
    // What is left inside the preview box once its border and padding are
    // taken out. It is written down here, on every draw, because rasterizing
    // an image needs to know the box it has to fill and the computation
    // happens later, on a tick, with no frame in sight.
    app.preview_cells = (right.width.saturating_sub(4), right.height.saturating_sub(2));
    preview::render_preview(frame, right, app);
}

fn block_for(title: String, focused: bool, width: u16) -> Block<'static> {
    // The title is truncated on the left: of a path, what matters is the end.
    let available = width.saturating_sub(4) as usize;
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::border_style(focused))
        .padding(Padding::horizontal(1))
        .title(Line::styled(
            format!(" {} ", format::truncate_left(&title, available)),
            theme::title_style(focused),
        ))
}

/// One row: name on the left, size flush right.
fn row(app: &App, e: &Entry, width: u16, marked: bool) -> ListItem<'static> {
    let size_text = if e.is_dir() {
        format::size_state(app.sizes.get(&e.path), app.frame)
    } else {
        format::size(e.len)
    };
    let bytes = if e.is_dir() { app.sizes.get(&e.path).bytes() } else { Some(e.len) };

    let icon = theme::icon(e, app.icons);
    let mark = if marked { "●" } else { " " };
    let fixed = 1 + 1 + icon.chars().count() + 1 + size_text.chars().count() + 1;
    let for_name = (width as usize).saturating_sub(fixed).max(1);
    let name = format::truncate_right(&e.name, for_name);

    let padding = for_name.saturating_sub(unicode_width::UnicodeWidthStr::width(name.as_str()));

    ListItem::new(Line::from(vec![
        Span::styled(mark.to_string(), Style::new().fg(ratatui::style::Color::Yellow)),
        Span::styled(format!("{icon} "), theme::entry_style(e, marked)),
        Span::styled(name, theme::entry_style(e, marked)),
        Span::raw(" ".repeat(padding + 1)),
        Span::styled(size_text, theme::size_style(bytes)),
    ]))
}

/// The header of the recursive finder: how many results there are, the spinner
/// while the walk is still alive and the warning if it hit the path limit
/// —without it, what you see would look like all there is—.
fn search_header(results: &SearchResults, frame: usize) -> String {
    let n = results.ranked.len();
    let spinner = if results.done {
        String::new()
    } else {
        format!("{} ", theme::SPINNER[frame % theme::SPINNER.len()])
    };
    // `rank_paths` clips to `SEARCH_RANK_LIMIT`: on reaching the cap, the
    // count carries a `+` because there are more matches not being shown.
    let more = if n >= SEARCH_RANK_LIMIT { "+" } else { "" };
    // "result" is one of the few nouns that still pluralize here: the English
    // participles of the status bar ("marked", "cut") do not.
    let plural = if n == 1 { "result" } else { "results" };
    let limit = if results.truncated { " · limit reached" } else { "" };
    format!("{spinner}{n}{more} {plural}{limit}")
}

fn render_current(frame: &mut Frame, area: Rect, app: &mut App) {
    let inner_width = area.width.saturating_sub(4);

    // When searching the whole subtree, the middle column stops being the
    // current folder: it shows the results of the walk, each one with its
    // relative path, truncated on the left because of a path what matters is
    // the end.
    if let Mode::Search { query, results, cursor } = &app.mode
        && query.is_recursive()
    {
        let items: Vec<ListItem> = results
            .ranked
            .iter()
            .map(|p| {
                let rel = p.strip_prefix(&app.cwd).unwrap_or(p);
                let text = format::truncate_left(&rel.to_string_lossy(), inner_width as usize);
                ListItem::new(Line::raw(text))
            })
            .collect();

        let selected = (!results.ranked.is_empty())
            .then(|| (*cursor).min(results.ranked.len().saturating_sub(1)));
        let list = List::new(items)
            .block(block_for(search_header(results, app.frame), true, area.width))
            .highlight_style(Style::new().bg(theme::ACCENT).fg(ratatui::style::Color::Black));

        app.list_state.select(selected);
        frame.render_stateful_widget(list, area, &mut app.list_state);
        return;
    }

    // A folder that refuses to be read is not an empty folder, and without
    // this panel they looked identical: the same blank column, no explanation
    // at all (spec §11).
    if let Some(reason) = &app.listing_error {
        let name = format::truncate_left(&format::tilde(&app.cwd), inner_width as usize);
        let text = vec![
            Line::raw(""),
            Line::styled(
                format!("Cannot read \"{name}\""),
                theme::severity_style(Severity::Warn),
            ),
            Line::raw(reason.clone()),
            Line::raw(""),
            Line::styled("h · back to the previous folder", Style::new().fg(Color::DarkGray)),
        ];
        let warning = Paragraph::new(text)
            .block(block_for(format::tilde(&app.cwd), true, area.width))
            .wrap(Wrap { trim: true });
        frame.render_widget(warning, area);
        return;
    }

    let items: Vec<ListItem> = app
        .filtered
        .iter()
        .map(|i| {
            let e = &app.entries[*i];
            row(app, e, inner_width, app.marks.contains(&e.path))
        })
        .collect();

    let block = block_for(format::tilde(&app.cwd), true, area.width);
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::new().bg(theme::ACCENT).fg(ratatui::style::Color::Black));

    app.list_state.select(if app.filtered.is_empty() { None } else { Some(app.cursor) });
    frame.render_stateful_widget(list, area, &mut app.list_state);
}

fn render_parent(frame: &mut Frame, area: Rect, app: &App) {
    let title = app.cwd.parent().map(format::tilde).unwrap_or_else(|| "/".to_string());

    let inner_width = area.width.saturating_sub(4);
    let items: Vec<ListItem> = app
        .parent_entries
        .iter()
        .map(|e| {
            let name = format::truncate_right(&e.name, inner_width as usize);
            ListItem::new(Line::styled(name, theme::entry_style(e, false)))
        })
        .collect();

    let mut state = ratatui::widgets::ListState::default();
    state.select(Some(app.parent_cursor));
    let list = List::new(items)
        .block(block_for(title, false, area.width))
        .highlight_style(Style::new().bg(ratatui::style::Color::DarkGray));
    frame.render_stateful_widget(list, area, &mut state);
}
