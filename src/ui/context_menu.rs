use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, ContextAction};

/// Draw the open context menu (if any), clamped to the screen, and record where its items are.
pub fn render_context_menu(f: &mut Frame, app: &mut App) {
    let screen = f.area();
    let Some(menu) = app.state.context_menu.as_mut() else {
        return;
    };
    menu.layout(screen);
    let Some(menu) = app.state.context_menu.as_ref() else {
        return;
    };
    let theme = &app.state.theme;
    f.render_widget(Clear, menu.area);
    let block = Block::default().borders(Borders::ALL).border_style(Style::default().fg(theme.border)).style(Style::default().bg(theme.background_secondary));
    f.render_widget(block, menu.area);
    for (index, (item, rect)) in menu.items.iter().zip(&menu.item_rects).enumerate() {
        let selected = index == menu.selected;
        let mut style = Style::default().fg(if item.action == ContextAction::Delete { theme.error } else { theme.foreground }).bg(theme.background_secondary);
        if selected {
            style = Style::default().fg(theme.background).bg(theme.primary).add_modifier(Modifier::BOLD);
        }
        let swatch_width = if item.swatch.is_some() { 2 } else { 0 };
        let padding = (rect.width as usize).saturating_sub(UnicodeWidthStr::width(item.label) + 1 + swatch_width);
        let mut spans = vec![Span::styled(" ", style)];
        if let Some(color) = item.swatch {
            let (r, g, b) = color.rgb();
            spans.push(Span::styled("■ ", style.fg(ratatui::style::Color::Rgb(r, g, b))));
        }
        spans.push(Span::styled(format!("{}{}", item.label, " ".repeat(padding)), style));
        let line = Line::from(spans);
        f.render_widget(Paragraph::new(line).style(style), Rect::new(rect.x, rect.y, rect.width, 1));
    }
}
