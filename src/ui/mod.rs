pub mod image;
pub mod modal;
pub mod panes;
pub mod preview;
pub mod statusbar;
pub mod theme;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout};

use crate::app::{App, Mode};

pub fn render(frame: &mut Frame, app: &mut App) {
    let [body, status] =
        Layout::vertical([Constraint::Min(3), Constraint::Length(2)]).areas(frame.area());

    app.viewport = body.height.saturating_sub(2) as usize;

    panes::render_panes(frame, body, app);
    statusbar::render_statusbar(frame, status, app);

    if let Mode::Modal(modal) = &app.mode {
        modal::render_modal(frame, frame.area(), modal);
    }
}
