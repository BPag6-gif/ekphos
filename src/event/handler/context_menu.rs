//! Opening, driving and running the app-wide context menu (see `app::state::context_menu` for what each target
//! offers). Mouse: right-click opens at the pointer; hovering highlights; a click runs the item or, outside the
//! menu, closes it. Keyboard: the menu key (or Shift+F10) opens it for the focused row; arrows/j/k move, Enter or
//! Space runs, Esc closes.
use super::*;
use crate::app::{ContextAction, ContextTarget};

/// Whether `key` asks for the context menu of the focused item.
pub(super) fn is_context_menu_key(key: crossterm::event::KeyEvent) -> bool {
    key.code == KeyCode::Menu || (key.code == KeyCode::F(10) && key.modifiers == KeyModifiers::SHIFT)
}

/// Whether the menu key may open a menu right now: no modal on top and no text being typed elsewhere.
pub(super) fn context_menu_key_allowed(app: &App) -> bool {
    app.state.dialog == DialogState::None
        && !app.state.show_welcome
        && !app.state.show_changelog
        && matches!(app.search.search_picker, SearchPickerState::Closed)
        && !app.search.search_active
        && !app.search.buffer_search.active
        && !app.canvas_editor_active()
        && !app.canvas_overlay_active()
        && app.state.footer.settings_menu.is_none()
}

/// Open the menu of the focused row (sidebar item, outline heading, note item) or of the editor.
pub(super) fn open_context_menu_for_focus(app: &mut App) -> bool {
    let Some((target, anchor)) = app.context_target_for_focus() else {
        return false;
    };
    prepare_target(app, &target);
    app.open_context_menu(anchor, target)
}

/// Open the menu for whatever is under the pointer at `(column, row)`. Returns whether a menu opened.
pub(super) fn open_context_menu_at_pointer(app: &mut App, column: u16, row: u16) -> bool {
    let Some(target) = app.context_target_at(column, row) else {
        return false;
    };
    prepare_target(app, &target);
    app.open_context_menu((column, row), target)
}

/// Selection side effects of opening a menu on `target`, so the thing it is about is the one highlighted and the
/// row commands (rename, delete, cut, ...) act on it.
fn prepare_target(app: &mut App, target: &ContextTarget) {
    match target {
        ContextTarget::SidebarNote { index, .. } | ContextTarget::SidebarFolder { index, .. } => app.select_sidebar_row(*index),
        ContextTarget::SidebarBlank { .. } => app.state.focus = Focus::Sidebar,
        ContextTarget::OutlineItem { index, .. } => {
            app.document.outline_state.select(Some(*index));
            app.state.focus = Focus::Outline;
        }
        ContextTarget::ContentLink { item, .. }
        | ContextTarget::ContentWiki { item, .. }
        | ContextTarget::ContentImage { item, .. }
        | ContextTarget::ContentDiagram { item }
        | ContextTarget::ContentTask { item }
        | ContextTarget::ContentFold { item, .. }
        | ContextTarget::ContentProse { item } => {
            app.state.focus = Focus::Content;
            if app.is_content_item_visible(*item) {
                app.document.content_cursor = *item;
                app.document.selected_link_index = 0;
            }
        }
        ContextTarget::Editor { .. } => {}
    }
}

/// Mouse events while a context menu is open. Returns true when the event was consumed; a right-click outside the
/// menu closes it and returns false so it can open a menu at the new spot.
pub(super) fn handle_context_menu_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) -> bool {
    let Some(menu) = app.state.context_menu.as_ref() else {
        return false;
    };
    let over = menu.item_at(mouse.column, mouse.row);
    let inside = menu.area.contains(ratatui::layout::Position::new(mouse.column, mouse.row));
    match mouse.kind {
        MouseEventKind::Moved => {
            if let (Some(index), Some(menu)) = (over, app.state.context_menu.as_mut()) {
                menu.selected = index;
            }
            true
        }
        MouseEventKind::Down(MouseButton::Left) => {
            run_menu_item(app, over);
            true
        }
        MouseEventKind::Down(MouseButton::Right) => {
            app.close_context_menu();
            inside
        }
        MouseEventKind::Down(_) => {
            app.close_context_menu();
            true
        }
        _ => true,
    }
}

/// Keys while a context menu is open: it is modal, so every key is consumed.
pub(super) fn handle_context_menu_key(app: &mut App, key: crossterm::event::KeyEvent) {
    app.state.keymap.reset_pending();
    let plain = !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER);
    let selected = app.state.context_menu.as_ref().map(|menu| menu.selected);
    match key.code {
        KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') if plain => app.close_context_menu(),
        KeyCode::Up | KeyCode::Char('k') if plain => {
            if let Some(menu) = app.state.context_menu.as_mut() {
                menu.move_selection(-1);
            }
        }
        KeyCode::Down | KeyCode::Char('j') if plain => {
            if let Some(menu) = app.state.context_menu.as_mut() {
                menu.move_selection(1);
            }
        }
        KeyCode::Home => {
            if let Some(menu) = app.state.context_menu.as_mut() {
                menu.selected = 0;
            }
        }
        KeyCode::End => {
            if let Some(menu) = app.state.context_menu.as_mut() {
                menu.selected = menu.items.len().saturating_sub(1);
            }
        }
        KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Right | KeyCode::Char('l') if plain => run_menu_item(app, selected),
        _ => {}
    }
}

/// Close the menu and run the item at `index` (nothing runs when `index` is `None`).
pub(super) fn run_menu_item(app: &mut App, index: Option<usize>) {
    let Some(menu) = app.state.context_menu.take() else {
        return;
    };
    if let Some(item) = index.and_then(|index| menu.items.get(index)) {
        run_context_action(app, menu.target, item.action);
    }
}

fn selected_sidebar_row(target: &ContextTarget) -> Option<usize> {
    match target {
        ContextTarget::SidebarNote { index, .. } | ContextTarget::SidebarFolder { index, .. } => Some(*index),
        _ => None,
    }
}

/// Run `action` against `target`.
pub(super) fn run_context_action(app: &mut App, target: ContextTarget, action: ContextAction) {
    use ContextAction as A;
    if let Some(index) = selected_sidebar_row(&target) {
        if app.vault.selected_sidebar_index != index {
            app.select_sidebar_row(index);
        }
    }
    match action {
        A::Open => app.handle_sidebar_enter(),
        A::OpenInEditor => {
            app.handle_sidebar_enter();
            execute_app_command(app, AppCommand::EditNote);
        }
        A::Rename => {
            execute_app_command(app, AppCommand::RenameItem);
        }
        A::Delete => {
            execute_app_command(app, AppCommand::DeleteItem);
        }
        A::Duplicate => {
            if let Err(error) = app.duplicate_selected_note() {
                app.show_error_toast(error);
            }
        }
        A::Cut => {
            app.cut_selected_item();
        }
        A::Paste => {
            let destination = match &target {
                ContextTarget::SidebarFolder { index, .. } => app.sidebar_row_path(*index).map(|(path, _)| path),
                _ => None,
            }
            .unwrap_or_else(|| app.state.config.notes_path());
            if let Err(error) = app.paste_cut_item_into(destination) {
                app.state.status_message = Some(format!("Move failed: {error}"));
            }
        }
        A::CopyPath => match &target {
            ContextTarget::ContentImage { path, .. } => {
                let text = app.image_path_for_copy(path);
                app.copy_text_to_clipboard(&text, "the path");
            }
            _ => {
                if let Some((path, _)) = selected_sidebar_row(&target).and_then(|index| app.sidebar_row_path(index)) {
                    app.copy_text_to_clipboard(&path.to_string_lossy(), "the path");
                }
            }
        },
        A::Reveal => {
            if let Some((path, _)) = selected_sidebar_row(&target).and_then(|index| app.sidebar_row_path(index)) {
                app.reveal_in_file_manager(&path);
            }
        }
        A::Properties => {
            if let Some((path, _)) = selected_sidebar_row(&target).and_then(|index| app.sidebar_row_path(index)) {
                app.open_properties(&path);
            }
        }
        A::NewNote | A::NewFolder => {
            let folder = match &target {
                ContextTarget::SidebarFolder { index, .. } => app.sidebar_row_path(*index).map(|(path, _)| path),
                _ => None,
            };
            app.open_create_dialog_in(if action == A::NewNote { crate::app::SidebarAction::NewFile } else { crate::app::SidebarAction::NewFolder }, folder);
        }
        A::OpenLink => match target {
            ContextTarget::ContentLink { url, .. } | ContextTarget::Editor { link: Some(url), .. } => app.open_link(&url),
            ContextTarget::ContentWiki { target, heading, .. } => {
                app.navigate_to_wiki_link_with_heading(&target, heading.as_deref());
            }
            _ => {}
        },
        A::CopyLink => match target {
            ContextTarget::ContentLink { url, .. } => app.copy_text_to_clipboard(&url, "the link"),
            ContextTarget::ContentWiki { target, heading, .. } => {
                let link = match heading {
                    Some(heading) => format!("[[{target}#{heading}]]"),
                    None => format!("[[{target}]]"),
                };
                app.copy_text_to_clipboard(&link, "the link");
            }
            _ => {}
        },
        A::CreateNote => {
            if let ContextTarget::ContentWiki { target, .. } = target {
                app.editor.pending_wiki_target = Some(target);
                app.state.dialog = DialogState::CreateWikiNote;
            }
        }
        A::OpenImage => {
            if let ContextTarget::ContentImage { path, .. } = target {
                app.open_path_or_url(&path);
            }
        }
        A::OpenDiagram => {
            if let ContextTarget::ContentDiagram { item } = target {
                app.open_diagram_viewer(item);
            }
        }
        A::CopyDiagramSource => {
            if let ContextTarget::ContentDiagram { item } = target {
                if let Some(source) = app.diagram_source_at(item) {
                    app.copy_text_to_clipboard(&source, "the diagram source");
                }
            }
        }
        A::ToggleTask => {
            if let ContextTarget::ContentTask { item } = target {
                app.toggle_task_at(item);
            }
        }
        A::ToggleFold => match target {
            ContextTarget::ContentFold { item, .. } => toggle_fold_at(app, item),
            ContextTarget::OutlineItem { index, .. } => {
                if let Some(line) = app.document.outline.get(index).map(|item| item.line) {
                    toggle_fold_at(app, line);
                }
            }
            _ => {}
        },
        A::EditHere => {
            if let ContextTarget::ContentProse { item } = target {
                app.document.content_cursor = item;
                app.document.selected_link_index = 0;
                execute_app_command(app, AppCommand::EditNote);
            }
        }
        A::CopyLine => {
            if let ContextTarget::ContentProse { item } = target {
                if let Some(text) = app.content_item_text(item) {
                    app.copy_text_to_clipboard(&text, "the line");
                }
            }
        }
        A::GoToHeading => {
            if let ContextTarget::OutlineItem { index, .. } = target {
                app.document.outline_state.select(Some(index));
                app.jump_to_outline();
            }
        }
        A::EditorCut | A::EditorCopy | A::EditorPaste | A::EditorSelectAll => run_editor_action(app, action),
    }
}

/// Fold or unfold the heading, foldable callout or `<details>` block at content item `item`.
fn toggle_fold_at(app: &mut App, item: usize) {
    if app.item_is_details_at(item) {
        app.toggle_details_at(item);
    } else if app.is_callout_foldable_at(item) {
        app.toggle_callout_fold_at(item);
    } else if app.is_heading_at(item) {
        app.toggle_heading_fold_at(item);
    }
}

/// Cut, copy, paste or select-all in the editor, in whichever editing mode is active.
fn run_editor_action(app: &mut App, action: ContextAction) {
    if app.state.config.editor.mode == EditingMode::Helix {
        match action {
            ContextAction::EditorCopy => {
                app.editor.helix.selected_register = Some('+');
                yank(app);
            }
            ContextAction::EditorCut => {
                app.editor.helix.selected_register = Some('+');
                yank(app);
                app.editor.helix_replace(&[String::new()], crate::editor::HelixRangeMode::Selection);
            }
            ContextAction::EditorPaste => paste_into_editor(app, None),
            _ => helix_select_all(app),
        }
        app.update_editor_block();
        return;
    }
    match action {
        ContextAction::EditorCopy => {
            app.editor.copy();
            app.editor.cancel_selection();
            if app.state.config.editor.mode == EditingMode::Vim {
                app.editor.vim.mode = VimMode::Normal;
                update_cursor_style(app);
            }
        }
        ContextAction::EditorCut => {
            app.editor.cut();
            if app.state.config.editor.mode == EditingMode::Vim {
                app.editor.vim.mode = VimMode::Normal;
                update_cursor_style(app);
            }
        }
        ContextAction::EditorPaste => paste_into_editor(app, None),
        _ => {
            app.editor.select_all();
            if app.state.config.editor.mode == EditingMode::Vim {
                app.editor.vim.mode = VimMode::Visual;
                update_cursor_style(app);
            }
        }
    }
    app.update_editor_block();
}
