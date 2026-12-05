use ratatui::Frame;

use super::dropdown::{draw_dropdown, DropdownRow};
use crate::app::{App, ContextAction, ContextItem};

/// The popup rows of a context menu's items.
pub fn context_rows(items: &[ContextItem]) -> Vec<DropdownRow> {
    items.iter().map(|item| DropdownRow { swatch: item.swatch, danger: item.action == ContextAction::Delete, ..DropdownRow::item(item.label) }).collect()
}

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
    let rows = context_rows(&menu.items);
    let rects: Vec<_> = menu.item_rects.iter().copied().enumerate().collect();
    draw_dropdown(f, &app.state.theme, menu.area, &rows, &rects, Some(menu.selected), 0);
}
