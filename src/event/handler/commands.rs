use super::*;

/// Returns true if the app should quit.
/// Keys while text is selected in the rendered note: Ctrl+C, Cmd+C or `y` copy the selection's Markdown, Esc
/// drops it, and any other key drops it and acts as usual. Returns true when the key was used up here.
fn handle_content_selection_key(app: &mut App, key: crossterm::event::KeyEvent) -> bool {
    if !app.content_has_selection() {
        return false;
    }
    let copy = match key.code {
        KeyCode::Char(character) if character.eq_ignore_ascii_case(&'c') => key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER) && !key.modifiers.contains(KeyModifiers::ALT),
        KeyCode::Char('y') => key.modifiers.is_empty(),
        _ => false,
    };
    if copy {
        if app.copy_content_selection() {
            app.show_toast("Copied the selection", crate::app::ToastKind::Success);
        }
        return true;
    }
    // The highlight keys act on the selection, so they must run before it is dropped.
    if app.annotations_available() || app.is_read_only() {
        for command in [AppCommand::HighlightSelection, AppCommand::CommentSelection] {
            if app.state.keymap.is_single_key_for(command, key) {
                app.state.keymap.reset_pending();
                if !app.refuse_if_read_only() {
                    execute_app_command(app, command);
                }
                return true;
            }
        }
    }
    app.clear_content_selection();
    key.code == KeyCode::Esc
}

pub(super) fn handle_normal_mode(app: &mut App, key: crossterm::event::KeyEvent) -> bool {
    app.state.status_message = None; // Clear old status message on new keystroke
    if handle_content_selection_key(app, key) {
        app.state.keymap.reset_pending();
        return false;
    }
    let idle_canvas = app.state.focus == Focus::Content && app.active_document_kind() == Some(crate::vault::VaultFileKind::Canvas) && !app.canvas_editor_active() && !app.canvas_overlay_active() && !app.canvas_interaction_active();
    if idle_canvas {
        let available: Vec<_> = AppCommand::ALL.into_iter().filter(|command| app_command_available(app, *command)).collect();
        match app.state.keymap.resolve(key, |command| available.contains(&command)) {
            KeyResolution::Command(command) => return execute_app_command(app, command),
            KeyResolution::Pending => return false,
            KeyResolution::NoMatch => {}
        }
    }
    if handle_structured_document_key(app, key) {
        app.state.keymap.reset_pending();
        return false;
    }
    if idle_canvas {
        return false;
    }
    let available: Vec<_> = AppCommand::ALL.into_iter().filter(|command| app_command_available(app, *command)).collect();
    let resolution = app.state.keymap.resolve(key, |command| available.contains(&command));
    match resolution {
        KeyResolution::Command(command) => execute_app_command(app, command),
        KeyResolution::NoMatch | KeyResolution::Pending => false,
    }
}

fn handle_structured_document_key(app: &mut App, key: crossterm::event::KeyEvent) -> bool {
    if app.state.focus != Focus::Content {
        return false;
    }
    match app.active_document_kind() {
        Some(crate::vault::VaultFileKind::Base) => {
            if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) {
                return false;
            }
            match key.code {
                KeyCode::Left => app.base_move_column(-1),
                KeyCode::Right => app.base_move_column(1),
                KeyCode::PageUp => app.base_move_selection(-10),
                KeyCode::PageDown => app.base_move_selection(10),
                KeyCode::Char('[') => app.base_change_view(-1),
                KeyCode::Char(']') => app.base_change_view(1),
                _ => return false,
            }
        }
        Some(crate::vault::VaultFileKind::Sheet) => return handle_sheet_key(app, key),
        Some(crate::vault::VaultFileKind::Pdf) => return app.pdf_key(key),
        Some(crate::vault::VaultFileKind::Csv) => return app.csv_key(key),
        Some(crate::vault::VaultFileKind::Canvas) => {
            let shifted = key.modifiers.contains(KeyModifiers::SHIFT);
            let alt = key.modifiers.contains(KeyModifiers::ALT);
            let command_modifier = key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER);
            if app.canvas_overlay_active() {
                if command_modifier || alt {
                    return false;
                }
                match &app.structured.canvas.overlay {
                    crate::app::CanvasOverlay::Menu(_) => match key.code {
                        KeyCode::Esc => {
                            app.canvas_close_overlay();
                        }
                        KeyCode::Up | KeyCode::Char('k') => {
                            app.canvas_menu_move_selection(-1);
                        }
                        KeyCode::Down | KeyCode::Char('j') => {
                            app.canvas_menu_move_selection(1);
                        }
                        KeyCode::Enter | KeyCode::Char(' ') => {
                            app.canvas_activate_menu_selection();
                        }
                        KeyCode::Home => {
                            if let crate::app::CanvasOverlay::Menu(menu) = &mut app.structured.canvas.overlay {
                                menu.selected_index = 0;
                            }
                        }
                        KeyCode::End => {
                            if let crate::app::CanvasOverlay::Menu(menu) = &mut app.structured.canvas.overlay {
                                menu.selected_index = menu.items.len().saturating_sub(1);
                            }
                        }
                        _ => {}
                    },
                    crate::app::CanvasOverlay::FilePicker(_) => match key.code {
                        KeyCode::Esc => {
                            app.canvas_close_overlay();
                        }
                        KeyCode::Enter => {
                            app.canvas_activate_file_picker_selection();
                        }
                        KeyCode::Up => {
                            app.canvas_file_picker_move_selection(-1);
                        }
                        KeyCode::Down => {
                            app.canvas_file_picker_move_selection(1);
                        }
                        KeyCode::PageUp => {
                            app.canvas_file_picker_move_page(-1);
                        }
                        KeyCode::PageDown => {
                            app.canvas_file_picker_move_page(1);
                        }
                        KeyCode::Backspace => {
                            app.canvas_file_picker_pop_char();
                        }
                        KeyCode::Char(character) if !command_modifier && !alt => {
                            app.canvas_file_picker_push_char(character);
                        }
                        _ => {}
                    },
                    crate::app::CanvasOverlay::None => {}
                }
                return true;
            }
            if app.canvas_editor_active() {
                let multiline = app.structured.canvas.editor.as_ref().is_some_and(|editor| editor.field.multiline());
                match key.code {
                    KeyCode::Esc => {
                        app.canvas_cancel_node_edit();
                    }
                    KeyCode::Enter if command_modifier || !multiline => {
                        app.canvas_commit_node_edit();
                    }
                    KeyCode::Enter => {
                        app.canvas_edit_insert("\n");
                    }
                    KeyCode::Char('s') if command_modifier => {
                        app.canvas_commit_node_edit();
                    }
                    KeyCode::Backspace => {
                        app.canvas_edit_backspace();
                    }
                    KeyCode::Delete => {
                        app.canvas_edit_delete();
                    }
                    KeyCode::Left => {
                        app.canvas_edit_move_horizontal(-1);
                    }
                    KeyCode::Right => {
                        app.canvas_edit_move_horizontal(1);
                    }
                    KeyCode::Up => {
                        app.canvas_edit_move_vertical(-1);
                    }
                    KeyCode::Down => {
                        app.canvas_edit_move_vertical(1);
                    }
                    KeyCode::PageUp => {
                        app.canvas_edit_move_page(-1);
                    }
                    KeyCode::PageDown => {
                        app.canvas_edit_move_page(1);
                    }
                    KeyCode::Home if command_modifier => {
                        app.canvas_edit_move_document_boundary(false);
                    }
                    KeyCode::End if command_modifier => {
                        app.canvas_edit_move_document_boundary(true);
                    }
                    KeyCode::Home => {
                        app.canvas_edit_move_line_boundary(false);
                    }
                    KeyCode::End => {
                        app.canvas_edit_move_line_boundary(true);
                    }
                    KeyCode::Tab if !shifted => {
                        app.canvas_edit_insert("    ");
                    }
                    KeyCode::Char(character) if !command_modifier && !alt => {
                        let mut encoded = [0; 4];
                        app.canvas_edit_insert(character.encode_utf8(&mut encoded));
                    }
                    _ if command_modifier || alt => return false,
                    _ => {}
                }
                return true;
            }
            if command_modifier {
                return false;
            }
            if shifted && key.code == KeyCode::F(10) {
                app.canvas_open_selection_menu();
                return true;
            }
            if alt {
                match (shifted, key.code) {
                    (true, KeyCode::Left) => app.canvas_resize_selected(-20, 0),
                    (true, KeyCode::Right) => app.canvas_resize_selected(20, 0),
                    (true, KeyCode::Up) => app.canvas_resize_selected(0, -40),
                    (true, KeyCode::Down) => app.canvas_resize_selected(0, 40),
                    (false, KeyCode::Left) => app.canvas_nudge_selected(-20, 0),
                    (false, KeyCode::Right) => app.canvas_nudge_selected(20, 0),
                    (false, KeyCode::Up) => app.canvas_nudge_selected(0, -40),
                    (false, KeyCode::Down) => app.canvas_nudge_selected(0, 40),
                    _ => return false,
                };
                return true;
            }
            if app.canvas_interaction_active() && key.code == KeyCode::Esc {
                app.canvas_cancel_interaction();
                return true;
            }
            if matches!(app.structured.canvas.interaction, crate::app::CanvasInteraction::Connecting { .. }) {
                match key.code {
                    KeyCode::Esc => {
                        app.canvas_cancel_interaction();
                    }
                    KeyCode::Enter => {
                        app.canvas_finish_keyboard_connect();
                    }
                    KeyCode::Left | KeyCode::Char('h') => app.canvas_move_selection(-1.0, 0.0),
                    KeyCode::Right | KeyCode::Char('l') => app.canvas_move_selection(1.0, 0.0),
                    KeyCode::Up | KeyCode::Char('k') => app.canvas_move_selection(0.0, -1.0),
                    KeyCode::Down | KeyCode::Char('j') => app.canvas_move_selection(0.0, 1.0),
                    _ => return false,
                }
                return true;
            }
            match key.code {
                KeyCode::Left if shifted => app.canvas_pan(-120.0, 0.0),
                KeyCode::Right if shifted => app.canvas_pan(120.0, 0.0),
                KeyCode::Up if shifted => app.canvas_pan(0.0, -120.0),
                KeyCode::Down if shifted => app.canvas_pan(0.0, 120.0),
                KeyCode::Char('f') => app.canvas_fit(),
                KeyCode::Char('a' | 'A') => {
                    app.canvas_open_add_menu();
                }
                KeyCode::Char('c') => app.canvas_begin_connect(None, None),
                KeyCode::Char('E') => app.enter_edit_mode(),
                KeyCode::Delete | KeyCode::Backspace | KeyCode::Char('x') => {
                    if app.structured.canvas.selected_edge.is_some() {
                        app.canvas_delete_selected_edge();
                    } else {
                        app.canvas_delete_selected_node();
                    }
                }
                KeyCode::Esc if app.structured.canvas.selected_edge.is_some() => {
                    app.structured.canvas.selected_edge = None;
                    app.state.status_message = Some("Connection deselected".to_string());
                }
                _ => return false,
            }
        }
        Some(crate::vault::VaultFileKind::Markdown | crate::vault::VaultFileKind::Design | crate::vault::VaultFileKind::Word) | None => return false,
    }
    true
}

/// Keys of an open spreadsheet that the shared keymap does not own: moving left and right (`h`/`l` and the
/// arrows, which are pane focus elsewhere), Shift+arrows, paging, row ends, `v` (select a range), `y` and Ctrl+C
/// (copy it), `/` (find) and Ctrl+PageUp/PageDown (sheets). Up/down, `gg`/`G`, Ctrl+D/U and `[`/`]` run through
/// the keymap, so they stay configurable like every other key. Returns whether the key was used.
fn handle_sheet_key(app: &mut App, key: crossterm::event::KeyEvent) -> bool {
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    let command = key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    match key.code {
        KeyCode::Char(character) if character.eq_ignore_ascii_case(&'c') && command && !alt => {
            app.sheet_copy();
        }
        KeyCode::PageDown if command => app.sheet_switch(1),
        KeyCode::PageUp if command => app.sheet_switch(-1),
        _ if command || alt => return false,
        KeyCode::Left if shift => app.sheet_move(0, -1, true),
        KeyCode::Right if shift => app.sheet_move(0, 1, true),
        KeyCode::Up if shift => app.sheet_move(-1, 0, true),
        KeyCode::Down if shift => app.sheet_move(1, 0, true),
        KeyCode::Left | KeyCode::Char('h') => app.sheet_move(0, -1, false),
        KeyCode::Right | KeyCode::Char('l') => app.sheet_move(0, 1, false),
        KeyCode::PageDown => app.sheet_page(1.0, shift),
        KeyCode::PageUp => app.sheet_page(-1.0, shift),
        KeyCode::Home | KeyCode::Char('0') => app.sheet_row_edge(false, shift),
        KeyCode::End | KeyCode::Char('$') => app.sheet_row_edge(true, shift),
        KeyCode::Char('v') => app.sheet_toggle_visual(),
        KeyCode::Char('y') => {
            app.sheet_copy();
        }
        KeyCode::Char('/') => app.start_buffer_search(),
        KeyCode::Esc => return app.sheet_clear_selection(),
        _ => return false,
    }
    true
}

pub fn app_command_available(app: &App, command: AppCommand) -> bool {
    // With the keyboard on the toolbar the list's selection is hidden, so commands that act on it are off.
    if app.toolbar_has_keyboard_focus() && matches!(command, AppCommand::GoFirst | AppCommand::GoLast | AppCommand::DeleteItem | AppCommand::RenameItem | AppCommand::CutItem | AppCommand::PasteItem | AppCommand::CancelCut | AppCommand::SidebarSearch | AppCommand::CycleSort) {
        return false;
    }
    let in_sheet = app.state.focus == Focus::Content && app.active_document_kind() == Some(crate::vault::VaultFileKind::Sheet);
    if in_sheet && matches!(command, AppCommand::ToggleFloatingCursor | AppCommand::ToggleFrontmatter | AppCommand::ToggleFold | AppCommand::FoldAll | AppCommand::UnfoldAll | AppCommand::ContentAction | AppCommand::HighlightSelection | AppCommand::CommentSelection | AppCommand::ToggleAnnotations) {
        return false;
    }
    let tabs = &app.state.tabs;
    match command {
        AppCommand::InsertTask | AppCommand::ToggleEditorFold | AppCommand::EditorHighlightSelection | AppCommand::EditorCommentSelection => false,
        AppCommand::NextTab | AppCommand::PreviousTab | AppCommand::CloseTab => app.tabs_enabled() && tabs.tabs.len() > 1,
        AppCommand::ReopenTab => app.tabs_enabled() && !tabs.closed.is_empty(),
        AppCommand::PinTab => app.tabs_enabled() && !tabs.tabs.is_empty(),
        AppCommand::GoToTab1 | AppCommand::GoToTab2 | AppCommand::GoToTab3 | AppCommand::GoToTab4 | AppCommand::GoToTab5 | AppCommand::GoToTab6 | AppCommand::GoToTab7 | AppCommand::GoToTab8 | AppCommand::GoToTab9 => {
            app.tabs_enabled() && command.tab_index().is_some_and(|n| n < tabs.tabs.len() || (n == 8 && !tabs.tabs.is_empty()))
        }
        AppCommand::HighlightSelection | AppCommand::CommentSelection => app.state.focus == Focus::Content && app.annotations_available(),
        AppCommand::ToggleAnnotations => app.annotations_available(),
        // In a Markdown note, undo/redo step through highlight changes made in the rendered note.
        AppCommand::CanvasUndo | AppCommand::CanvasRedo if app.state.focus == Focus::Content && app.annotations_available() => true,
        AppCommand::CanvasSelectLeft | AppCommand::CanvasSelectRight | AppCommand::CanvasZoomIn | AppCommand::CanvasZoomOut | AppCommand::CanvasUndo | AppCommand::CanvasRedo | AppCommand::ToggleCanvasShortcuts => {
            app.state.focus == Focus::Content && app.active_document_kind() == Some(crate::vault::VaultFileKind::Canvas) && !app.canvas_editor_active() && !app.canvas_overlay_active() && !app.canvas_interaction_active()
        }
        AppCommand::FocusNext | AppCommand::FocusPrevious => !app.state.zen_mode,
        AppCommand::OpenJournal | AppCommand::CreateDocument | AppCommand::CreateFolder | AppCommand::DeleteItem | AppCommand::RenameItem => !app.state.zen_mode,
        AppCommand::CutItem => !app.state.zen_mode && app.state.focus == Focus::Sidebar,
        AppCommand::PasteItem => !app.state.zen_mode && app.state.focus == Focus::Sidebar && app.vault.cut_buffer.is_some(),
        AppCommand::HistoryBack | AppCommand::HistoryForward => app.state.focus != Focus::Sidebar,
        AppCommand::OpenSelected => matches!(app.state.focus, Focus::Content | Focus::Outline),
        AppCommand::ContentAction | AppCommand::NextTarget | AppCommand::PreviousTarget | AppCommand::ToggleFloatingCursor | AppCommand::HalfPageDown | AppCommand::HalfPageUp | AppCommand::ToggleFrontmatter | AppCommand::ToggleFold | AppCommand::FoldAll | AppCommand::UnfoldAll => {
            app.state.focus == Focus::Content
        }
        AppCommand::CancelCut => app.state.focus == Focus::Sidebar && app.vault.cut_buffer.is_some(),
        AppCommand::SidebarSearch | AppCommand::CycleSort => app.state.focus == Focus::Sidebar,
        _ => true,
    }
}

/// Executes a resolved main-view command. Returns true when the app should quit.
pub(super) fn execute_app_command(app: &mut App, command: AppCommand) -> bool {
    match command {
        // A tab with unsaved changes asks first; the dialog's answer finishes the quit.
        AppCommand::Quit => return !app.tabs_guard_quit(),
        AppCommand::NextTab | AppCommand::PreviousTab | AppCommand::CloseTab | AppCommand::ReopenTab | AppCommand::PinTab | AppCommand::GoToTab1 | AppCommand::GoToTab2 | AppCommand::GoToTab3 | AppCommand::GoToTab4 | AppCommand::GoToTab5 | AppCommand::GoToTab6 | AppCommand::GoToTab7 | AppCommand::GoToTab8 | AppCommand::GoToTab9 => run_tab_command(app, command),
        AppCommand::FocusNext => app.toggle_focus(false),
        AppCommand::FocusPrevious => app.toggle_focus(true),
        AppCommand::EditNote => {
            app.push_navigation_history(app.vault.selected_note);
            app.enter_edit_mode();
            update_cursor_style(app);
        }
        AppCommand::CreateDocument => app.run_sidebar_action(crate::app::SidebarAction::NewFile),
        AppCommand::CreateFolder => app.run_sidebar_action(crate::app::SidebarAction::NewFolder),
        AppCommand::DeleteItem => {
            if let Some(item) = app.vault.sidebar_items.get(app.vault.selected_sidebar_index) {
                match &item.kind {
                    SidebarItemKind::Note { .. } => {
                        app.state.dialog = DialogState::DeleteConfirm;
                    }
                    SidebarItemKind::Folder(folder) if folder.path != app.state.config.notes_path() => {
                        app.state.dialog = DialogState::DeleteFolderConfirm;
                    }
                    SidebarItemKind::Folder(_) => app.state.status_message = Some("The vault root cannot be deleted".to_string()),
                }
            }
        }
        AppCommand::CutItem => {
            app.cut_selected_item();
        }
        AppCommand::PasteItem => {
            if let Err(e) = app.paste_cut_item() {
                app.state.status_message = Some(format!("Move failed: {}", e));
            }
        }
        AppCommand::RenameItem => {
            if let Some(item) = app.vault.sidebar_items.get(app.vault.selected_sidebar_index) {
                match &item.kind {
                    SidebarItemKind::Note { note_id } => {
                        if let Some(note) = app.vault.notes.iter().find(|note| note.id == *note_id) {
                            app.state.input_buffer = note.title.clone();
                            app.state.dialog_error = None;
                            app.state.dialog = DialogState::RenameNote;
                        }
                    }
                    SidebarItemKind::Folder(folder) if folder.path != app.state.config.notes_path() => {
                        app.state.input_buffer = item.display_name.clone();
                        app.state.dialog_error = None;
                        app.state.dialog = DialogState::RenameFolder;
                    }
                    SidebarItemKind::Folder(_) => app.state.status_message = Some("The vault root cannot be renamed".to_string()),
                }
            }
        }
        AppCommand::ReloadConfig => {
            app.reload_config();
            app.state.needs_full_clear = true;
        }
        AppCommand::ReloadFiles => {
            app.reload_on_focus();
            app.state.needs_full_clear = true;
        }
        AppCommand::OpenQuickSearch => app.open_search_picker(),
        AppCommand::OpenThemeSelector => app.open_theme_selector(),
        AppCommand::OpenSettingsMenu => app.open_settings_menu(),
        AppCommand::OpenJournal => app.open_or_create_journal(),
        AppCommand::MoveDown => match app.state.focus {
            Focus::Sidebar => app.next_sidebar_item(),
            Focus::Outline => app.next_outline(),
            Focus::Content if app.active_document_kind() == Some(crate::vault::VaultFileKind::Sheet) => app.sheet_move(1, 0, false),
            Focus::Content => {
                if app.active_document_kind() == Some(crate::vault::VaultFileKind::Base) {
                    app.base_move_selection(1);
                } else if app.active_document_kind() == Some(crate::vault::VaultFileKind::Canvas) {
                    app.canvas_move_selection(0.0, 1.0);
                } else if app.editor.floating_cursor_mode {
                    app.floating_move_down();
                } else {
                    app.next_content_line();
                }
                app.sync_outline_to_content();
            }
        },
        AppCommand::MoveUp => match app.state.focus {
            Focus::Sidebar => app.sidebar_move_up(),
            Focus::Outline => app.previous_outline(),
            Focus::Content if app.active_document_kind() == Some(crate::vault::VaultFileKind::Sheet) => app.sheet_move(-1, 0, false),
            Focus::Content => {
                if app.active_document_kind() == Some(crate::vault::VaultFileKind::Base) {
                    app.base_move_selection(-1);
                } else if app.active_document_kind() == Some(crate::vault::VaultFileKind::Canvas) {
                    app.canvas_move_selection(0.0, -1.0);
                } else if app.editor.floating_cursor_mode {
                    app.floating_move_up();
                } else {
                    app.previous_content_line();
                }
                app.sync_outline_to_content();
            }
        },
        AppCommand::Activate => match app.state.focus {
            Focus::Content if app.active_document_kind() == Some(crate::vault::VaultFileKind::Sheet) => {}
            Focus::Content => {
                if app.active_document_kind() == Some(crate::vault::VaultFileKind::Base) {
                    app.open_selected_base_row();
                } else if app.active_document_kind() == Some(crate::vault::VaultFileKind::Canvas) {
                    if app.structured.canvas.selected_edge.is_some() {
                        app.state.status_message = Some("Press Delete to detach this connection".to_string());
                    } else {
                        app.canvas_activate_selected_node();
                    }
                } else if !app.open_current_diagram() && !open_selected_content_target(app) {
                    app.open_current_image();
                }
            }
            Focus::Outline => app.jump_to_outline(),
            Focus::Sidebar => app.handle_sidebar_enter(),
        },
        AppCommand::ToggleOutline => app.toggle_outline_collapsed(),
        AppCommand::HistoryBack => {
            app.navigate_back();
        }
        AppCommand::HistoryForward => {
            app.navigate_forward();
        }
        AppCommand::OpenSelected => {
            if app.state.focus == Focus::Content && app.active_document_kind() == Some(crate::vault::VaultFileKind::Sheet) {
            } else if app.state.focus == Focus::Content {
                if app.active_document_kind() == Some(crate::vault::VaultFileKind::Base) {
                    app.open_selected_base_row();
                } else if app.active_document_kind() == Some(crate::vault::VaultFileKind::Canvas) {
                    app.open_selected_canvas_node();
                } else if !app.open_current_diagram() && !open_selected_content_target(app) {
                    app.open_current_image();
                }
            } else if app.state.focus == Focus::Outline {
                app.jump_to_outline();
            }
        }
        AppCommand::ShowHelp => app.state.dialog = DialogState::Help,
        AppCommand::ShowChangelog => app.open_changelog(),
        AppCommand::SidebarSearch => app.activate_sidebar_search(),
        AppCommand::CycleSort => app.cycle_sort_mode(),
        AppCommand::ToggleEditorMode => {
            if app.state.focus == Focus::Content && app.active_document_kind() == Some(crate::vault::VaultFileKind::Canvas) {
                app.canvas_begin_node_edit();
            } else {
                switch_editing_mode(app);
            }
        }
        AppCommand::CanvasSelectLeft => app.canvas_move_selection(-1.0, 0.0),
        AppCommand::CanvasSelectRight => app.canvas_move_selection(1.0, 0.0),
        AppCommand::CanvasZoomIn => app.canvas_zoom(1.2),
        AppCommand::CanvasZoomOut => app.canvas_zoom(1.0 / 1.2),
        AppCommand::CanvasUndo if app.annotations_available() => {
            if !app.undo_view_annotation() && !app.has_view_annotation_history(false) {
                app.state.status_message = Some("Nothing to undo".to_string());
            }
        }
        AppCommand::CanvasRedo if app.annotations_available() => {
            if !app.redo_view_annotation() && !app.has_view_annotation_history(true) {
                app.state.status_message = Some("Nothing to redo".to_string());
            }
        }
        AppCommand::CanvasUndo => {
            app.canvas_undo();
        }
        AppCommand::CanvasRedo => {
            app.canvas_redo();
        }
        AppCommand::HighlightSelection => {
            app.highlight_current_selection(crate::app::HighlightColor::Yellow, None);
        }
        AppCommand::CommentSelection => {
            if app.content_has_selection() {
                app.open_comment_for_selection(crate::app::HighlightColor::Yellow);
            } else if let Some(annotation) = app.annotation_on_content_cursor() {
                app.open_comment_for(annotation);
            } else {
                app.show_error_toast("Select some text to comment on");
            }
        }
        AppCommand::ToggleAnnotations => app.toggle_annotation_list(),
        AppCommand::ToggleCanvasShortcuts => app.canvas_toggle_shortcuts(),
        AppCommand::ContentAction => {
            if app.active_document_kind() == Some(crate::vault::VaultFileKind::Base) {
                app.open_selected_base_row();
            } else if app.active_document_kind() == Some(crate::vault::VaultFileKind::Canvas) {
                if app.structured.canvas.selected_edge.is_some() {
                    app.state.status_message = Some("Press Delete to detach this connection".to_string());
                } else {
                    app.canvas_activate_selected_node();
                }
            } else if let Some(crate::app::ContentItem::TaskItem { .. }) = app.document.content_items.get(app.document.content_cursor) {
                if app.is_task_checkbox_selected() || !open_selected_content_target(app) {
                    app.toggle_current_task();
                }
            } else if let Some(crate::app::ContentItem::Details { .. }) = app.document.content_items.get(app.document.content_cursor) {
                app.toggle_current_details();
            } else if app.open_current_diagram() {
            } else if app.is_callout_foldable_at(app.document.content_cursor) {
                app.toggle_callout_fold_at(app.document.content_cursor);
            } else if app.is_heading_at(app.document.content_cursor) {
                app.toggle_current_heading_fold();
            } else {
                open_selected_content_target(app);
            }
        }
        AppCommand::NextTarget => {
            if app.active_document_kind() == Some(crate::vault::VaultFileKind::Sheet) {
                app.sheet_switch(1);
            } else if app.active_document_kind() == Some(crate::vault::VaultFileKind::Canvas) {
                app.canvas_cycle_edge(1);
            } else {
                app.next_link();
            }
        }
        AppCommand::PreviousTarget => {
            if app.active_document_kind() == Some(crate::vault::VaultFileKind::Sheet) {
                app.sheet_switch(-1);
            } else if app.active_document_kind() == Some(crate::vault::VaultFileKind::Canvas) {
                app.canvas_cycle_edge(-1);
            } else {
                app.previous_link();
            }
        }
        AppCommand::ToggleFloatingCursor => app.toggle_floating_cursor(),
        AppCommand::ToggleSidebar => app.toggle_sidebar_collapsed(),
        AppCommand::HalfPageDown if app.active_document_kind() == Some(crate::vault::VaultFileKind::Sheet) => app.sheet_page(0.5, false),
        AppCommand::HalfPageUp if app.active_document_kind() == Some(crate::vault::VaultFileKind::Sheet) => app.sheet_page(-0.5, false),
        AppCommand::HalfPageDown => {
            app.half_page_down_content();
            app.sync_outline_to_content();
        }
        AppCommand::HalfPageUp => {
            app.half_page_up_content();
            app.sync_outline_to_content();
        }
        AppCommand::FindInBuffer => app.start_buffer_search(),
        AppCommand::OpenGraph => {
            app.build_graph();
            app.state.dialog = DialogState::GraphView;
        }
        AppCommand::OpenTaskView => app.open_task_view(),
        AppCommand::ToggleZen => app.toggle_zen_mode(),
        AppCommand::ToggleFrontmatter => app.toggle_frontmatter_hidden(),
        AppCommand::ToggleFold => {
            if app.is_callout_foldable_at(app.document.content_cursor) {
                app.toggle_callout_fold_at(app.document.content_cursor);
            } else {
                app.toggle_current_heading_fold();
            }
        }
        AppCommand::FoldAll => app.fold_all_headings(),
        AppCommand::UnfoldAll => app.unfold_all_headings(),
        AppCommand::GoFirst => match app.state.focus {
            Focus::Sidebar => app.goto_first_sidebar_item(),
            Focus::Outline => app.goto_first_outline(),
            Focus::Content if app.active_document_kind() == Some(crate::vault::VaultFileKind::Sheet) => app.sheet_first_row(),
            Focus::Content => {
                if app.active_document_kind() == Some(crate::vault::VaultFileKind::Base) {
                    app.structured.base.selected_row = 0;
                } else if app.active_document_kind() == Some(crate::vault::VaultFileKind::Canvas) {
                    app.structured.canvas.selected_node = 0;
                } else {
                    app.goto_first_content_line();
                    app.sync_outline_to_content();
                }
            }
        },
        AppCommand::GoLast => match app.state.focus {
            Focus::Sidebar => app.goto_last_sidebar_item(),
            Focus::Outline => app.goto_last_outline(),
            Focus::Content if app.active_document_kind() == Some(crate::vault::VaultFileKind::Sheet) => app.sheet_last_row(),
            Focus::Content => {
                if app.active_document_kind() == Some(crate::vault::VaultFileKind::Base) {
                    let count = app.structured.base.result.as_ref().map(|result| result.groups.iter().map(|group| group.rows.len()).sum::<usize>()).unwrap_or(0);
                    app.structured.base.selected_row = count.saturating_sub(1);
                } else if app.active_document_kind() == Some(crate::vault::VaultFileKind::Canvas) {
                    let count = app.structured.canvas.document.as_ref().map_or(0, |canvas| canvas.nodes.len());
                    app.structured.canvas.selected_node = count.saturating_sub(1);
                } else {
                    app.goto_last_content_line();
                    app.sync_outline_to_content();
                }
            }
        },
        AppCommand::CancelCut => app.clear_cut_buffer(),
        AppCommand::ShrinkPanel => app.resize_focused_panel(-Config::PANEL_RESIZE_STEP_PERCENT),
        AppCommand::GrowPanel => app.resize_focused_panel(Config::PANEL_RESIZE_STEP_PERCENT),
        AppCommand::OpenMenuBar => {
            app.close_dir_dropdown();
            app.open_menu_bar();
        }
        AppCommand::InsertTask | AppCommand::ToggleEditorFold | AppCommand::EditorHighlightSelection | AppCommand::EditorCommentSelection => {}
    }
    false
}

/// Run one of the tab commands (see [`AppCommand::is_tab_command`]).
pub(super) fn run_tab_command(app: &mut App, command: AppCommand) {
    match command {
        AppCommand::NextTab => {
            app.tab_step(1);
        }
        AppCommand::PreviousTab => {
            app.tab_step(-1);
        }
        AppCommand::CloseTab => {
            app.tab_close_active();
        }
        AppCommand::ReopenTab => {
            app.tab_reopen();
        }
        AppCommand::PinTab => app.tab_toggle_pin(app.state.tabs.active),
        other => {
            if let Some(n) = other.tab_index() {
                app.tab_go_to(n);
            }
        }
    }
    update_cursor_style(app);
}
