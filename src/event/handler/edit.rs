use super::*;

/// The tab keys that stay free in the editor: next, previous and go to a tab (their single-chord bindings, by
/// default Ctrl+PageDown, Ctrl+PageUp and Alt+1..9). Close, reopen and pin keys are not intercepted here because
/// their defaults (Ctrl+W, ...) are text editing keys in some editing modes; the menu and the mouse close tabs.
fn handle_editor_tab_key(app: &mut App, key: crossterm::event::KeyEvent) -> bool {
    if !app.tabs_enabled() {
        return false;
    }
    for command in [AppCommand::NextTab, AppCommand::PreviousTab].into_iter().chain(AppCommand::GO_TO_TAB) {
        if app.state.keymap.is_single_key_for(command, key) && app_command_available(app, command) {
            app.state.keymap.reset_pending();
            run_tab_command(app, command);
            return true;
        }
    }
    false
}

pub(super) fn handle_edit_mode(app: &mut App, key: crossterm::event::KeyEvent) {
    if handle_editor_tab_key(app, key) {
        return;
    }
    match app.state.keymap.resolve(key, |command| matches!(command, AppCommand::ToggleEditorMode | AppCommand::OpenSettingsMenu)) {
        KeyResolution::Command(AppCommand::ToggleEditorMode) => {
            switch_editing_mode(app);
            return;
        }
        KeyResolution::Command(AppCommand::OpenSettingsMenu) => {
            app.open_settings_menu();
            return;
        }
        KeyResolution::Pending => return,
        KeyResolution::Command(_) | KeyResolution::NoMatch => {}
    }
    if key.code == KeyCode::F(1) {
        app.state.dialog = DialogState::Help;
        return;
    }
    if handle_editor_annotation_key(app, key) {
        return;
    }
    if app.state.config.editor.mode == EditingMode::Helix {
        handle_helix_mode(app, key);
        return;
    }
    if handle_wiki_autocomplete(app, key) {
        app.request_highlight_update();
        return;
    }
    if let Some(delete_type) = app.editor.pending_delete {
        match key.code {
            KeyCode::Char('d') => {
                app.editor.pending_delete = None;
                app.editor.cut();
                if delete_type == DeleteType::Line {
                    app.editor.delete_newline();
                }
            }
            KeyCode::Esc => {
                app.editor.pending_delete = None;
                app.editor.cancel_selection();
            }
            _ => {
                app.editor.pending_delete = None;
                app.editor.cancel_selection();
                dispatch_editor_input(app, key);
            }
        }
        app.request_highlight_update();
        app.update_editor_block();
        return;
    }
    if handle_editor_command(app, key) {
        return;
    }
    dispatch_editor_input(app, key);
    app.request_highlight_update();
    app.update_editor_block();
}

/// The editor's highlight keys (`editor_highlight_selection`, `editor_comment_selection`; F7 / F8), in every
/// editing mode. The comment key on an existing highlight edits its comment.
fn handle_editor_annotation_key(app: &mut App, key: crossterm::event::KeyEvent) -> bool {
    if !app.annotations_available() {
        return false;
    }
    let keymap = &app.state.keymap;
    if keymap.is_single_key_for(AppCommand::EditorHighlightSelection, key) {
        app.state.keymap.reset_pending();
        app.highlight_current_selection(crate::app::HighlightColor::Yellow, None);
        return true;
    }
    if !keymap.is_single_key_for(AppCommand::EditorCommentSelection, key) {
        return false;
    }
    app.state.keymap.reset_pending();
    editor_comment(app);
    true
}

/// Highlight the editor's selection and open the comment box, or edit the comment of the highlight under the
/// cursor (the `editor_comment_selection` key, and the Edit menu's Comment item while editing).
pub(super) fn editor_comment(app: &mut App) {
    if app.editor_has_selection() {
        app.open_comment_for_selection(crate::app::HighlightColor::Yellow);
    } else {
        let (row, col) = app.editor.cursor();
        match app.annotation_at_source(row, col) {
            Some(annotation) => {
                app.open_comment_for(annotation);
            }
            None => app.show_error_toast("Select some text to comment on"),
        }
    }
}

fn handle_editor_command(app: &mut App, key: crossterm::event::KeyEvent) -> bool {
    let accepts_line_commands = app.state.config.editor.mode == EditingMode::Standard || matches!(app.editor.vim.mode.input_mode(), VimInputMode::Normal | VimInputMode::Insert | VimInputMode::Replace);
    let cursor_row = app.editor.cursor().0;
    let can_toggle_fold = accepts_line_commands && !app.editor.has_selection() && app.editor.foldable_heading_level(cursor_row).is_some();
    let resolution = app.state.keymap.resolve_editor(key, |command| match command {
        AppCommand::InsertTask => accepts_line_commands,
        AppCommand::ToggleEditorFold => can_toggle_fold,
        _ => false,
    });
    match resolution {
        KeyResolution::Command(AppCommand::InsertTask) => {
            if app.editor.insert_task_on_current_line() {
                app.request_highlight_update();
            }
            true
        }
        KeyResolution::Command(AppCommand::ToggleEditorFold) => {
            if app.editor.toggle_current_heading_fold() {
                app.state.needs_full_clear = true;
                app.editor.editor_scroll_top = app.editor.scroll_offset();
                app.request_highlight_update();
            }
            true
        }
        KeyResolution::Pending => true,
        KeyResolution::Command(_) | KeyResolution::NoMatch => false,
    }
}

fn dispatch_editor_input(app: &mut App, key: crossterm::event::KeyEvent) {
    if app.state.config.editor.mode == EditingMode::Standard {
        handle_standard_mode(app, key);
        return;
    }
    match app.editor.vim.mode.input_mode() {
        VimInputMode::Normal => handle_vim_normal_mode(app, key),
        VimInputMode::Insert => handle_vim_insert_mode(app, key),
        VimInputMode::Replace => handle_vim_replace_mode(app, key),
        VimInputMode::Visual => handle_vim_visual_mode(app, key),
        VimInputMode::Command => handle_vim_command_mode(app, key),
        VimInputMode::Search => handle_vim_search_mode(app, key),
        VimInputMode::SearchLocked => handle_vim_search_locked_mode(app, key),
    }
}
