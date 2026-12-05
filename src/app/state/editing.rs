use super::*;

impl App {
    pub(super) fn content_cursor_for_source_line(&self, source_line: usize) -> usize {
        let mut best_idx = 0;
        for (idx, line) in self.document.content_items.iter().map(ContentItem::source_line).enumerate() {
            if line <= source_line {
                best_idx = idx;
            } else {
                break;
            }
        }
        best_idx
    }

    /// Replace the editor session with a fresh buffer of `lines`, configured from the config and theme
    /// (wrap, tabs, padding, line numbers, link and Markdown colours) with Vim/Helix state reset.
    pub(crate) fn install_editor(&mut self, lines: Vec<String>) {
        self.editor.replace(Editor::new_with_clipboard(lines, Arc::clone(&self.dependencies.clipboard)));
        self.editor.set_line_wrap(self.state.config.editor.line_wrap);
        self.editor.set_tab_width(self.state.config.editor.tab_width);
        self.editor.set_padding(self.state.config.editor.left_padding, self.state.config.editor.right_padding);
        self.editor.set_line_number_mode(self.state.config.editor.line_numbers);
        self.editor.set_scrolloff(self.state.config.editor.scrolloff as usize);
        self.editor.vim.mode = VimMode::Normal;
        self.editor.vim.reset_pending();
        self.editor.vim.command_buffer.clear();
        self.editor.helix.reset_transient();
        self.editor.helix.jump_list.clear();
        self.editor.helix.jump_index = 0;
        self.editor.set_wiki_link_styles(ratatui::style::Style::default().fg(self.state.theme.info), ratatui::style::Style::default().fg(self.state.theme.error));
        self.editor.set_markdown_colors(crate::editor::MarkdownColors {
            headings: [self.state.theme.editor.heading1, self.state.theme.editor.heading2, self.state.theme.editor.heading3, self.state.theme.editor.heading4, self.state.theme.editor.heading5, self.state.theme.editor.heading6],
            code: self.state.theme.editor.code,
            link: self.state.theme.editor.link,
            blockquote: self.state.theme.editor.blockquote,
            list_marker: self.state.theme.editor.list_marker,
            bold: Some(self.state.theme.editor.bold),
            italic: Some(self.state.theme.editor.italic),
        });
        self.editor.set_frontmatter_color(self.state.theme.content.frontmatter);
        self.editor.set_annotation_colors(crate::editor::AnnotationColors::from_theme(&self.state.theme));
    }

    /// The outline of the text in the editor: its level 1 to 3 headings.
    pub(crate) fn rebuild_editor_outline(&mut self) {
        self.document.outline.clear();
        for source_line in 0..self.editor.line_count() {
            let Some(line) = self.editor.line(source_line) else {
                continue;
            };
            let Some(heading) = crate::core::markdown::heading(line).filter(|heading| heading.level <= 3 && line[heading.level..].starts_with(' ')) else {
                continue;
            };
            self.document.outline.push(OutlineItem { level: heading.level as u8, source_line: source_line as u32, line: source_line });
        }
        if !self.document.outline.is_empty() {
            self.document.outline_state.select(Some(0));
        }
    }

    pub fn enter_edit_mode(&mut self) {
        if self.refuse_if_read_only() {
            return;
        }
        if self.design_view_active() {
            self.design_enter_documentation_edit();
            return;
        }
        if let Some(ref worker) = self.workers.highlight {
            worker.cancel();
        }
        self.editor.highlight_pending = false;
        self.editor.highlight_requested_rows = None;
        let content_start_line = self.current_note().map_or(0, |note| note.content_start_line);
        if let Some(document) = self.document.active_document.take() {
            self.editor.edit_preview_position = Some((self.document.content_cursor, self.document.content_items.len()));
            let target_row = self.document.content_items.get(self.document.content_cursor).map(ContentItem::source_line).unwrap_or(0).min(document.line_count().saturating_sub(1));
            let lines: Vec<String> = (0..document.line_count()).filter_map(|line| document.line(line).map(str::to_owned)).collect();
            let line_count = lines.len();
            self.document.content_items.clear();
            self.document.content_items.shrink_to_fit();
            self.document.document_tables.clear();
            self.document.document_tables.shrink_to_fit();
            self.document.document_links.clear();
            self.document.document_links.shrink_to_fit();
            self.document.document_link_ranges.clear();
            self.document.document_link_ranges.shrink_to_fit();
            self.document.content_render_scratch = ContentRenderScratch::default();
            self.document.outline.clear();
            self.document.outline.shrink_to_fit();
            self.state.content_item_rects.clear();
            self.state.inline_image_rects.clear();
            self.evict_document_services();
            drop(document);
            self.install_editor(lines);
            self.editor.set_cursor(target_row, 0);
            if self.state.config.editor.mode == EditingMode::Helix {
                self.editor.helix_begin();
            }
            self.editor.set_cursor_shape(if self.state.config.editor.mode == EditingMode::Standard { CursorShape::Bar } else { CursorShape::Block });
            self.rebuild_editor_outline();
            let view_height = self.editor.editor_view_height.max(10);
            let editor_scroll = if self.document.frontmatter_hidden && content_start_line > 0 && self.document.content_scroll_offset <= 1 {
                if target_row < view_height {
                    0
                } else {
                    target_row.saturating_sub(view_height / 2)
                }
            } else {
                let preview_scroll_top = self.document.content_scroll_offset.saturating_sub(1);
                let cursor_offset_from_top = self.document.content_cursor.saturating_sub(preview_scroll_top);
                target_row.saturating_sub(cursor_offset_from_top)
            };
            self.editor.set_scroll_offset(editor_scroll.min(line_count.saturating_sub(1)));
            self.editor.editor_scroll_top = self.editor.scroll_offset();
            self.update_editor_block();
            self.editor.mode = Mode::Edit;
            self.state.focus = Focus::Content;
            self.request_highlight_update();
            self.request_memory_reclaim();
        }
    }

    pub fn update_editor_highlights(&mut self) {
        self.request_highlight_update();
    }

    pub fn update_editor_highlights_incremental(&mut self) {
        self.request_highlight_update();
    }

    /// The per-frame editor scroll: the wheel total queued since the last frame moves the viewport (the same
    /// `row_viewport::apply_wheel` the rendered note uses) and the cursor is pulled inside it; then keyboard cursor
    /// moves scroll the minimum to keep the cursor in view.
    ///
    /// Live (WYSIWYG) mode is the exception: a rendered block reflows to its source height when the cursor
    /// enters it, so pulling the cursor along would shift the content under the wheel. There the wheel moves
    /// only the viewport (tracking it 1:1) and the viewport follows the cursor again once the cursor or the
    /// text changes.
    pub fn update_editor_scroll(&mut self, view_height: usize) {
        self.editor.editor_view_height = view_height;
        if let Some(delta) = self.editor.wheel.take() {
            self.editor.scroll_rows(delta);
            if self.editor.live_rows().is_some() {
                self.editor.live_scroll_detached = Some((self.editor.cursor(), self.editor.revision()));
            } else {
                self.pull_editor_cursor_into_view();
            }
        }
        if !self.editor_scroll_detached() {
            self.editor.update_scroll(view_height);
        }
        self.editor.editor_scroll_top = self.editor.scroll_offset();
        let rows = self.highlight_row_window();
        if self.editor.mode == Mode::Edit && self.editor.highlight_requested_rows != Some((rows.start, rows.end)) {
            self.request_highlight_update();
        }
    }

    /// The live editor's viewport was moved by the wheel and the cursor has not moved since (so the viewport
    /// must not snap back to it). Clears the state once the cursor or the text changed.
    pub fn editor_scroll_detached(&mut self) -> bool {
        let current = (self.editor.cursor(), self.editor.revision());
        let detached = self.editor.live_scroll_detached == Some(current) && self.editor.live_rows().is_some();
        if !detached {
            self.editor.live_scroll_detached = None;
        }
        detached
    }

    /// Move the cursor to the nearest visible row after the viewport moved without it (wheel, `zj`/`zk`).
    pub fn pull_editor_cursor_into_view(&mut self) {
        let Some((row, col)) = self.editor.cursor_pulled_into_view() else { return };
        if self.state.config.editor.mode == EditingMode::Helix {
            let head = self.editor.helix_offset(Position::new(row, col));
            let selection = match self.editor.helix_primary() {
                Some(primary) if self.editor.helix.mode == crate::helix::HelixMode::Select => crate::editor::HelixSelection { anchor: primary.anchor, head },
                _ => crate::editor::HelixSelection::caret(head),
            };
            self.editor.helix_set_selections(vec![selection], 0);
            return;
        }
        self.editor.set_cursor_no_scroll(row, col);
    }

    fn editor_panel_block(&self, accent: Color, title: String) -> Block<'static> {
        PanelFrame { style: self.state.config.style, theme: &self.state.theme, title, focused: true, accent, surface: panel_surface(&self.state.config, &self.state.theme, SurfaceKind::Content) }.block()
    }

    pub fn update_editor_block(&mut self) {
        self.update_editor_block_for_mode();
        if self.design_view_active() {
            let block = self.documentation_block();
            self.editor.set_block(block);
        }
    }

    fn update_editor_block_for_mode(&mut self) {
        // Editing keeps the preview's look: same plain-text colour and the same panel background.
        let mut text_style = Style::default().fg(self.state.theme.content.text);
        if let Some(bg) = panel_surface(&self.state.config, &self.state.theme, SurfaceKind::Content) {
            text_style = text_style.bg(bg);
        }
        self.editor.set_text_style(text_style);
        let theme = &self.state.theme;
        self.editor.set_line_highlight(Some(crate::editor::LineHighlight { active: theme.editor.active_line_bg, hover: theme.editor.hover_line_bg, base: text_style.bg.unwrap_or(theme.background) }));
        if self.state.config.editor.mode == EditingMode::Standard {
            self.editor.block_accent = self.state.theme.success;
            if self.state.zen_mode {
                self.editor.set_block(Block::default());
            } else {
                let toggle_key = self.state.keymap.binding_label(AppCommand::ToggleEditorMode);
                let block = self.editor_panel_block(self.state.theme.success, format!(" STANDARD | Ctrl+S Save · Esc Preview · Ctrl+F Find · {toggle_key} Modes · F1 Help "));
                self.editor.set_block(block);
            }
            self.editor.set_selection_style(Style::default().fg(self.state.theme.foreground).bg(self.state.theme.selection));
            self.editor.set_cursor_line_style(Style::default());
            return;
        }
        if self.state.config.editor.mode == EditingMode::Helix {
            let label = self.editor.helix.mode.label();
            let color = match self.editor.helix.mode {
                crate::helix::HelixMode::Insert => self.state.theme.success,
                crate::helix::HelixMode::Select => self.state.theme.secondary,
                crate::helix::HelixMode::Normal => self.state.theme.primary,
                _ => self.state.theme.info,
            };
            self.editor.block_accent = color;
            if self.state.zen_mode {
                self.editor.set_block(Block::default());
            } else {
                let block = self.editor_panel_block(color, format!(" HELIX {label} | :w Save · :q Preview · F1 Help "));
                self.editor.set_block(block);
            }
            self.editor.set_selection_style(Style::default().fg(self.state.theme.foreground).bg(self.state.theme.selection));
            self.editor.set_cursor_line_style(Style::default());
            return;
        }
        let is_command_mode = self.editor.vim.mode.is_command();
        let mode_str = if is_command_mode {
            "COMMAND"
        } else if let Some(ref block_state) = self.editor.block_insert_state {
            match block_state.mode {
                BlockInsertMode::Insert => "V-BLK INSERT",
                BlockInsertMode::Append => "V-BLK APPEND",
            }
        } else {
            self.editor.vim.mode.display_name()
        };
        let pending_str = match (&self.editor.pending_delete, self.editor.pending_operator) {
            (Some(_), _) => " [DEL]",
            (None, Some('d')) => " d-",
            _ => "",
        };
        let color = if is_command_mode {
            self.state.theme.info
        } else if self.editor.block_insert_state.is_some() {
            self.state.theme.secondary // Use secondary color for block insert mode
        } else {
            match (&self.editor.pending_delete, self.editor.vim.mode) {
                (Some(_), _) => self.state.theme.error,
                (None, VimMode::Normal) if self.editor.pending_operator.is_some() => self.state.theme.warning,
                (None, VimMode::Normal) => self.state.theme.primary,
                (None, VimMode::Insert) => self.state.theme.success,
                (None, VimMode::Replace) => self.state.theme.warning,
                (None, VimMode::Visual | VimMode::VisualLine | VimMode::VisualBlock) => self.state.theme.secondary,
                (None, _) => self.state.theme.info,
            }
        };
        let hint = if is_command_mode {
            "Enter: Execute, Esc: Cancel"
        } else if self.editor.block_insert_state.is_some() {
            "Type text, Esc: Apply to all lines"
        } else {
            match (&self.editor.pending_delete, self.editor.vim.mode) {
                (Some(_), _) => "d: Confirm, Esc: Cancel",
                (None, VimMode::Visual | VimMode::VisualLine | VimMode::VisualBlock) => "y: Yank, d: Delete, Esc: Cancel",
                (None, _) if self.editor.pending_operator == Some('d') => "d: Line, w: Word→, b: Word←",
                _ => "Ctrl+S: Save, Esc: Exit",
            }
        };
        self.editor.block_accent = color;
        if self.state.zen_mode {
            self.editor.set_block(Block::default());
        } else {
            let block = self.editor_panel_block(color, format!(" {}{} | {} ", mode_str, pending_str, hint));
            self.editor.set_block(block);
        }
        self.editor.set_selection_style(Style::default().fg(self.state.theme.foreground).bg(self.state.theme.selection));
        self.editor.set_cursor_line_style(Style::default());
    }

    pub fn save_edit_in_place(&mut self) -> bool {
        if self.design_view_active() {
            if !self.persist_design() {
                return false;
            }
            self.show_toast("Saved", ToastKind::Success);
            return true;
        }
        let content = self.editor.text();
        if !self.persist_active_body(content) {
            return false;
        }
        self.sort_tree();
        self.rebuild_sidebar_items();
        self.select_current_note_in_sidebar();
        self.show_toast("Saved", ToastKind::Success);
        true
    }

    pub fn save_edit(&mut self) -> bool {
        if self.design_view_active() {
            return self.design_leave_documentation_edit(true);
        }
        let (cursor_row, _) = self.editor.cursor();
        let editor_scroll = self.editor.scroll_offset();
        let cursor_offset_from_top = cursor_row.saturating_sub(editor_scroll);
        let content = self.editor.text();
        if !self.persist_active_body(content) {
            return false;
        }
        self.editor.helix_end();
        self.editor.helix.reset_transient();
        self.end_buffer_search();
        self.editor.vim.reset_pending();
        self.editor.vim.command_buffer.clear();
        self.editor.vim.mode = VimMode::Normal;
        self.editor.highlight_pending = false;
        self.editor.highlight_requested_rows = None;
        if let Some(ref worker) = self.workers.highlight {
            worker.cancel();
        }
        self.sort_tree();
        self.rebuild_sidebar_items();
        self.select_current_note_in_sidebar();
        self.editor.mode = Mode::Normal;
        self.editor.edit_preview_position = None;
        self.editor.replace(Editor::new_with_clipboard(vec![String::new()], Arc::clone(&self.dependencies.clipboard)));
        self.update_content_items();
        self.document.content_cursor = self.content_cursor_for_source_line(cursor_row);
        let preview_scroll = self.document.content_cursor.saturating_sub(cursor_offset_from_top);
        self.document.content_scroll_offset = preview_scroll + 1;
        self.request_memory_reclaim();
        true
    }

    pub fn cancel_edit(&mut self) {
        if self.design_view_active() {
            // The documentation is live (autosaved): leaving it keeps what was typed.
            self.design_leave_documentation_edit(true);
            return;
        }
        self.editor.helix_end();
        self.editor.helix.reset_transient();
        self.end_buffer_search();
        self.editor.vim.reset_pending();
        self.editor.vim.command_buffer.clear();
        self.editor.vim.mode = VimMode::Normal;
        self.editor.highlight_pending = false;
        self.editor.highlight_requested_rows = None;
        if let Some(ref worker) = self.workers.highlight {
            worker.cancel();
        }
        let (cursor_row, _) = self.editor.cursor();
        let editor_scroll = self.editor.scroll_offset();
        let cursor_offset_from_top = cursor_row.saturating_sub(editor_scroll);
        self.editor.mode = Mode::Normal;
        self.editor.edit_preview_position = None;
        self.editor.replace(Editor::new_with_clipboard(vec![String::new()], Arc::clone(&self.dependencies.clipboard)));
        if !self.load_selected_note_body() {
            return;
        }
        self.update_content_items();
        self.document.content_cursor = self.content_cursor_for_source_line(cursor_row);
        let preview_scroll = self.document.content_cursor.saturating_sub(cursor_offset_from_top);
        self.document.content_scroll_offset = preview_scroll + 1;
        self.request_memory_reclaim();
    }

    pub fn has_unsaved_changes(&self) -> bool {
        if self.design_view_active() {
            return false; // the documentation is live: leaving it saves it
        }
        if let Some(body) = self.current_note().and_then(|note| note.file_path.as_ref()).and_then(|path| std::fs::read_to_string(path).ok()) {
            let mut note_lines = body.lines();
            (0..self.editor.line_count()).any(|row| self.editor.line(row) != note_lines.next()) || note_lines.next().is_some()
        } else {
            false
        }
    }
}
