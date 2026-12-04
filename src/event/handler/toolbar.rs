//! Mouse and keys for the file tree toolbar row and its directory drop-down.
use super::*;
use crate::app::ToolbarAction;

/// Mouse over the toolbar row or its drop-down. Hover follows `Moved`; buttons act on a left button *release*
/// (`Up`), and the matching press is swallowed so the sidebar row underneath never also reacts. While the drop-down
/// is open it owns every click: a row swaps the root, the trigger or anywhere outside closes it. Returns true when
/// the event was consumed.
pub(super) fn handle_toolbar_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) -> bool {
    if !app.toolbar_active() {
        app.state.toolbar.hovered = None;
        if app.state.toolbar.dropdown_open {
            app.close_dir_dropdown();
        }
        return false;
    }
    let (column, row) = (mouse.column, mouse.row);
    let over = app.state.toolbar.action_at(column, row);
    let open = app.state.toolbar.dropdown_open;
    let row_under = app.state.toolbar.dropdown_row_at(column, row);
    let in_dropdown = app.state.toolbar.dropdown_contains(column, row);
    match mouse.kind {
        MouseEventKind::Moved => {
            app.state.toolbar.hovered = if in_dropdown { None } else { over };
            if let Some(index) = row_under {
                app.state.toolbar.dropdown_selected = index;
            }
            in_dropdown
        }
        MouseEventKind::Down(MouseButton::Left) => {
            if open {
                return true;
            }
            if over.is_some() {
                app.state.focus = Focus::Sidebar;
                return true;
            }
            false
        }
        MouseEventKind::Down(_) if open => {
            app.close_dir_dropdown();
            true
        }
        MouseEventKind::Up(MouseButton::Left) => {
            if open {
                if let Some(index) = row_under {
                    app.dir_dropdown_activate(index);
                } else if over == Some(ToolbarAction::DirectorySwitcher) || !in_dropdown {
                    app.close_dir_dropdown();
                }
                return true;
            }
            match over {
                Some(action) => {
                    app.run_toolbar_action(action);
                    true
                }
                None => false,
            }
        }
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp if open => {
            app.dir_dropdown_move(if matches!(mouse.kind, MouseEventKind::ScrollDown) { 1 } else { -1 });
            true
        }
        _ => false,
    }
}

/// Keys while the directory drop-down is open: Up/Down (or k/j) move, Enter swaps the root, Esc closes. Any other
/// key closes the drop-down and then runs as usual (returns false).
pub(super) fn handle_dir_dropdown_key(app: &mut App, key: crossterm::event::KeyEvent) -> bool {
    if !app.toolbar_active() {
        app.close_dir_dropdown();
        return false;
    }
    let plain = !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER);
    match key.code {
        KeyCode::Esc => app.close_dir_dropdown(),
        KeyCode::Up => app.dir_dropdown_move(-1),
        KeyCode::Down => app.dir_dropdown_move(1),
        KeyCode::Char('k') if plain => app.dir_dropdown_move(-1),
        KeyCode::Char('j') if plain => app.dir_dropdown_move(1),
        KeyCode::Enter => app.dir_dropdown_activate(app.state.toolbar.dropdown_selected),
        _ => {
            app.close_dir_dropdown();
            return false;
        }
    }
    app.state.keymap.reset_pending();
    true
}
