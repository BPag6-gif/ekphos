//! Mouse on the tab bar: a press selects a tab (and starts dragging it to a new place), the button closes it
//! (or unpins a pinned one), middle-click closes, right-click opens the tab's menu, the wheel and the arrows
//! scroll hidden tabs into view through `ui::row_viewport`, and moving the pointer over the bar marks the
//! hovered tab. Tabs are keyed by what the last frame drew (`tabs.hits`), exactly like every other region.
use super::*;
use crate::ui::regions::Target;
use crate::ui::tab_bar::WHEEL_COLUMNS;

/// Two presses on a tab within this time make a preview tab permanent.
const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(400);

/// Whether tab `index` shows its button (so a press on it is a press on the button).
fn button_is_live(app: &App, index: usize) -> bool {
    app.state.tabs.tabs.get(index).is_some_and(|tab| tab.pinned || tab.modified || index == app.state.tabs.active || app.state.tabs.hover == Some(index))
}

/// Mouse events for the tab bar. Returns true when the event was used.
pub(super) fn handle_tab_bar_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) -> bool {
    if !app.tabs_enabled() {
        return false;
    }
    // A tab being dragged owns the pointer until the button comes up, wherever it goes.
    if let Some(dragged) = app.state.tabs.drag {
        match mouse.kind {
            MouseEventKind::Drag(MouseButton::Left) => {
                drag_tab_to(app, dragged, mouse.column);
                return true;
            }
            MouseEventKind::Up(MouseButton::Left) => {
                app.state.tabs.drag = None;
                return true;
            }
            _ => {}
        }
    }
    let target = app.state.regions.hit(mouse.column, mouse.row).cloned();
    let on_bar = matches!(target, Some(Target::Tab(_) | Target::TabClose(_) | Target::TabScroll(_) | Target::TabBar));
    if !on_bar {
        app.state.tabs.hover = None;
        return false;
    }
    if matches!(mouse.kind, MouseEventKind::Moved) {
        // The pointer left whatever it hovered in the pane below.
        app.state.mouse_hover_item = None;
        app.state.mouse_hover_inline_image = None;
    }
    let index_of = |target: &Option<Target>| match target {
        Some(Target::Tab(index) | Target::TabClose(index)) => Some(*index),
        _ => None,
    };
    let index = index_of(&target);
    match mouse.kind {
        MouseEventKind::Moved => {
            app.state.tabs.hover = index;
        }
        MouseEventKind::Down(MouseButton::Left) => match target {
            Some(Target::TabClose(index)) if button_is_live(app, index) => {
                if app.state.tabs.tabs.get(index).is_some_and(|tab| tab.pinned) {
                    app.tab_toggle_pin(index);
                } else {
                    app.tab_close(index);
                }
                update_cursor_style(app);
            }
            Some(Target::Tab(index) | Target::TabClose(index)) => {
                let double = app.state.tabs.last_tab_click.is_some_and(|(at, previous)| previous == index && at.elapsed() < DOUBLE_CLICK);
                app.state.tabs.last_tab_click = Some((std::time::Instant::now(), index));
                app.state.focus = Focus::Content;
                if app.tab_activate(index) {
                    if double {
                        app.tab_make_permanent(index);
                    }
                    app.state.tabs.drag = Some(index);
                }
                update_cursor_style(app);
            }
            Some(Target::TabScroll(direction)) => app.state.tabs.wheel.push_rows(i32::from(direction) * WHEEL_COLUMNS * 4),
            _ => {}
        },
        MouseEventKind::Down(MouseButton::Middle) => {
            if let Some(index) = index.filter(|index| app.state.tabs.tabs.get(*index).is_some_and(|tab| !tab.pinned)) {
                app.tab_close(index);
                update_cursor_style(app);
            }
        }
        MouseEventKind::Down(MouseButton::Right) => {
            open_context_menu_at_pointer(app, mouse.column, mouse.row);
        }
        MouseEventKind::ScrollDown | MouseEventKind::ScrollRight => app.state.tabs.wheel.push_rows(WHEEL_COLUMNS),
        MouseEventKind::ScrollUp | MouseEventKind::ScrollLeft => app.state.tabs.wheel.push_rows(-WHEEL_COLUMNS),
        _ => {}
    }
    true
}

/// Move the dragged tab to the place under column `x`; the tabs it passes shift aside at once (only the tab
/// list changes during the drag, the bar is redrawn once per frame like everything else).
fn drag_tab_to(app: &mut App, dragged: usize, x: u16) {
    let under = app.state.tabs.hits.iter().find(|hit| x >= hit.rect.x && x < hit.rect.right()).map(|hit| hit.index);
    if let Some(under) = under.filter(|under| *under != dragged) {
        let placed = app.tab_move(dragged, under);
        app.state.tabs.drag = Some(placed);
    }
}
