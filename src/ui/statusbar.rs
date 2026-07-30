//! Barra de estado: conteos, criterio de orden, atajos y toasts.
//!
//! TAREA 11: aquí solo está la firma.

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
    let [info, aviso] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(area);

    // Mientras se busca, la mitad izquierda es la línea de entrada: lo que se
    // está escribiendo pesa más que unos conteos que vuelven al cerrarla.
    let izquierda = match &app.mode {
        Mode::Search { query, .. } => entrada(query),
        _ => resumen(app),
    };

    let derecha = match &app.mode {
        Mode::Search { .. } => "enter aceptar · esc cancelar",
        // Mientras el hilo de la operación trabaja, `enter` y `esc` no hacen
        // nada (`App::on_key_modal` los ignora en `Modal::Progress`): ni se
        // puede confirmar algo que ya se está ejecutando, ni cancelarlo
        // todavía, así que la pista no puede prometer ninguna de las dos.
        // Lo que sí responde es `q`, y tiene que decirlo: una operación larga
        // se ve igual que una aplicación colgada, y quien no sabe que hay una
        // tecla que contesta acaba matando el proceso desde otra terminal.
        // Pero no puede ofrecerla a secas: salir mata el hilo en el acto, no
        // es una parada limpia. Si estaba copiando entre volúmenes, en el
        // destino queda un archivo truncado o una carpeta a medio copiar,
        // porque la limpieza que los borra no llega a correr. Esa decisión se
        // toma aquí, mirando esta línea, no leyendo el README.
        Mode::Modal(Modal::Progress { .. }) => "trabajando… · q salir (deja el trabajo a medias)",
        Mode::Modal(_) => "enter confirmar · esc cancelar",
        Mode::Normal => "j/k mover · / buscar · r renombrar · d papelera · ? ayuda",
    };

    let derecha_width = derecha.width() as u16 + 1;
    let [zi, zd] = Layout::horizontal([Constraint::Min(20), Constraint::Length(derecha_width)])
        .areas(info);
    frame.render_widget(Paragraph::new(Line::from(izquierda)), zi);
    frame.render_widget(
        Paragraph::new(Line::styled(derecha, Style::new().fg(Color::DarkGray)))
            .right_aligned(),
        zd,
    );

    // Segunda línea: el toast, si lo hay.
    if let Some(t) = &app.toast {
        frame.render_widget(
            Paragraph::new(Line::styled(format!(" {}", t.text), theme::severity_style(t.severity))),
            aviso,
        );
    }
}

/// La consulta tal cual se está escribiendo, con el `*` a la vista si lo hay:
/// el alcance de la búsqueda es lo que se teclea, así que tiene que leerse.
fn entrada(query: &Query) -> Vec<Span<'static>> {
    vec![
        Span::styled(" /", Style::new().fg(Color::DarkGray)),
        Span::styled(query.raw.clone(), Style::new().fg(theme::ACCENT)),
        Span::styled("▏", Style::new().fg(theme::ACCENT)),
    ]
}

/// Cuántos hay, cuánto pesan y cómo están ordenados.
fn resumen(app: &App) -> Vec<Span<'static>> {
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

    let mut izquierda = vec![
        Span::raw(format!(" {} elementos", app.filtered.len())),
        Span::styled(" · ", Style::new().fg(Color::DarkGray)),
        Span::styled(format::size(total), theme::size_style(Some(total))),
        Span::styled(" · ", Style::new().fg(Color::DarkGray)),
        Span::styled(app.opts.sort.label(), Style::new().fg(Color::DarkGray)),
    ];
    if !app.marks.is_empty() {
        izquierda.push(Span::styled(" · ", Style::new().fg(Color::DarkGray)));
        izquierda.push(Span::styled(
            format!("{} marcado{}", app.marks.len(), if app.marks.len() == 1 { "" } else { "s" }),
            Style::new().fg(Color::Yellow),
        ));
    }
    if let Some(cut) = &app.clipboard {
        izquierda.push(Span::styled(
            format!(" · {} cortado{}", cut.items.len(), if cut.items.len() == 1 { "" } else { "s" }),
            Style::new().fg(Color::Magenta),
        ));
    }
    izquierda
}
