use super::*;

impl App {
    pub fn clipboard(&self) -> &dyn crate::clipboard::Clipboard {
        self.dependencies.clipboard.as_ref()
    }

    pub fn config_path(&self) -> PathBuf {
        Config::config_path_in(&self.dependencies.config_dir)
    }

    pub fn toggle_editing_mode_preference(&mut self) -> EditingMode {
        let mode = self.state.config.editor.mode.toggled();
        self.set_editing_mode_preference(mode)
    }

    pub fn set_editing_mode_preference(&mut self, mode: EditingMode) -> EditingMode {
        self.state.config.editor.mode = mode;
        match self.state.config.save_to_dir(&self.dependencies.config_dir) {
            Ok(()) => self.show_toast(format!("Editing mode: {}", mode.display_name()), ToastKind::Info),
            Err(error) => self.show_error_toast(format!("Editing mode changed for this session, but the config could not be saved: {error}")),
        }
        mode
    }

    pub fn open_editor_mode_selector(&mut self) {
        self.state.editor_mode_selected = self.state.config.editor.mode;
        self.state.dialog = DialogState::EditorModeSelector;
    }

    /// Sidebar rows reachable by keyboard: every item (the create buttons live on the toolbar row).
    pub fn sidebar_row_count(&self) -> usize {
        self.vault.sidebar_items.len()
    }

    /// The create buttons currently on the toolbar (design files need developer mode).
    pub fn sidebar_actions(&self) -> &'static [SidebarAction] {
        SidebarAction::visible(self.state.config.general.developer_mode)
    }

    /// Open the create dialog for a sidebar action, targeting the folder of the current selection (vault root when nothing is selected).
    pub fn run_sidebar_action(&mut self, action: SidebarAction) {
        if self.state.zen_mode {
            return;
        }
        self.state.input_buffer.clear();
        self.state.dialog_error = None;
        let context_folder = self.get_current_context_folder();
        self.vault.target_folder = if context_folder.as_ref() != Some(&self.state.config.notes_path()) { context_folder } else { None };
        self.state.dialog = match action {
            SidebarAction::NewFolder => DialogState::CreateFolder,
            SidebarAction::NewFile => DialogState::CreateDocument(crate::vault::VaultFileKind::Markdown),
            SidebarAction::NewDesign if self.state.config.general.developer_mode => DialogState::CreateDocument(crate::vault::VaultFileKind::Design),
            SidebarAction::NewDesign => return,
        };
    }

    pub fn next_sidebar_item(&mut self) {
        if self.vault.sidebar_items.is_empty() {
            return;
        }
        if self.state.key_is_repeat && self.vault.selected_sidebar_index + 1 >= self.sidebar_row_count() {
            return; // a held key stops at the bottom instead of wrapping
        }
        self.vault.selected_sidebar_index = (self.vault.selected_sidebar_index + 1) % self.sidebar_row_count();
        self.sync_selected_note_from_sidebar();
        self.update_content_items();
        self.update_outline();
    }

    pub fn previous_sidebar_item(&mut self) {
        if self.vault.sidebar_items.is_empty() {
            return;
        }
        if self.state.key_is_repeat && self.vault.selected_sidebar_index == 0 {
            return; // a held key stops at the top instead of wrapping
        }
        self.vault.selected_sidebar_index = if self.vault.selected_sidebar_index == 0 { self.sidebar_row_count() - 1 } else { self.vault.selected_sidebar_index - 1 };
        self.sync_selected_note_from_sidebar();
        self.update_content_items();
        self.update_outline();
    }

    pub fn goto_first_sidebar_item(&mut self) {
        if self.vault.sidebar_items.is_empty() {
            return;
        }
        self.vault.selected_sidebar_index = 0;
        self.sync_selected_note_from_sidebar();
        self.update_content_items();
        self.update_outline();
    }

    pub fn goto_last_sidebar_item(&mut self) {
        if self.vault.sidebar_items.is_empty() {
            return;
        }
        self.vault.selected_sidebar_index = self.sidebar_row_count() - 1;
        self.sync_selected_note_from_sidebar();
        self.update_content_items();
        self.update_outline();
    }

    pub fn handle_sidebar_enter(&mut self) {
        let item_info = self.vault.sidebar_items.get(self.vault.selected_sidebar_index).map(|item| match &item.kind {
            SidebarItemKind::Folder(folder) => (true, folder.path.clone(), None),
            SidebarItemKind::Note { note_id } => (false, PathBuf::new(), self.note_index_for_id(*note_id)),
        });
        if let Some((is_folder, path, note_index)) = item_info {
            if is_folder {
                self.toggle_folder(path);
            } else if let Some(note_index) = note_index {
                if self.navigate_to_note(note_index) {
                    self.state.focus = Focus::Content;
                }
            }
        }
    }

    pub fn toggle_folder(&mut self, path: PathBuf) {
        let new_state = !self.vault.folder_states.get(&path).copied().unwrap_or(false);
        self.vault.folder_states.insert(path.clone(), new_state);
        Self::update_folder_in_tree(&mut self.vault.file_tree, &path, new_state);
        self.rebuild_sidebar_items();
        if self.vault.selected_sidebar_index >= self.vault.sidebar_items.len() {
            self.vault.selected_sidebar_index = self.vault.sidebar_items.len().saturating_sub(1);
        }
        self.sync_selected_note_from_sidebar();
    }
    pub(super) fn update_folder_in_tree(items: &mut [FileTreeItem], target_path: &PathBuf, new_state: bool) {
        for item in items {
            if let FileTreeItem::Folder(folder) = item {
                if &folder.path == target_path {
                    folder.expanded = new_state;
                    return;
                }
                Self::update_folder_in_tree(&mut folder.children, target_path, new_state);
            }
        }
    }

    pub fn toggle_focus(&mut self, backwards: bool) {
        // The outline pane is not there while a PDF or table viewer has taken it over: focus cycles sidebar <-> content.
        let outline = !self.outline_taken_over();
        let last = if outline { Focus::Outline } else { Focus::Content };
        // A held key walks to the leftmost/rightmost pane and stops there; a fresh press still wraps.
        if self.state.key_is_repeat && ((self.state.focus == Focus::Sidebar && backwards) || (self.state.focus == last && !backwards)) {
            return;
        }
        self.state.toolbar.keyboard_focus = None;
        self.state.focus = match self.state.focus {
            Focus::Sidebar => {
                if backwards {
                    last
                } else {
                    Focus::Content
                }
            }
            Focus::Content => {
                if backwards {
                    Focus::Sidebar
                } else if outline {
                    Focus::Outline
                } else {
                    Focus::Sidebar
                }
            }
            Focus::Outline => {
                if backwards {
                    Focus::Content
                } else {
                    Focus::Sidebar
                }
            }
        };
    }

    /// Move focus off the outline pane while it is hidden by a viewer that took it over (called each frame and
    /// whenever the open document changes).
    pub fn normalize_focus_for_takeover(&mut self) {
        if self.state.focus == Focus::Outline && self.outline_taken_over() {
            self.state.focus = Focus::Content;
        }
    }

    /// Collapse the sidebar to its rail, or expand it again. The choice is mirrored into
    /// `general.sidebar_collapsed` (persisted) and the toolbar state.
    pub fn toggle_sidebar_collapsed(&mut self) {
        self.state.sidebar_collapsed = !self.state.sidebar_collapsed;
        self.state.toolbar.sidebar_collapsed = self.state.sidebar_collapsed;
        self.state.config.general.sidebar_collapsed = self.state.sidebar_collapsed;
        self.close_dir_dropdown();
        if let Err(error) = self.state.config.save_to_dir(&self.dependencies.config_dir) {
            self.show_error_toast(format!("Could not save the sidebar setting: {error}"));
        }
    }

    pub fn toggle_outline_collapsed(&mut self) {
        self.state.outline_collapsed = !self.state.outline_collapsed;
    }

    pub fn is_sidebar_minimized(&self) -> bool {
        self.state.sidebar_collapsed || Config::panel_width_is_minimized(self.state.config.sidebar_width_percent)
    }

    pub fn is_outline_minimized(&self) -> bool {
        self.state.outline_collapsed || Config::panel_width_is_minimized(self.state.config.outline_width_percent)
    }

    pub fn resize_focused_panel(&mut self, delta: i64) {
        if self.state.zen_mode {
            self.state.status_message = Some("Panel resizing is unavailable in zen mode".to_string());
            return;
        }
        let (panel_name, collapsed, current_width) = match self.state.focus {
            Focus::Sidebar => ("Sidebar", self.state.sidebar_collapsed, self.state.config.sidebar_width_percent),
            Focus::Outline => (if self.design_view_active() { "Documentation" } else { "Outline" }, self.state.outline_collapsed, self.state.config.outline_width_percent),
            Focus::Content => {
                self.state.status_message = Some("Focus the sidebar or outline to resize".to_string());
                return;
            }
        };
        if collapsed {
            self.state.status_message = Some(format!("{} is collapsed", panel_name));
            return;
        }
        let effective_width = i64::from(Config::effective_panel_width_percent(current_width));
        let resized_width = Config::resized_panel_width_percent(current_width, delta);
        if resized_width == effective_width {
            let boundary = if delta < 0 { "minimum" } else { "maximum" };
            self.state.status_message = Some(format!("{} width is already at the {} ({}%)", panel_name, boundary, effective_width));
            return;
        }
        match self.state.focus {
            Focus::Sidebar => self.state.config.sidebar_width_percent = resized_width,
            Focus::Outline => self.state.config.outline_width_percent = resized_width,
            Focus::Content => unreachable!(),
        }
        let minimized = if Config::panel_width_is_minimized(resized_width) { " (minimized)" } else { "" };
        self.state.status_message = Some(format!("{} width: {}%{}", panel_name, resized_width, minimized));
        if let Err(error) = self.state.config.save_to_dir(&self.dependencies.config_dir) {
            self.show_error_toast(format!("Could not save panel width: {}", error));
        }
    }

    pub fn toggle_zen_mode(&mut self) {
        self.state.zen_mode = !self.state.zen_mode;
        if self.state.zen_mode {
            self.state.focus = Focus::Content;
        }
    }

    pub fn toggle_frontmatter_hidden(&mut self) {
        self.document.frontmatter_hidden = !self.document.frontmatter_hidden;
        self.update_content_items();
    }

    pub fn update_filtered_indices(&mut self) {
        if self.search.search_query.is_empty() {
            self.search.search_matched_notes.clear();
            self.search.filtered_indices.clear();
            return;
        }
        let query = self.search.search_query.to_lowercase();
        self.search.search_matched_notes = self.vault.notes.iter().enumerate().filter(|(_, note)| note.title.to_lowercase().contains(&query)).map(|(i, _)| i).collect();
        for &note_index in &self.search.search_matched_notes {
            if let Some(note) = self.vault.notes.get(note_index) {
                if let Some(ref file_path) = note.file_path {
                    let notes_root = self.state.config.notes_path();
                    let mut current = file_path.parent();
                    while let Some(parent) = current {
                        if parent == notes_root {
                            break;
                        }
                        self.vault.folder_states.insert(parent.to_path_buf(), true);
                        current = parent.parent();
                    }
                }
            }
        }
        Self::update_tree_expanded_states(&mut self.vault.file_tree, &self.vault.folder_states);
        self.rebuild_sidebar_items();
        self.search.filtered_indices =
            self.vault.sidebar_items.iter().enumerate().filter(|(_, item)| if let SidebarItemKind::Note { note_id } = &item.kind { self.note_index_for_id(*note_id).is_some_and(|index| self.search.search_matched_notes.contains(&index)) } else { false }).map(|(i, _)| i).collect();
        if !self.search.filtered_indices.is_empty() {
            self.vault.selected_sidebar_index = self.search.filtered_indices[0];
            self.sync_selected_note_from_sidebar();
            self.update_content_items();
            self.update_outline();
        }
    }
    pub(super) fn update_tree_expanded_states(items: &mut [FileTreeItem], folder_states: &HashMap<PathBuf, bool>) {
        for item in items {
            if let FileTreeItem::Folder(folder) = item {
                if let Some(&state) = folder_states.get(&folder.path) {
                    folder.expanded = state;
                }
                Self::update_tree_expanded_states(&mut folder.children, folder_states);
            }
        }
    }

    pub fn activate_sidebar_search(&mut self) {
        self.search.pre_search_folder_states = Some(self.vault.folder_states.clone());
        self.search.pre_search_sidebar_index = Some(self.vault.selected_sidebar_index);
        self.search.search_active = true;
        self.search.search_query.clear();
    }

    pub fn clear_search(&mut self) {
        self.search.search_active = false;
        self.search.search_query.clear();
        self.search.filtered_indices.clear();
        self.search.search_matched_notes.clear();
        if let Some(saved_states) = self.search.pre_search_folder_states.take() {
            self.vault.folder_states = saved_states;
            Self::update_tree_expanded_states(&mut self.vault.file_tree, &self.vault.folder_states);
            self.rebuild_sidebar_items();
        }
        if let Some(saved_index) = self.search.pre_search_sidebar_index.take() {
            self.vault.selected_sidebar_index = saved_index.min(self.vault.sidebar_items.len().saturating_sub(1));
        }
    }

    pub fn start_buffer_search(&mut self) {
        self.start_buffer_search_with_direction(SearchDirection::Forward);
    }

    pub fn start_buffer_search_backward(&mut self) {
        self.start_buffer_search_with_direction(SearchDirection::Backward);
    }

    pub fn start_buffer_search_with_direction(&mut self, direction: SearchDirection) {
        self.search.buffer_search.active = true;
        self.search.buffer_search.query.clear();
        self.search.buffer_search.matches.clear();
        self.search.buffer_search.current_match_index = 0;
        self.search.buffer_search.direction = direction;
    }

    pub fn end_buffer_search(&mut self) {
        self.search.buffer_search.clear();
    }

    pub fn perform_buffer_search(&mut self) {
        self.search.buffer_search.matches.clear();
        self.search.buffer_search.current_match_index = 0;
        if self.search.buffer_search.query.is_empty() {
            return;
        }
        let query = if self.search.buffer_search.case_sensitive { self.search.buffer_search.query.clone() } else { self.search.buffer_search.query.to_lowercase() };
        let matches = if self.editor.mode == Mode::Normal && self.active_document_kind() == Some(crate::vault::VaultFileKind::Sheet) {
            self.sheet_search(&query, self.search.buffer_search.case_sensitive)
        } else if self.editor.mode == Mode::Edit {
            let snapshot = self.editor.snapshot();
            find_buffer_matches(snapshot.iter_lines(), &query, self.search.buffer_search.case_sensitive)
        } else if let Some(body) = self.current_body() {
            find_buffer_matches(body.lines(), &query, self.search.buffer_search.case_sensitive)
        } else {
            return;
        };
        self.search.buffer_search.matches = matches;
    }

    pub fn scroll_to_current_match(&mut self) {
        if self.editor.mode == Mode::Normal && self.active_document_kind() == Some(crate::vault::VaultFileKind::Sheet) {
            self.sheet_show_match();
            return;
        }
        if let Some(m) = self.search.buffer_search.current_match() {
            let target_row = m.row;
            if self.editor.mode == Mode::Edit {
                let start_col = m.start_col;
                self.editor.set_cursor(target_row, start_col);
                self.editor.center_cursor();
                self.editor.editor_scroll_top = self.editor.scroll_offset();
            } else {
                for (idx, source_line) in self.document.content_items.iter().map(ContentItem::source_line).enumerate() {
                    if source_line >= target_row {
                        self.document.content_cursor = idx;
                        let content_height = self.state.content_area.height.saturating_sub(2) as usize;
                        let half_height = content_height / 2;
                        if idx > half_height {
                            self.document.content_scroll_offset = idx - half_height;
                        } else {
                            self.document.content_scroll_offset = 0;
                        }
                        break;
                    }
                }
            }
        }
    }

    pub fn buffer_search_next(&mut self) {
        self.search.buffer_search.next_match();
        self.scroll_to_current_match();
    }

    pub fn buffer_search_prev(&mut self) {
        self.search.buffer_search.prev_match();
        self.scroll_to_current_match();
    }

    pub fn get_visible_sidebar_indices(&self) -> Vec<usize> {
        if self.search.search_active && !self.search.search_query.is_empty() {
            self.search.filtered_indices.clone()
        } else {
            (0..self.vault.sidebar_items.len()).collect()
        }
    }

    pub fn next_outline(&mut self) {
        if self.annotation_list_shown() {
            self.annotation_list_move(1);
            return;
        }
        if self.document.outline.is_empty() {
            return;
        }
        let i = match self.document.outline_state.selected() {
            Some(i) => (i + 1) % self.document.outline.len(),
            None => 0,
        };
        self.document.outline_state.select(Some(i));
    }

    pub fn previous_outline(&mut self) {
        if self.annotation_list_shown() {
            self.annotation_list_move(-1);
            return;
        }
        if self.document.outline.is_empty() {
            return;
        }
        let i = match self.document.outline_state.selected() {
            Some(i) => {
                if i == 0 {
                    self.document.outline.len() - 1
                } else {
                    i - 1
                }
            }
            None => 0,
        };
        self.document.outline_state.select(Some(i));
    }

    pub fn goto_first_outline(&mut self) {
        if self.annotation_list_shown() {
            self.document.annotations.list_state.select(Some(0));
            return;
        }
        if !self.document.outline.is_empty() {
            self.document.outline_state.select(Some(0));
        }
    }

    pub fn goto_last_outline(&mut self) {
        if self.annotation_list_shown() {
            let len = self.annotation_entries().len();
            self.document.annotations.list_state.select(Some(len.saturating_sub(1)));
            return;
        }
        if !self.document.outline.is_empty() {
            self.document.outline_state.select(Some(self.document.outline.len() - 1));
        }
    }

    pub fn jump_to_outline(&mut self) {
        if self.annotation_list_shown() {
            if let Some(index) = self.document.annotations.list_state.selected() {
                self.jump_to_annotation(index);
            }
            return;
        }
        if self.active_document_kind() == Some(crate::vault::VaultFileKind::Sheet) {
            if let Some(selected) = self.document.outline_state.selected() {
                self.sheet_select(selected);
                self.state.focus = Focus::Content;
            }
            return;
        }
        if let Some(selected) = self.document.outline_state.selected() {
            if let Some(outline_item) = self.document.outline.get(selected) {
                let target_line = outline_item.line;
                if target_line < self.document.content_items.len() {
                    self.unfold_heading_at(target_line);
                    self.document.content_cursor = target_line;
                }
                self.state.focus = Focus::Content;
            }
        }
    }

    pub fn current_note(&self) -> Option<&Note> {
        self.vault.notes.get(self.vault.selected_note)
    }

    /// Show a transient toast notification, replacing any current one.
    pub fn show_toast(&mut self, message: impl Into<String>, kind: ToastKind) {
        self.state.toast = Some(Toast { message: message.into(), kind, shown_at: self.dependencies.clock.now() });
    }

    /// Surface a recoverable error to the user as a toast. Use this instead of
    /// printing — stdout/stderr writes corrupt the alternate-screen TUI.
    pub fn show_error_toast(&mut self, message: impl Into<String>) {
        self.show_toast(message, ToastKind::Error);
    }

    /// Drop the active toast once it has outlived its TTL. Returns `true` when
    /// the screen needs a redraw because a toast was just dismissed.
    pub fn tick_toast(&mut self) -> bool {
        let now = self.dependencies.clock.now();
        if self.state.toast.as_ref().is_some_and(|t| t.is_expired_at(now)) {
            self.state.toast = None;
            true
        } else {
            false
        }
    }

    pub fn save_last_opened_note_to_cache(&self) {
        self.tabs_write();
        if let Some(note) = self.current_note() {
            if let Some(ref path) = note.file_path {
                save_last_opened_note(&self.dependencies.cache_dir, path);
            }
        }
    }
}
fn find_buffer_matches<'a>(lines: impl Iterator<Item = &'a str>, query: &str, case_sensitive: bool) -> Vec<BufferSearchMatch> {
    let query_len = query.chars().count();
    if query_len == 0 {
        return Vec::new();
    }
    let mut matches = Vec::new();
    for (row, line) in lines.enumerate() {
        let folded;
        let search_line = if case_sensitive {
            line
        } else {
            folded = line.to_lowercase();
            &folded
        };
        for (col, (byte_start, _)) in search_line.char_indices().enumerate() {
            if search_line[byte_start..].starts_with(query) {
                matches.push(BufferSearchMatch { row, start_col: col, end_col: col + query_len });
            }
        }
    }
    matches
}
