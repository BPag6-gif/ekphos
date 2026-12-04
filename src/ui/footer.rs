//! Footer buttons drawn at the left end of the status bar, and the Settings drop-up menu above them.
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, FooterButton, SettingsMenu, SETTINGS_ENTRIES};

/// Blank cells padding a glyph on each side inside its button.
const BUTTON_PADDING: u16 = 1;
/// Blank cells between buttons (and after the last one).
const BUTTON_GAP: u16 = 1;
/// The status bar keeps at least this many columns for its own content; below that the buttons are hidden.
const MIN_STATUS_WIDTH: u16 = 24;

fn button_width(button: FooterButton) -> u16 {
    UnicodeWidthStr::width(button.glyph()) as u16 + BUTTON_PADDING * 2
}

/// Total columns the button row occupies, trailing gap included.
pub fn footer_width() -> u16 {
    FooterButton::ALL.iter().map(|button| button_width(*button) + BUTTON_GAP).sum()
}

/// Split the status-bar row into the button strip and the remaining status area, drawing the buttons.
/// Returns the remaining area and each button's rect (all empty when the row is too narrow for buttons).
pub fn render_footer_buttons(f: &mut Frame, app: &App, row: Rect) -> (Rect, [Rect; 3]) {
    let width = footer_width();
    if row.width < width + MIN_STATUS_WIDTH || row.height == 0 {
        return (row, [Rect::default(); 3]);
    }
    let theme = &app.state.theme;
    let footer = &app.state.footer;
    let bar_style = if app.state.config.transparent_bg { Style::default() } else { Style::default().bg(theme.statusbar.background) };
    let mut rects = [Rect::default(); 3];
    let mut spans = Vec::with_capacity(FooterButton::ALL.len() * 2);
    let mut x = row.x;
    for button in FooterButton::ALL {
        let w = button_width(button);
        rects[button.index()] = Rect::new(x, row.y, w, 1);
        let style = if footer.pressed == Some(button) {
            Style::default().fg(theme.background).bg(theme.primary).add_modifier(Modifier::BOLD)
        } else if footer.hovered == Some(button) || (button == FooterButton::Settings && footer.settings_menu.is_some()) {
            Style::default().fg(theme.primary).bg(theme.selection).add_modifier(Modifier::BOLD)
        } else {
            bar_style.fg(theme.statusbar.foreground)
        };
        let pad = " ".repeat(BUTTON_PADDING as usize);
        spans.push(Span::styled(format!("{pad}{}{pad}", button.glyph()), style));
        spans.push(Span::styled(" ".repeat(BUTTON_GAP as usize), bar_style));
        x += w + BUTTON_GAP;
    }
    f.render_widget(Paragraph::new(Line::from(spans)).style(bar_style), Rect::new(row.x, row.y, width, 1));
    (Rect::new(row.x + width, row.y, row.width - width, row.height), rects)
}

/// Draw the Settings drop-up: a popover whose bottom edge sits on the row above the Settings button.
/// Returns the menu's rect and each row's rect for hit-testing.
pub fn render_settings_menu(f: &mut Frame, app: &App) -> Option<(Rect, Vec<Rect>)> {
    let menu: &SettingsMenu = app.state.footer.settings_menu.as_ref()?;
    let theme = &app.state.theme;
    let screen = f.area();
    let rows: Vec<String> = SETTINGS_ENTRIES.iter().map(|entry| format!("[{}] {}", if (entry.checked)(app) { "x" } else { " " }, entry.label)).collect();
    let inner_width = rows.iter().map(|row| UnicodeWidthStr::width(row.as_str()) as u16).max().unwrap_or(0).max(UnicodeWidthStr::width("Settings") as u16 + 2) + 2;
    let width = (inner_width + 2).min(screen.width);
    let height = (rows.len() as u16 + 2).min(screen.height.saturating_sub(1));
    if width < 3 || height < 3 {
        return None;
    }
    let status_row = screen.y + screen.height.saturating_sub(1);
    let anchor_x = app.state.footer.button_rects[FooterButton::Settings.index()].x.max(screen.x);
    let x = anchor_x.min(screen.x + screen.width - width);
    let area = Rect::new(x, status_row - height, width, height);
    f.render_widget(Clear, area);
    let block = Block::default().borders(Borders::ALL).border_style(Style::default().fg(theme.dialog.border)).title(Span::styled(" Settings ", Style::default().fg(theme.dialog.title).add_modifier(Modifier::BOLD))).style(Style::default().bg(theme.dialog.background));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let mut row_rects = Vec::with_capacity(rows.len());
    for (index, text) in rows.iter().enumerate().take(inner.height as usize) {
        let rect = Rect::new(inner.x, inner.y + index as u16, inner.width, 1);
        let style = if index == menu.selected { Style::default().fg(theme.dialog.title).bg(theme.selection).add_modifier(Modifier::BOLD) } else { Style::default().fg(theme.dialog.text) };
        f.render_widget(Paragraph::new(Line::from(Span::styled(format!(" {text}"), style))).style(style), rect);
        row_rects.push(rect);
    }
    Some((area, row_rects))
}
