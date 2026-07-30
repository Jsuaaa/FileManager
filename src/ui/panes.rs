//! Las tres columnas: padre, carpeta actual y vista previa.
//!
//! Esta tarea (9) es dueña de las columnas padre y actual. La tercera —vista
//! previa— la dibuja `ui::preview::render_preview` (tarea 10).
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
    let [izq, centro, der] = Layout::horizontal([
        Constraint::Percentage(PANE_PARENT_PCT),
        Constraint::Percentage(PANE_CURRENT_PCT),
        Constraint::Percentage(PANE_PREVIEW_PCT),
    ])
    .areas(area);

    render_parent(frame, izq, app);
    render_current(frame, centro, app);
    preview::render_preview(frame, der, app);
}

fn marco(titulo: String, focused: bool, ancho: u16) -> Block<'static> {
    // El título se trunca por la izquierda: de una ruta, lo que importa es el final.
    let disponible = ancho.saturating_sub(4) as usize;
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::border_style(focused))
        .padding(Padding::horizontal(1))
        .title(Line::styled(
            format!(" {} ", format::truncate_left(&titulo, disponible)),
            theme::title_style(focused),
        ))
}

/// Una fila: nombre a la izquierda, peso pegado a la derecha.
fn fila(app: &App, e: &Entry, ancho: u16, marked: bool) -> ListItem<'static> {
    let peso = if e.is_dir() {
        format::size_state(app.sizes.get(&e.path), app.frame)
    } else {
        format::size(e.len)
    };
    let bytes = if e.is_dir() { app.sizes.get(&e.path).bytes() } else { Some(e.len) };

    let icono = theme::icon(e, app.icons);
    let marca = if marked { "●" } else { " " };
    let fijo = 1 + 1 + icono.chars().count() + 1 + peso.chars().count() + 1;
    let para_nombre = (ancho as usize).saturating_sub(fijo).max(1);
    let nombre = format::truncate_right(&e.name, para_nombre);

    let relleno =
        para_nombre.saturating_sub(unicode_width::UnicodeWidthStr::width(nombre.as_str()));

    ListItem::new(Line::from(vec![
        Span::styled(marca.to_string(), Style::new().fg(ratatui::style::Color::Yellow)),
        Span::styled(format!("{icono} "), theme::entry_style(e, marked)),
        Span::styled(nombre, theme::entry_style(e, marked)),
        Span::raw(" ".repeat(relleno + 1)),
        Span::styled(peso, theme::size_style(bytes)),
    ]))
}

/// La cabecera del buscador recursivo: cuántos resultados hay, el spinner
/// mientras el recorrido sigue vivo y el aviso si topó con el límite de rutas
/// —sin él, lo que se ve parecería ser todo lo que hay—.
fn cabecera_busqueda(results: &SearchResults, frame: usize) -> String {
    let n = results.ranked.len();
    let spinner = if results.done {
        String::new()
    } else {
        format!("{} ", theme::SPINNER[frame % theme::SPINNER.len()])
    };
    // `rank_paths` recorta a `SEARCH_RANK_LIMIT`: al llegar al tope, el
    // conteo lleva un `+` porque hay más coincidencias sin mostrar.
    let mas = if n >= SEARCH_RANK_LIMIT { "+" } else { "" };
    // "result" es de los pocos sustantivos que aquí siguen pluralizando: los
    // participios ingleses de la barra de estado ("marked", "cut") no.
    let plural = if n == 1 { "result" } else { "results" };
    let limite = if results.truncated { " · limit reached" } else { "" };
    format!("{spinner}{n}{mas} {plural}{limite}")
}

fn render_current(frame: &mut Frame, area: Rect, app: &mut App) {
    let ancho_interior = area.width.saturating_sub(4);

    // Buscando en todo el subárbol, la columna central deja de ser la carpeta
    // actual: enseña los resultados del recorrido, cada uno con su ruta
    // relativa, truncada por la izquierda porque de una ruta importa el final.
    if let Mode::Search { query, results, cursor } = &app.mode
        && query.is_recursive()
    {
        let items: Vec<ListItem> = results
            .ranked
            .iter()
            .map(|p| {
                let rel = p.strip_prefix(&app.cwd).unwrap_or(p);
                let texto = format::truncate_left(&rel.to_string_lossy(), ancho_interior as usize);
                ListItem::new(Line::raw(texto))
            })
            .collect();

        let seleccionado = (!results.ranked.is_empty())
            .then(|| (*cursor).min(results.ranked.len().saturating_sub(1)));
        let list = List::new(items)
            .block(marco(cabecera_busqueda(results, app.frame), true, area.width))
            .highlight_style(Style::new().bg(theme::ACCENT).fg(ratatui::style::Color::Black));

        app.list_state.select(seleccionado);
        frame.render_stateful_widget(list, area, &mut app.list_state);
        return;
    }

    // Una carpeta que no se deja leer no es una carpeta vacía, y sin este
    // panel se veían idénticas: misma columna en blanco, ninguna explicación
    // (spec §11).
    if let Some(motivo) = &app.listing_error {
        let nombre = format::truncate_left(&format::tilde(&app.cwd), ancho_interior as usize);
        let texto = vec![
            Line::raw(""),
            Line::styled(
                format!("Cannot read \"{nombre}\""),
                theme::severity_style(Severity::Warn),
            ),
            Line::raw(motivo.clone()),
            Line::raw(""),
            Line::styled("h · back to the previous folder", Style::new().fg(Color::DarkGray)),
        ];
        let aviso = Paragraph::new(texto)
            .block(marco(format::tilde(&app.cwd), true, area.width))
            .wrap(Wrap { trim: true });
        frame.render_widget(aviso, area);
        return;
    }

    let items: Vec<ListItem> = app
        .filtered
        .iter()
        .map(|i| {
            let e = &app.entries[*i];
            fila(app, e, ancho_interior, app.marks.contains(&e.path))
        })
        .collect();

    let bloque = marco(format::tilde(&app.cwd), true, area.width);
    let list = List::new(items)
        .block(bloque)
        .highlight_style(Style::new().bg(theme::ACCENT).fg(ratatui::style::Color::Black));

    app.list_state.select(if app.filtered.is_empty() { None } else { Some(app.cursor) });
    frame.render_stateful_widget(list, area, &mut app.list_state);
}

fn render_parent(frame: &mut Frame, area: Rect, app: &App) {
    let titulo = app.cwd.parent().map(format::tilde).unwrap_or_else(|| "/".to_string());

    let ancho_interior = area.width.saturating_sub(4);
    let items: Vec<ListItem> = app
        .parent_entries
        .iter()
        .map(|e| {
            let nombre = format::truncate_right(&e.name, ancho_interior as usize);
            ListItem::new(Line::styled(nombre, theme::entry_style(e, false)))
        })
        .collect();

    let mut state = ratatui::widgets::ListState::default();
    state.select(Some(app.parent_cursor));
    let list = List::new(items)
        .block(marco(titulo, false, area.width))
        .highlight_style(Style::new().bg(ratatui::style::Color::DarkGray));
    frame.render_stateful_widget(list, area, &mut state);
}
