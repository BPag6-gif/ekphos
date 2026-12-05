use super::*;

pub(super) fn handle_standard_mode(app: &mut App, key: crossterm::event::KeyEvent) {
    if let Some(movement) = standard_movement(key) {
        let extend = key.modifiers.contains(KeyModifiers::SHIFT);
        app.editor.move_cursor_with_selection(movement, extend);
        return;
    }

    match key.code {
        KeyCode::Esc => leave_standard_editor(app),
        KeyCode::Char(_) if control_key(key, 's') || control_key(key, 'o') => {
            app.save_edit_in_place();
        }
        KeyCode::Char(_) if control_key(key, 'f') || control_key(key, 'w') => {
            app.editor.cancel_selection();
            app.start_buffer_search();
        }
        KeyCode::Char(_) if control_key(key, 'a') => app.editor.select_all(),
        KeyCode::Char(_) if control_key(key, 'c') || super_key(key, 'c') => app.editor.copy(),
        KeyCode::Char(_) if control_key(key, 'x') => app.editor.cut(),
        KeyCode::Char(_) if control_key(key, 'v') || control_key(key, 'u') => paste_into_editor(app, None),
        KeyCode::Char(_) if control_key(key, 'k') => {
            if app.editor.has_selection() {
                app.editor.cut();
            } else {
                app.editor.delete_current_line();
            }
            app.update_editor_highlights();
        }
        KeyCode::Char(_) if control_key(key, 'z') && key.modifiers.contains(KeyModifiers::SHIFT) => {
            app.editor.cancel_selection();
            app.editor.redo();
            app.update_editor_highlights();
        }
        KeyCode::Char(_) if control_key(key, 'z') => {
            app.editor.cancel_selection();
            app.editor.undo();
            app.update_editor_highlights();
        }
        KeyCode::Char(_) if control_key(key, 'y') => {
            app.editor.cancel_selection();
            app.editor.redo();
            app.update_editor_highlights();
        }
        KeyCode::Backspace | KeyCode::Delete if app.editor.has_selection() => {
            app.editor.delete_selection();
            app.update_editor_highlights();
        }
        KeyCode::Tab if key.modifiers.is_empty() && app.editor.indent_selected_lines() => {}
        KeyCode::Tab if key.modifiers.is_empty() && app.editor.indent_current_list_item() => {}
        KeyCode::BackTab if !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) => {
            if !app.editor.outdent_selected_lines() {
                app.editor.outdent_current_list_item();
            }
        }
        KeyCode::Tab if key.modifiers == KeyModifiers::SHIFT => {
            if !app.editor.outdent_selected_lines() {
                app.editor.outdent_current_list_item();
            }
        }
        KeyCode::Char(_) if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) => {}
        KeyCode::Backspace | KeyCode::Delete if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) => {}
        KeyCode::Tab if !key.modifiers.is_empty() => {}
        KeyCode::Char(_) | KeyCode::Enter | KeyCode::Backspace | KeyCode::Delete | KeyCode::Tab => handle_editor_text_input(app, key),
        _ => {}
    }
}

fn control_key(key: crossterm::event::KeyEvent, expected: char) -> bool {
    let KeyCode::Char(actual) = key.code else {
        return false;
    };
    actual.eq_ignore_ascii_case(&expected) && key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::SUPER)
}

/// Cmd+`expected` (reaches the app only from terminals that report the Super modifier).
fn super_key(key: crossterm::event::KeyEvent, expected: char) -> bool {
    matches!(key.code, KeyCode::Char(actual) if actual.eq_ignore_ascii_case(&expected)) && key.modifiers.contains(KeyModifiers::SUPER) && !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
}

fn standard_movement(key: crossterm::event::KeyEvent) -> Option<CursorMove> {
    let word_modifier = key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    let document_modifier = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Left if word_modifier => Some(CursorMove::WordBack),
        KeyCode::Right if word_modifier => Some(CursorMove::WordForward),
        KeyCode::Left => Some(CursorMove::Back),
        KeyCode::Right => Some(CursorMove::Forward),
        KeyCode::Up => Some(CursorMove::Up),
        KeyCode::Down => Some(CursorMove::Down),
        KeyCode::Home if document_modifier => Some(CursorMove::Top),
        KeyCode::End if document_modifier => Some(CursorMove::Bottom),
        KeyCode::Home => Some(CursorMove::Head),
        KeyCode::End => Some(CursorMove::End),
        KeyCode::PageUp => Some(CursorMove::PageUp),
        KeyCode::PageDown => Some(CursorMove::PageDown),
        _ => None,
    }
}

fn leave_standard_editor(app: &mut App) {
    app.editor.cancel_selection();
    if app.has_unsaved_changes() {
        app.state.dialog = DialogState::UnsavedChanges;
    } else {
        app.cancel_edit();
        update_cursor_style(app);
    }
}

pub(super) fn switch_editing_mode(app: &mut App) {
    app.open_editor_mode_selector();
}

pub(super) fn apply_editing_mode(app: &mut App, mode: EditingMode) {
    if mode == app.state.config.editor.mode {
        return;
    }
    if app.editor.mode == Mode::Edit {
        app.editor.helix_end();
    }
    app.editor.helix.reset_transient();
    if let Some(state) = app.editor.block_insert_state.take() {
        apply_block_insert(app, state);
    }
    if app.editor.vim.macros.is_recording() {
        app.editor.vim.macros.stop_recording();
    }
    app.end_buffer_search();
    app.editor.clear_search_highlights();
    app.editor.cancel_selection();
    app.editor.clear_visual_line_selection();
    app.editor.clear_visual_block_selection();
    app.editor.visual_line_anchor = None;
    app.editor.visual_line_current = None;
    app.editor.visual_block_anchor = None;
    app.editor.pending_operator = None;
    app.editor.pending_delete = None;
    app.state.context_menu = None;
    app.editor.wiki_autocomplete = WikiAutocompleteState::None;
    app.state.keymap.reset_pending();
    app.editor.vim.reset_pending();
    app.editor.vim.command_buffer.clear();
    app.editor.vim.search_buffer.clear();
    app.editor.vim.status_message = None;
    app.editor.vim.mode = VimMode::Normal;
    app.set_editing_mode_preference(mode);
    if mode == EditingMode::Helix && app.editor.mode == Mode::Edit {
        app.editor.helix_begin();
    }
    update_cursor_style(app);
    app.update_editor_block();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::AppDependencies;
    use crate::clipboard::{Clipboard, MemoryClipboard};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

    struct StandardApp {
        app: App,
        root: PathBuf,
        note_path: PathBuf,
        clipboard: Arc<MemoryClipboard>,
    }

    impl StandardApp {
        fn new() -> Self {
            let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("ekphos-standard-{}-{id}", std::process::id()));
            let vault = root.join("vault");
            fs::create_dir_all(&vault).unwrap();
            let note_path = vault.join("fixture.md");
            fs::write(&note_path, "hello world").unwrap();
            let config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, editor: crate::config::EditorConfig { mode: EditingMode::Standard, ..Default::default() }, ..Default::default() };
            let clipboard = Arc::new(MemoryClipboard::default());
            let mut dependencies = AppDependencies::headless(root.join("config"), root.join("cache"));
            dependencies.clipboard = clipboard.clone();
            let mut app = App::new_injected(config, vault, None, dependencies);
            app.state.show_welcome = false;
            app.state.dialog = DialogState::None;
            app.enter_edit_mode();
            Self { app, root, note_path, clipboard }
        }

        fn attachments(&self) -> Vec<PathBuf> {
            let mut paths: Vec<PathBuf> = fs::read_dir(self.root.join("vault/attachments")).map(|entries| entries.map(|entry| entry.unwrap().path()).collect()).unwrap_or_default();
            paths.sort();
            paths
        }
    }

    impl Drop for StandardApp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn key(code: KeyCode, modifiers: KeyModifiers) -> crossterm::event::KeyEvent {
        crossterm::event::KeyEvent::new(code, modifiers)
    }

    #[test]
    fn direct_typing_and_shift_movement_use_standard_selection() {
        let mut fixture = StandardApp::new();
        fixture.app.editor.set_cursor(0, 0);
        handle_standard_mode(&mut fixture.app, key(KeyCode::Right, KeyModifiers::SHIFT));
        handle_standard_mode(&mut fixture.app, key(KeyCode::Right, KeyModifiers::SHIFT));
        assert_eq!(fixture.app.editor.selected_text().as_deref(), Some("he"));
        handle_standard_mode(&mut fixture.app, key(KeyCode::Char('H'), KeyModifiers::SHIFT));
        assert_eq!(fixture.app.editor.text(), "Hllo world");
    }

    #[test]
    fn ctrl_s_saves_without_leaving_edit_mode() {
        let mut fixture = StandardApp::new();
        fixture.app.editor.set_cursor(0, 11);
        handle_standard_mode(&mut fixture.app, key(KeyCode::Char('!'), KeyModifiers::NONE));
        handle_standard_mode(&mut fixture.app, key(KeyCode::Char('s'), KeyModifiers::CONTROL));
        assert_eq!(fixture.app.editor.mode, Mode::Edit);
        assert_eq!(fs::read_to_string(&fixture.note_path).unwrap(), "hello world!");
        assert!(!fixture.app.has_unsaved_changes());
    }

    #[test]
    fn escape_prompts_only_when_changes_are_unsaved() {
        let mut fixture = StandardApp::new();
        handle_standard_mode(&mut fixture.app, key(KeyCode::Char('!'), KeyModifiers::NONE));
        handle_standard_mode(&mut fixture.app, key(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(fixture.app.state.dialog, DialogState::UnsavedChanges);
        assert_eq!(fixture.app.editor.mode, Mode::Edit);
    }

    #[test]
    fn ctrl_v_saves_clipboard_image_data_as_a_linked_attachment() {
        let mut fixture = StandardApp::new();
        fixture.clipboard.set_image_png(b"png bytes".to_vec());
        fixture.app.editor.set_cursor(0, 0);
        handle_standard_mode(&mut fixture.app, key(KeyCode::Char('v'), KeyModifiers::CONTROL));
        let attachments = fixture.attachments();
        assert_eq!(attachments.len(), 1);
        assert_eq!(fs::read(&attachments[0]).unwrap(), b"png bytes");
        let name = attachments[0].file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("Pasted image ") && name.ends_with(".png"), "{name}");
        assert_eq!(fixture.app.editor.text(), format!("![](attachments/{})hello world", name.replace(' ', "%20")));
        assert_eq!(fixture.app.resolve_image_path(&format!("attachments/{}", name.replace(' ', "%20"))), Some(attachments[0].clone()));
    }

    #[test]
    fn clipboard_text_wins_over_image_data() {
        let mut fixture = StandardApp::new();
        fixture.clipboard.set_image_png(b"png bytes".to_vec());
        fixture.clipboard.set_text("pasted ").unwrap();
        fixture.app.editor.set_cursor(0, 0);
        handle_standard_mode(&mut fixture.app, key(KeyCode::Char('v'), KeyModifiers::CONTROL));
        assert_eq!(fixture.app.editor.text(), "pasted hello world");
        assert!(fixture.attachments().is_empty());
    }

    #[test]
    fn copied_image_files_are_copied_into_the_attachments_folder() {
        let mut fixture = StandardApp::new();
        let photo = fixture.root.join("photo.png");
        fs::write(&photo, b"photo").unwrap();
        fixture.clipboard.set_text("photo.png").unwrap();
        fixture.clipboard.set_files([photo.clone()]);
        fixture.app.editor.set_cursor(0, 0);
        handle_standard_mode(&mut fixture.app, key(KeyCode::Char('v'), KeyModifiers::CONTROL));
        assert_eq!(fixture.attachments(), vec![fixture.root.join("vault/attachments/photo.png")]);
        assert_eq!(fs::read(fixture.root.join("vault/attachments/photo.png")).unwrap(), b"photo");
        assert_eq!(fixture.app.editor.text(), "![](attachments/photo.png)hello world");
        assert!(photo.exists());
    }

    #[test]
    fn attachments_dir_can_follow_the_current_note() {
        let mut fixture = StandardApp::new();
        fixture.app.state.config.attachments_dir = "./assets".to_string();
        fixture.clipboard.set_image_png(b"png bytes".to_vec());
        fixture.app.editor.set_cursor(0, 0);
        handle_standard_mode(&mut fixture.app, key(KeyCode::Char('v'), KeyModifiers::CONTROL));
        assert_eq!(fs::read_dir(fixture.root.join("vault/assets")).unwrap().count(), 1);
        assert!(fixture.app.editor.text().starts_with("![](assets/Pasted%20image%20"));
    }

    #[test]
    fn invalid_attachments_dir_reports_an_error_without_pasting() {
        let mut fixture = StandardApp::new();
        fixture.app.state.config.attachments_dir = "../outside".to_string();
        fixture.clipboard.set_image_png(b"png bytes".to_vec());
        handle_standard_mode(&mut fixture.app, key(KeyCode::Char('v'), KeyModifiers::CONTROL));
        assert_eq!(fixture.app.editor.text(), "hello world");
        assert!(fixture.app.state.toast.as_ref().is_some_and(|toast| toast.message.starts_with("Couldn't paste image: attachments_dir")));
        assert!(!fixture.root.join("outside").exists());
    }

    #[test]
    fn vim_clipboard_register_put_pastes_images() {
        let mut fixture = StandardApp::new();
        fixture.app.state.config.editor.mode = EditingMode::Vim;
        fixture.app.editor.vim.mode = VimMode::Normal;
        fixture.clipboard.set_image_png(b"png bytes".to_vec());
        fixture.app.editor.set_cursor(0, 4);
        for character in ['"', '+', 'p'] {
            handle_edit_mode(&mut fixture.app, key(KeyCode::Char(character), KeyModifiers::NONE));
        }
        let attachments = fixture.attachments();
        assert_eq!(attachments.len(), 1);
        let name = attachments[0].file_name().unwrap().to_str().unwrap().replace(' ', "%20");
        assert_eq!(fixture.app.editor.text(), format!("hello![](attachments/{name}) world"));
    }

    #[test]
    fn vim_insert_ctrl_v_pastes_images() {
        let mut fixture = StandardApp::new();
        fixture.app.state.config.editor.mode = EditingMode::Vim;
        fixture.app.editor.vim.mode = VimMode::Insert;
        fixture.clipboard.set_image_png(b"png bytes".to_vec());
        fixture.app.editor.set_cursor(0, 5);
        handle_edit_mode(&mut fixture.app, key(KeyCode::Char('v'), KeyModifiers::CONTROL));
        let attachments = fixture.attachments();
        assert_eq!(attachments.len(), 1);
        let name = attachments[0].file_name().unwrap().to_str().unwrap().replace(' ', "%20");
        assert_eq!(fixture.app.editor.text(), format!("hello![](attachments/{name}) world"));
        assert_eq!(fixture.app.editor.vim.mode, VimMode::Insert);
    }

    #[test]
    fn standard_movement_supports_word_and_document_modifiers() {
        assert_eq!(standard_movement(key(KeyCode::Left, KeyModifiers::CONTROL)), Some(CursorMove::WordBack));
        assert_eq!(standard_movement(key(KeyCode::Right, KeyModifiers::ALT)), Some(CursorMove::WordForward));
        assert_eq!(standard_movement(key(KeyCode::Home, KeyModifiers::CONTROL)), Some(CursorMove::Top));
        assert_eq!(standard_movement(key(KeyCode::End, KeyModifiers::CONTROL)), Some(CursorMove::Bottom));
    }

    #[test]
    fn ctrl_l_inserts_one_undoable_task_prefix() {
        let mut fixture = StandardApp::new();
        fixture.app.editor.set_cursor(0, 5);
        handle_edit_mode(&mut fixture.app, key(KeyCode::Char('l'), KeyModifiers::CONTROL));
        assert_eq!(fixture.app.editor.text(), "- [ ] #task hello world");
        assert_eq!(fixture.app.editor.cursor(), (0, 17));

        handle_edit_mode(&mut fixture.app, key(KeyCode::Char('l'), KeyModifiers::CONTROL));
        assert_eq!(fixture.app.editor.text(), "- [ ] #task hello world");
        assert!(fixture.app.editor.undo());
        assert_eq!(fixture.app.editor.text(), "hello world");
        assert_eq!(fixture.app.editor.cursor(), (0, 5));
    }

    #[test]
    fn tab_folds_headings_and_still_indents_plain_lines() {
        let mut fixture = StandardApp::new();
        fixture.app.editor.select_all();
        fixture.app.editor.insert_str("# Heading\ninside\n# Next\nplain");
        fixture.app.editor.set_cursor(0, 0);

        handle_edit_mode(&mut fixture.app, key(KeyCode::Tab, KeyModifiers::NONE));
        assert!(fixture.app.editor.is_heading_folded(0));
        handle_edit_mode(&mut fixture.app, key(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(fixture.app.editor.cursor().0, 2);

        fixture.app.editor.set_cursor(3, 0);
        handle_edit_mode(&mut fixture.app, key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(fixture.app.editor.line(3), Some("\tplain"));
    }

    #[test]
    fn tab_and_shift_tab_change_the_current_list_item_level() {
        let mut fixture = StandardApp::new();
        fixture.app.editor.select_all();
        fixture.app.editor.insert_str("- first\n- second\n1. ordered\n- [ ] task");

        fixture.app.editor.set_cursor(1, 5);
        handle_edit_mode(&mut fixture.app, key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(fixture.app.editor.line(1), Some("\t- second"));
        assert_eq!(fixture.app.editor.cursor(), (1, 6));

        handle_edit_mode(&mut fixture.app, key(KeyCode::BackTab, KeyModifiers::SHIFT));
        assert_eq!(fixture.app.editor.line(1), Some("- second"));
        assert_eq!(fixture.app.editor.cursor(), (1, 5));

        fixture.app.editor.set_cursor(2, 4);
        handle_edit_mode(&mut fixture.app, key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(fixture.app.editor.line(2), Some("\t1. ordered"));
        handle_edit_mode(&mut fixture.app, key(KeyCode::Tab, KeyModifiers::SHIFT));
        assert_eq!(fixture.app.editor.line(2), Some("1. ordered"));

        fixture.app.editor.set_cursor(3, 6);
        handle_edit_mode(&mut fixture.app, key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(fixture.app.editor.line(3), Some("\t- [ ] task"));
    }

    #[test]
    fn vim_insert_tab_and_shift_tab_move_entire_list_items() {
        let mut fixture = StandardApp::new();
        fixture.app.editor.select_all();
        fixture.app.editor.insert_str("- first\n- second\n1. ordered\n- [ ] task\nplain");
        fixture.app.state.config.editor.mode = EditingMode::Vim;
        fixture.app.editor.vim.mode = VimMode::Insert;

        for (row, original, outdent_key, modifiers) in [(1, "- second", KeyCode::BackTab, KeyModifiers::NONE), (2, "1. ordered", KeyCode::Tab, KeyModifiers::SHIFT), (3, "- [ ] task", KeyCode::BackTab, KeyModifiers::SHIFT)] {
            let col = original.chars().count();
            fixture.app.editor.set_cursor(row, col);
            handle_edit_mode(&mut fixture.app, key(KeyCode::Tab, KeyModifiers::NONE));
            assert_eq!(fixture.app.editor.line(row), Some(format!("\t{original}").as_str()));
            assert_eq!(fixture.app.editor.cursor(), (row, col + 1));

            handle_edit_mode(&mut fixture.app, key(outdent_key, modifiers));
            assert_eq!(fixture.app.editor.line(row), Some(original));
            assert_eq!(fixture.app.editor.cursor(), (row, col));
        }

        assert_eq!(fixture.app.editor.line(0), Some("- first"));

        fixture.app.editor.set_cursor(4, 2);
        handle_edit_mode(&mut fixture.app, key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(fixture.app.editor.line(4), Some("pl\tain"));
        assert_eq!(fixture.app.editor.vim.mode, VimMode::Insert);
    }

    #[test]
    fn tab_and_shift_tab_indent_selected_lines_without_replacing_text() {
        let mut fixture = StandardApp::new();
        fixture.app.editor.select_all();
        fixture.app.editor.insert_str("one\ntwo\nthree");
        fixture.app.editor.set_cursor(0, 0);
        fixture.app.editor.start_selection();
        fixture.app.editor.set_cursor(2, 0);

        handle_edit_mode(&mut fixture.app, key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(fixture.app.editor.text(), "\tone\n\ttwo\nthree");
        assert_eq!(fixture.app.editor.selection_range(), Some((Position::new(0, 1), Position::new(2, 0))));

        handle_edit_mode(&mut fixture.app, key(KeyCode::BackTab, KeyModifiers::SHIFT));
        assert_eq!(fixture.app.editor.text(), "one\ntwo\nthree");
        assert_eq!(fixture.app.editor.selection_range(), Some((Position::new(0, 0), Position::new(2, 0))));

        assert!(fixture.app.editor.undo());
        assert_eq!(fixture.app.editor.text(), "\tone\n\ttwo\nthree");
        assert!(fixture.app.editor.undo());
        assert_eq!(fixture.app.editor.text(), "one\ntwo\nthree");
    }

    #[test]
    fn tab_indents_the_line_containing_a_partial_selection() {
        let mut fixture = StandardApp::new();
        fixture.app.editor.set_cursor(0, 1);
        fixture.app.editor.start_selection();
        fixture.app.editor.set_cursor(0, 4);

        handle_edit_mode(&mut fixture.app, key(KeyCode::Tab, KeyModifiers::NONE));

        assert_eq!(fixture.app.editor.text(), "\thello world");
        assert_eq!(fixture.app.editor.selected_text().as_deref(), Some("ell"));
    }

    #[test]
    fn enter_on_a_tab_folded_heading_appends_after_its_existing_content() {
        let mut fixture = StandardApp::new();
        fixture.app.editor.select_all();
        fixture.app.editor.insert_str("# Heading\nfirst\nexisting\n# Next");
        fixture.app.editor.set_cursor(0, "# Heading".chars().count());

        handle_edit_mode(&mut fixture.app, key(KeyCode::Tab, KeyModifiers::NONE));
        assert!(fixture.app.editor.is_heading_folded(0));

        handle_edit_mode(&mut fixture.app, key(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(fixture.app.editor.text(), "# Heading\nfirst\nexisting\n\n# Next");
        assert_eq!(fixture.app.editor.cursor(), (3, 0));
        assert!(!fixture.app.editor.is_heading_folded(0));
        assert!(!fixture.app.editor.is_row_hidden(3));
    }

    #[test]
    fn vim_za_zm_and_zr_control_editor_folds() {
        let mut fixture = StandardApp::new();
        fixture.app.editor.select_all();
        fixture.app.editor.insert_str("# Heading\ninside\n## Nested\nnested body\n# Next\nbody");
        fixture.app.editor.set_cursor(0, 0);
        fixture.app.state.config.editor.mode = EditingMode::Vim;

        handle_edit_mode(&mut fixture.app, key(KeyCode::Char('z'), KeyModifiers::NONE));
        handle_edit_mode(&mut fixture.app, key(KeyCode::Char('a'), KeyModifiers::NONE));
        assert!(fixture.app.editor.is_heading_folded(0));

        handle_edit_mode(&mut fixture.app, key(KeyCode::Char('z'), KeyModifiers::NONE));
        handle_edit_mode(&mut fixture.app, key(KeyCode::Char('a'), KeyModifiers::NONE));
        assert!(!fixture.app.editor.is_heading_folded(0));

        handle_edit_mode(&mut fixture.app, key(KeyCode::Char('z'), KeyModifiers::NONE));
        handle_edit_mode(&mut fixture.app, key(KeyCode::Char('M'), KeyModifiers::SHIFT));
        assert!(fixture.app.editor.is_heading_folded(0));
        assert!(fixture.app.editor.is_heading_folded(2));

        handle_edit_mode(&mut fixture.app, key(KeyCode::Char('z'), KeyModifiers::NONE));
        handle_edit_mode(&mut fixture.app, key(KeyCode::Char('R'), KeyModifiers::SHIFT));
        assert!(!fixture.app.editor.is_heading_folded(0));
        assert!(!fixture.app.editor.is_heading_folded(2));
    }

    #[test]
    fn double_bracket_completion_keeps_the_precise_trigger_position() {
        let mut fixture = StandardApp::new();
        fixture.app.editor.set_cursor(0, 11);
        handle_standard_mode(&mut fixture.app, key(KeyCode::Char('['), KeyModifiers::NONE));
        handle_standard_mode(&mut fixture.app, key(KeyCode::Char('['), KeyModifiers::NONE));
        let WikiAutocompleteState::Open { trigger_pos, .. } = fixture.app.editor.wiki_autocomplete else {
            panic!("double brackets should open wiki completion");
        };
        assert_eq!(trigger_pos, (0, 11));
    }

    #[test]
    fn editing_mode_preference_is_persisted() {
        let mut fixture = StandardApp::new();
        assert_eq!(fixture.app.toggle_editing_mode_preference(), EditingMode::Vim);
        let config_dir = fixture.app.config_path().parent().unwrap().to_path_buf();
        let persisted = Config::load_from_dir(&config_dir);
        assert_eq!(persisted.editor.mode, EditingMode::Vim);
    }
}
