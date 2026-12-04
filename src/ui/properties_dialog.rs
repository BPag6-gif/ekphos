use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};
use unicode_width::UnicodeWidthStr;

use crate::app::App;

/// Width of the label column ("Contains" is the longest label).
const LABEL_WIDTH: usize = 10;

/// Cut `text` to `width` columns, ending in an ellipsis when it was longer.
fn fit(text: &str, width: usize) -> String {
    if UnicodeWidthStr::width(text) <= width {
        return text.to_string();
    }
    let mut out = String::new();
    for ch in text.chars() {
        if UnicodeWidthStr::width(out.as_str()) + unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0) + 1 > width {
            break;
        }
        out.push(ch);
    }
    out.push('…');
    out
}

/// The Properties dialog: facts about the file or folder picked in the sidebar, and its OK button.
pub fn render_properties_dialog(f: &mut Frame, app: &mut App) {
    let area = f.area();
    let theme = &app.state.theme;
    let Some(properties) = app.state.properties.as_ref() else {
        return;
    };
    let width = 64.min(area.width.saturating_sub(4));
    let height = (properties.rows.len() as u16 + 6).min(area.height.saturating_sub(2));
    let dialog = Rect::new(area.x + area.width.saturating_sub(width) / 2, area.y + area.height.saturating_sub(height) / 2, width, height);
    f.render_widget(Clear, dialog);
    let value_width = (width as usize).saturating_sub(LABEL_WIDTH + 4);
    let mut lines = vec![Line::from("")];
    for (label, value) in &properties.rows {
        lines.push(Line::from(vec![Span::styled(format!(" {:<width$}", label, width = LABEL_WIDTH), Style::default().fg(theme.muted)), Span::styled(fit(value, value_width), Style::default().fg(theme.foreground))]));
    }
    let title = format!(" Properties: {} ", fit(&properties.title, (width as usize).saturating_sub(18)));
    let block = Block::default().title(Span::styled(title, Style::default().fg(theme.dialog.title).add_modifier(Modifier::BOLD))).borders(Borders::ALL).border_style(Style::default().fg(theme.dialog.border)).style(Style::default().bg(theme.dialog.background));
    f.render_widget(Paragraph::new(lines).block(block), dialog);
    let button = " OK ";
    let button_rect = Rect::new(dialog.x + dialog.width.saturating_sub(button.len() as u16 + 3), dialog.y + dialog.height.saturating_sub(2), button.len() as u16, 1);
    f.render_widget(Paragraph::new(Span::styled(button, Style::default().fg(theme.background).bg(theme.primary).add_modifier(Modifier::BOLD))), button_rect);
    if let Some(properties) = app.state.properties.as_mut() {
        properties.close_rect = button_rect;
    }
}
