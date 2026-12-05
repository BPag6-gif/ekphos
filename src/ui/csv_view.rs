//! The table viewer's pane (see `crate::csvlens`): csvlens' table widget drawn over the combined content and
//! outline area, in the Ekphos theme. Only the rows on screen are laid out, whatever the size of the file.
use ratatui::{
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
    Frame,
};

use super::panel::{panel_surface, render_panel, PanelFrame, SurfaceKind};
use crate::app::{App, Focus};
use crate::csvlens::Theme;

pub fn render_csv_view(frame: &mut Frame, app: &mut App, area: Rect) {
    app.state.content_area = area;
    app.editor.editor_area = area;
    let theme = app.state.theme.clone();
    let file_name = app.current_note().and_then(|note| note.file_path.as_ref()).and_then(|path| path.file_name()).map_or_else(|| "Table".to_string(), |name| name.to_string_lossy().to_string());
    let panel = PanelFrame { style: app.state.config.style, theme: &theme, title: format!(" {file_name} "), focused: app.state.focus == Focus::Content, accent: theme.primary, surface: panel_surface(&app.state.config, &theme, SurfaceKind::Content) };
    let inner = render_panel(frame, &panel, area);
    app.structured.csv.area = inner;
    let muted = Style::default().fg(theme.muted);
    if inner.width < 12 || inner.height < 6 {
        frame.render_widget(Paragraph::new("Terminal too small for this table").style(muted), inner);
        return;
    }
    if let Some(error) = app.structured.csv.error.clone() {
        let lines = vec![Line::from(Span::styled("Could not open this table", Style::default().fg(theme.error).add_modifier(Modifier::BOLD))), Line::from(Span::styled(error, muted))];
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
        return;
    }
    app.csv_apply_wheel();
    let Some(table) = app.structured.csv.table.as_mut() else {
        frame.render_widget(Paragraph::new("No table").alignment(Alignment::Center).style(muted), Rect::new(inner.x, inner.y + inner.height / 2, inner.width, 1));
        return;
    };
    table.theme = Theme::from_ekphos(&theme);
    // Text csvlens leaves unstyled is drawn in the theme's text colour, not the terminal's.
    frame.buffer_mut().set_style(inner, Style::default().fg(theme.foreground));
    table.render(inner, frame.buffer_mut());
}
