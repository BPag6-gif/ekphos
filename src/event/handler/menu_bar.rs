//! Driving the menu bar: opening it (F10, Alt+letter, a click on a title), moving through menus with the keyboard
//! or the pointer, and turning the chosen [`MenuAction`] into the call its key would make. While a menu is open it
//! owns the keyboard and the pointer; the focused pane is never touched, so closing leaves focus exactly where it
//! was (an action may of course move it, as its key would).
use super::*;
use crate::app::{ContextAction, MenuAction, ViewMode, SETTINGS_ENTRIES};
use crate::ui::regions::Target;

/// Whether the menu bar may open right now: it is shown and no modal or text field is in the way.
pub(super) fn menu_bar_key_allowed(app: &App) -> bool {
    app.menu_bar_visible() && context_menu_key_allowed(app)
}

/// The macOS Option-key characters (US layout) that stand for Alt+F / E / V / G / H when the terminal does not
/// send Option as Alt (kitty's `macos_option_as_alt`).
const OPTION_COMPOSED: [(char, char); 5] = [('ƒ', 'f'), ('´', 'e'), ('√', 'v'), ('©', 'g'), ('˙', 'h')];

/// The menu `key` opens, if it is the menu key (F10, rebindable as `open_menu_bar`) or an Alt+mnemonic.
pub(super) fn menu_bar_trigger(app: &App, key: crossterm::event::KeyEvent) -> Option<usize> {
    if !menu_bar_key_allowed(app) {
        return None;
    }
    if app.state.keymap.is_single_key_for(AppCommand::OpenMenuBar, key) {
        return Some(0);
    }
    let KeyCode::Char(character) = key.code else { return None };
    // Helix binds Alt+letters of its own while editing.
    if app.editor.mode == Mode::Edit && app.state.config.editor.mode == EditingMode::Helix {
        return None;
    }
    if key.modifiers.contains(KeyModifiers::ALT) && !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER) {
        return App::menu_for_mnemonic(character);
    }
    // Option-composed characters could be typed text, so they only count where no text is being entered.
    if key.modifiers.is_empty() && app.editor.mode == Mode::Normal {
        let letter = OPTION_COMPOSED.iter().find(|(composed, _)| *composed == character).map(|(_, letter)| *letter)?;
        return App::menu_for_mnemonic(letter);
    }
    None
}

/// Open menu `menu` from the keyboard.
pub(super) fn open_menu_from_keyboard(app: &mut App, menu: usize) {
    app.state.keymap.reset_pending();
    app.close_dir_dropdown();
    app.state.context_menu = None;
    app.open_menu(menu);
}

/// Keys while a menu is open: it is modal, so every key is consumed. Returns true when an item asked to quit.
pub(super) fn handle_menu_bar_key(app: &mut App, key: crossterm::event::KeyEvent) -> bool {
    app.state.keymap.reset_pending();
    let ctrl_or_super = key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    if app.state.keymap.is_single_key_for(AppCommand::OpenMenuBar, key) {
        app.close_menu_bar();
        return false;
    }
    let action = match key.code {
        KeyCode::Esc => {
            app.menu_back();
            None
        }
        KeyCode::Left if !ctrl_or_super => {
            let submenu_open = app.state.menu_bar.open.as_ref().is_some_and(|open| open.levels.len() > 1);
            if submenu_open {
                app.menu_back();
            } else {
                app.menu_switch(-1);
            }
            None
        }
        KeyCode::Right if !ctrl_or_super => {
            if !app.menu_enter_submenu() {
                app.menu_switch(1);
            }
            None
        }
        KeyCode::Tab => {
            app.menu_switch(1);
            None
        }
        KeyCode::BackTab => {
            app.menu_switch(-1);
            None
        }
        KeyCode::Up => {
            app.menu_move(-1);
            None
        }
        KeyCode::Down => {
            app.menu_move(1);
            None
        }
        KeyCode::Home => {
            app.menu_move_to_edge(false);
            None
        }
        KeyCode::End => {
            app.menu_move_to_edge(true);
            None
        }
        KeyCode::Enter | KeyCode::Char(' ') if !alt && !ctrl_or_super => app.menu_activate(),
        // Alt+letter jumps to another menu; a plain letter chooses the item with that mnemonic.
        KeyCode::Char(character) if alt && !ctrl_or_super => {
            if let Some(menu) = App::menu_for_mnemonic(character) {
                app.open_menu(menu);
            }
            None
        }
        KeyCode::Char(character) if !alt && !ctrl_or_super => app.menu_choose_by_mnemonic(character),
        _ => None,
    };
    match action {
        Some(action) => run_menu_action(app, action),
        None => false,
    }
}

/// Mouse events for the menu bar. Returns true when the event was consumed. Hit-testing reads the geometry
/// `App::relayout_menu_bar` last derived, so it is right even for events in the same batch as the one that
/// opened the menu.
pub(super) fn handle_menu_bar_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) -> bool {
    if !app.menu_bar_visible() {
        return false;
    }
    let (column, row) = (mouse.column, mouse.row);
    if !app.state.menu_bar.is_open() {
        if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) {
            // The regions say whether a modal covers the bar.
            if let Some(&Target::MenuTitle(title)) = app.state.regions.hit(column, row) {
                app.state.context_menu = None;
                app.close_dir_dropdown();
                app.open_menu_for_pointer(title);
                return true;
            }
        }
        return false;
    }
    app.relayout_menu_bar();
    let current = app.state.menu_bar.open.as_ref().map(|open| open.menu);
    let title = app.state.menu_bar.title_at(column, row);
    let item = app.state.menu_bar.row_at(column, row);
    match mouse.kind {
        MouseEventKind::Moved | MouseEventKind::Drag(_) => {
            if let Some(title) = title.filter(|title| Some(*title) != current) {
                app.open_menu_for_pointer(title);
            } else if let Some((level, index)) = item {
                app.menu_hover(level, index);
            }
            true
        }
        MouseEventKind::Down(MouseButton::Left) => {
            if let Some(title) = title {
                if Some(title) == current {
                    app.close_menu_bar();
                } else {
                    app.open_menu_for_pointer(title);
                }
            } else if let Some((level, index)) = item {
                let action = app.menu_choose(level, index);
                if let Some(action) = action {
                    if run_menu_action(app, action) {
                        app.state.menu_bar.quit_requested = true;
                    }
                }
            } else if !app.state.menu_bar.popup_contains(column, row) {
                app.close_menu_bar();
            }
            true
        }
        MouseEventKind::Down(MouseButton::Right) => {
            let inside = title.is_some() || app.state.menu_bar.popup_contains(column, row);
            app.close_menu_bar();
            if !inside {
                crate::ui::regions::build(app, app.state.screen_area);
            }
            inside
        }
        MouseEventKind::Down(_) => {
            app.close_menu_bar();
            true
        }
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
            let delta = if mouse.kind == MouseEventKind::ScrollDown { 1 } else { -1 };
            let pointer = ratatui::layout::Position::new(column, row);
            let level = app.state.menu_bar.open.as_ref().and_then(|open| open.levels.iter().rposition(|level| level.area.contains(pointer)));
            if let Some(level) = level {
                app.menu_scroll(level, delta);
            }
            true
        }
        _ => true,
    }
}

fn leave_editor_for_view(app: &mut App) {
    app.editor.cancel_selection();
    if app.has_unsaved_changes() {
        app.state.dialog = DialogState::UnsavedChanges;
    } else {
        app.cancel_edit();
        update_cursor_style(app);
    }
}

/// Run a chosen menu item the way its key would. Returns true when the app should quit.
pub(super) fn run_menu_action(app: &mut App, action: MenuAction) -> bool {
    let editing = app.editor.mode == Mode::Edit;
    match action {
        MenuAction::Command(command) => return execute_app_command(app, command),
        MenuAction::NewDesign => app.run_sidebar_action(crate::app::SidebarAction::NewDesign),
        MenuAction::OpenFolder => {
            app.state.focus = Focus::Sidebar;
            app.open_dir_dropdown();
        }
        MenuAction::OpenRecent(index) => {
            if let Some(path) = app.recent_root_at(index) {
                app.switch_root(path);
            }
        }
        MenuAction::Save => {
            app.save_edit_in_place();
        }
        MenuAction::Undo | MenuAction::Redo => {
            let undo = action == MenuAction::Undo;
            if editing {
                app.editor.cancel_selection();
                if undo {
                    app.editor.undo();
                } else {
                    app.editor.redo();
                }
                app.update_editor_highlights();
            } else {
                return execute_app_command(app, if undo { AppCommand::CanvasUndo } else { AppCommand::CanvasRedo });
            }
        }
        MenuAction::Cut | MenuAction::Paste | MenuAction::SelectAll if editing => run_editor_action(
            app,
            match action {
                MenuAction::Cut => ContextAction::EditorCut,
                MenuAction::Paste => ContextAction::EditorPaste,
                _ => ContextAction::EditorSelectAll,
            },
        ),
        MenuAction::Copy if editing => run_editor_action(app, ContextAction::EditorCopy),
        MenuAction::Copy => {
            if app.copy_content_selection() {
                app.show_toast("Copied the selection", crate::app::ToastKind::Success);
            }
        }
        MenuAction::Cut | MenuAction::Paste | MenuAction::SelectAll => {}
        MenuAction::Highlight if editing => {
            app.highlight_current_selection(crate::app::HighlightColor::Yellow, None);
        }
        MenuAction::Highlight => return execute_app_command(app, AppCommand::HighlightSelection),
        MenuAction::HighlightColor(color) => {
            app.highlight_current_selection(color, None);
        }
        MenuAction::Comment if editing => editor_comment(app),
        MenuAction::Comment => return execute_app_command(app, AppCommand::CommentSelection),
        MenuAction::RemoveHighlight => {
            if let Some(annotation) = crate::app::annotation_under_cursor(app) {
                app.remove_annotation(annotation);
            }
        }
        MenuAction::SetViewMode(ViewMode::View) => {
            if editing {
                leave_editor_for_view(app);
            }
        }
        MenuAction::SetViewMode(mode) => {
            let live = mode == ViewMode::LiveEdit;
            if app.state.config.editor.live_editor != live {
                app.toggle_live_editor();
            }
            if !editing {
                return execute_app_command(app, AppCommand::EditNote);
            }
        }
        MenuAction::ToggleWordWrap => app.toggle_line_wrap(),
        MenuAction::ToggleSetting(index) => {
            if let Some(entry) = SETTINGS_ENTRIES.get(index) {
                (entry.toggle)(app);
            }
        }
        MenuAction::SetEditingMode(mode) => apply_editing_mode(app, mode),
        MenuAction::SetTheme(index) => app.set_theme_at(index),
        MenuAction::NextNote => app.step_note(1),
        MenuAction::PreviousNote => app.step_note(-1),
        MenuAction::GoToTab(index) => {
            app.tab_go_to(index);
            update_cursor_style(app);
        }
        MenuAction::GoToHeading => app.focus_outline_for_heading(),
        MenuAction::PdfPage(delta) => {
            app.state.focus = Focus::Content;
            app.pdf_turn(delta);
        }
        MenuAction::PdfGoToPage => {
            app.state.focus = Focus::Content;
            app.pdf_start_goto();
        }
        MenuAction::NextHighlight => app.step_highlight(1),
        MenuAction::PreviousHighlight => app.step_highlight(-1),
        MenuAction::About => app.state.dialog = DialogState::About,
    }
    false
}
