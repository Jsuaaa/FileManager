//! Modales: confirmación, entrada de texto, borrado permanente, progreso,
//! informe y ayuda.
//!
//! Ninguna operación que toque el disco (renombrar, mover, Papelera, borrado
//! permanente) ocurre sin pasar antes por uno de estos diálogos: son la
//! última oportunidad del usuario para frenar algo irreversible. El color
//! del borde es la señal de gravedad: cian para pedir texto, amarillo para
//! una confirmación normal, rojo para el borrado permanente. Este último no
//! se confirma con una tecla: hay que escribir el nombre exacto del elemento,
//! y el texto solo se pone verde cuando coincide.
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

/// Centra un rectángulo de `w`×`h` dentro de `area`, repartiendo el margen
/// sobrante en partes iguales a cada lado.
pub fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let [_, medio, _] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(h), Constraint::Fill(1)])
            .areas(area);
    let [_, dentro, _] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(w), Constraint::Fill(1)])
            .areas(medio);
    dentro
}

/// Cuántas filas ocupará `linea` una vez envuelta a `interior` columnas de
/// ancho. Aproxima el mismo reparto que hará `Wrap` (que corta por palabra,
/// no por columna): al dividir por una columna menos de la real nos queda un
/// margen de seguridad para no quedarnos cortos cuando un salto de palabra
/// deja hueco sin usar al final de una fila.
fn filas_envueltas(linea: &Line, interior: u16) -> u16 {
    let divisor = interior.saturating_sub(1).max(1);
    (linea.width() as u16).div_ceil(divisor).max(1)
}

/// Dibuja el marco común a todos los modales: recorta el tamaño al hueco
/// disponible (para no entrar en pánico en una terminal diminuta) contando
/// las filas que ocupará el texto ya envuelto —una línea larga (una ruta, el
/// texto de ayuda) puede necesitar más de una fila y el borde no debe
/// recortarla sin avisar—, limpia lo que hubiera debajo y pinta el bloque
/// con borde coloreado según `sev`.
fn pintar(frame: &mut Frame, area: Rect, titulo: &str, sev: Severity, cuerpo: Vec<Line>, w: u16) {
    let ancho = w.min(area.width.saturating_sub(4));
    let interior = ancho.saturating_sub(4); // 2 de borde + 2 del padding horizontal
    let filas: u16 = cuerpo.iter().map(|l| filas_envueltas(l, interior)).sum();
    let alto = (filas + 4).min(area.height.saturating_sub(2));
    let zona = centered(area, ancho, alto);

    // Clear borra lo que hubiera debajo; sin él el modal se ve translúcido y
    // se transparentan las tres columnas.
    frame.render_widget(Clear, zona);
    let bloque = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::severity_style(sev))
        .padding(Padding::horizontal(1))
        .title(Line::styled(format!(" {titulo} "), theme::severity_style(sev)));

    frame.render_widget(
        Paragraph::new(cuerpo).block(bloque).wrap(Wrap { trim: false }),
        zona,
    );
}

fn pie(texto: &str) -> Line<'static> {
    Line::styled(texto.to_string(), Style::new().fg(Color::DarkGray))
}

/// Dibuja el modal activo, sea cual sea su variante. Se llama después de
/// pintar las tres columnas y la barra de estado, así que siempre queda
/// encima de todo.
pub fn render_modal(frame: &mut Frame, area: Rect, modal: &Modal) {
    match modal {
        Modal::Confirm { title, body, severity, .. } => {
            let mut cuerpo: Vec<Line> = body.iter().map(|l| Line::raw(l.clone())).collect();
            cuerpo.push(Line::raw(""));
            cuerpo.push(pie("enter confirm · esc cancel"));
            pintar(frame, area, title, *severity, cuerpo, MODAL_WIDTH_CONFIRM);
        }
        Modal::Input { title, buffer, cursor, .. } => {
            let (izq, der) = buffer.split_at((*cursor).min(buffer.len()));
            let cuerpo = vec![
                Line::from(vec![
                    Span::raw(izq.to_string()),
                    Span::styled("█", Style::new().fg(theme::ACCENT)),
                    Span::raw(der.to_string()),
                ]),
                Line::raw(""),
                pie("enter confirm · esc cancel"),
            ];
            pintar(frame, area, title, Severity::Info, cuerpo, MODAL_WIDTH_CONFIRM);
        }
        Modal::TypeToConfirm { title, body, expected, buffer, .. } => {
            let coincide = buffer == expected;
            // El cuerpo —nombres y pesos de lo que se va a destruir— va antes
            // que nada más: es lo primero que hay que leer, no una nota al
            // pie. Sin esto, la acción más destructiva de la aplicación
            // pedía consentimiento sin decir jamás qué iba a borrar.
            let mut cuerpo: Vec<Line> = body.iter().map(|l| Line::raw(l.clone())).collect();
            if !body.is_empty() {
                cuerpo.push(Line::raw(""));
            }
            cuerpo.push(Line::from(vec![
                Span::raw("Type "),
                Span::styled(format!("\"{expected}\""), theme::severity_style(Severity::Danger)),
                Span::raw(" to confirm:"),
            ]));
            cuerpo.push(Line::raw(""));
            cuerpo.push(Line::from(vec![
                Span::raw("> "),
                Span::styled(
                    buffer.clone(),
                    if coincide {
                        Style::new().fg(Color::Green)
                    } else {
                        Style::new().fg(Color::Reset)
                    },
                ),
                Span::styled("█", Style::new().fg(theme::ACCENT)),
            ]));
            cuerpo.push(Line::raw(""));
            cuerpo.push(pie("enter confirm · esc cancel"));
            pintar(frame, area, title, Severity::Danger, cuerpo, MODAL_WIDTH_CONFIRM);
        }
        Modal::Progress { label, done, total } => {
            // `total` se mide con `tree_bytes` antes de que la copia
            // arranque; si un archivo crece mientras tanto, `done` puede
            // terminar superando a `total`. Sin el tope a 100, `pct` se va
            // por encima de 100 y "░".repeat(PROGRESS_BAR_CELLS - llenas) hace
            // panic por desbordamiento en cuanto la sobra pasa de un ~3 %.
            let pct = if *total == 0 { 0 } else { (done * 100 / total).min(100) };
            let llenas = (pct as usize * PROGRESS_BAR_CELLS) / 100;
            let cuerpo = vec![
                Line::raw(label.clone()),
                Line::raw(""),
                Line::from(vec![
                    Span::styled("█".repeat(llenas), Style::new().fg(theme::ACCENT)),
                    Span::styled(
                        "░".repeat(PROGRESS_BAR_CELLS - llenas),
                        Style::new().fg(Color::DarkGray),
                    ),
                    Span::raw(format!(" {pct}%")),
                ]),
            ];
            pintar(frame, area, "Working", Severity::Info, cuerpo, MODAL_WIDTH_PROGRESS);
        }
        Modal::Report { title, lines, scroll } => {
            let cuerpo: Vec<Line> = lines
                .iter()
                .skip(*scroll as usize)
                .map(|l| Line::raw(l.clone()))
                .chain(std::iter::once(pie("j/k scroll · esc close")))
                .collect();
            pintar(frame, area, title, Severity::Warn, cuerpo, MODAL_WIDTH_REPORT);
        }
        Modal::Help => {
            let cuerpo: Vec<Line> = HELP.lines().map(|l| Line::raw(l.to_string())).collect();
            pintar(frame, area, "Shortcuts", Severity::Info, cuerpo, MODAL_WIDTH_HELP);
        }
    }
}

// «Quit» tiene sección propia y va la última: `q` responde también con una
// operación en curso —que es cuando de verdad hace falta saberlo, porque la
// barra de progreso se parece mucho a una aplicación colgada— y Ctrl-C sale
// desde cualquier modo. Por eso `q quit` ya no cuelga de la fila de «View»:
// estaría dicho dos veces y en el sitio menos útil.
//
// La tabla está alineada a mano en columnas de ancho fijo —sección 10, tecla
// 8, descripción 11, tecla 8, descripción 13, tecla 6 y el resto— y ninguna
// fila pasa de MODAL_WIDTH_HELP columnas. Las que rozan ese tope las parte
// `Wrap` (el interior útil son cuatro columnas menos: dos de borde y dos de
// padding) y por eso la altura del cuadro se calcula sobre filas ya envueltas
// en `pintar`: contar líneas lógicas dejaría la sección «Quit» fuera.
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
