//! Drawing the menu bar: the title row across the top and the open dropdowns, through the shared
//! [`dropdown`](super::dropdown) widget. Geometry comes from `App::relayout_menu_bar`; this only paints it.
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

use super::dropdown::draw_dropdown;
use crate::app::{App, MENUS};

/// Draw the title row into `area` (nothing when the bar is hidden).
pub fn render_menu_bar(f: &mut Frame, app: &mut App, area: Rect) {
    if area.height == 0 || !app.menu_bar_visible() {
        app.state.menu_bar.title_rects.clear();
        return;
    }
    app.relayout_menu_bar();
    let theme = &app.state.theme;
    let base = Style::default().fg(theme.statusbar.foreground).bg(theme.statusbar.background);
    f.render_widget(Paragraph::new("").style(base), area);
    let open = app.state.menu_bar.open.as_ref().map(|open| open.menu);
    for (index, (definition, rect)) in MENUS.iter().zip(&app.state.menu_bar.title_rects).enumerate() {
        let style = if open == Some(index) { Style::default().fg(theme.background).bg(theme.primary).add_modifier(Modifier::BOLD) } else { base };
        let mut spans = vec![Span::styled(" ", style)];
        for character in definition.title.chars() {
            let underlined = character.eq_ignore_ascii_case(&definition.mnemonic) && !spans[1..].iter().any(|span| span.style.add_modifier.contains(Modifier::UNDERLINED));
            spans.push(Span::styled(character.to_string(), if underlined { style.add_modifier(Modifier::UNDERLINED) } else { style }));
        }
        spans.push(Span::styled(" ", style));
        f.render_widget(Paragraph::new(Line::from(spans)), *rect);
    }
}

/// Draw the open menu and its submenus on top of everything else.
pub fn render_menu_dropdowns(f: &mut Frame, app: &mut App) {
    if app.state.menu_bar.open.is_none() {
        return;
    }
    app.relayout_menu_bar();
    let Some(open) = app.state.menu_bar.open.as_ref() else { return };
    let mut path: Vec<usize> = Vec::new();
    for level in &open.levels {
        let rows: Vec<_> = app.menu_rows_at(open.menu, &path).into_iter().map(|row| row.row).collect();
        draw_dropdown(f, &app.state.theme, level.area, &rows, &level.rects, level.selected, level.scroll);
        match level.selected {
            Some(selected) => path.push(selected),
            None => break,
        }
    }
}
