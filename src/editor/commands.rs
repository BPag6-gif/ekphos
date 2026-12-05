use super::*;

impl Editor {
    /// Indent every line touched by the current character selection. The
    /// selection remains active so repeated Tab presses keep shifting the same
    /// block, and the whole change is recorded as one undo step.
    pub fn indent_selected_lines(&mut self) -> bool {
        let Some((start, end)) = self.selection_range() else {
            return false;
        };
        if start == end {
            return false;
        }

        let cursor_before = self.cursor.pos();
        let anchor_before = if cursor_before == start { end } else { start };
        let end_row = if end.col == 0 && end.row > start.row { end.row - 1 } else { end.row };
        let mut operations = Vec::with_capacity(end_row - start.row + 1);

        for row in start.row..=end_row {
            self.buffer.insert_char(row, 0, '\t');
            self.update_row_highlights(row);
            operations.push(EditOperation::Insert { pos: Position::new(row, 0), text: "\t".to_string() });
        }

        self.reconcile_fold_anchors();
        let shift = |position: Position| {
            if (start.row..=end_row).contains(&position.row) {
                Position::new(position.row, position.col + 1)
            } else {
                position
            }
        };
        let cursor_after = shift(cursor_before);
        let anchor_after = shift(anchor_before);
        self.history.record_group(operations, cursor_before, cursor_after);
        self.cursor.restore_selection(anchor_after, cursor_after);
        self.ensure_cursor_visible();
        true
    }

    /// Outdent every line touched by the current character selection by one
    /// configured indentation level, preserving the selection and undoing the
    /// block as a single edit.
    pub fn outdent_selected_lines(&mut self) -> bool {
        let Some((start, end)) = self.selection_range() else {
            return false;
        };
        if start == end {
            return false;
        }

        let cursor_before = self.cursor.pos();
        let anchor_before = if cursor_before == start { end } else { start };
        let end_row = if end.col == 0 && end.row > start.row { end.row - 1 } else { end.row };
        let mut removed_by_row = vec![0; end_row - start.row + 1];
        let mut operations = Vec::with_capacity(removed_by_row.len());

        for row in start.row..=end_row {
            let Some(line) = self.buffer.line(row) else {
                continue;
            };
            let remove_len = if line.starts_with('\t') { 1 } else { line.chars().take(self.tab_width as usize).take_while(|character| *character == ' ').count() };
            if remove_len == 0 {
                continue;
            }
            let deleted_text = self.buffer.delete_range(row, 0, remove_len);
            removed_by_row[row - start.row] = remove_len;
            self.update_row_highlights(row);
            operations.push(EditOperation::Delete { start: Position::new(row, 0), end: Position::new(row, remove_len), deleted_text });
        }

        if !operations.is_empty() {
            self.reconcile_fold_anchors();
        }
        let shift = |position: Position| {
            let removed = position.row.checked_sub(start.row).and_then(|index| removed_by_row.get(index)).copied().unwrap_or(0);
            Position::new(position.row, position.col.saturating_sub(removed))
        };
        let cursor_after = shift(cursor_before);
        let anchor_after = shift(anchor_before);
        self.history.record_group(operations, cursor_before, cursor_after);
        self.cursor.restore_selection(anchor_after, cursor_after);
        self.ensure_cursor_visible();
        true
    }

    /// Indent the current Markdown list item as a whole, keeping the marker and
    /// body together. Returns `false` when the current line is not a list item.
    pub fn indent_current_list_item(&mut self) -> bool {
        if self.has_selection() {
            return false;
        }
        let cursor_before = self.cursor.pos();
        let Some(line) = self.buffer.line(cursor_before.row) else {
            return false;
        };
        if self.is_frontmatter_row(cursor_before.row) || self.is_fenced_code_row(cursor_before.row) || ListPrefix::detect(line).is_none() {
            return false;
        }

        self.buffer.insert_char(cursor_before.row, 0, '\t');
        self.reconcile_fold_anchors();
        self.update_row_highlights(cursor_before.row);
        let cursor_after = Position::new(cursor_before.row, cursor_before.col + 1);
        self.history.record(EditOperation::Insert { pos: Position::new(cursor_before.row, 0), text: "\t".to_string() }, cursor_before, cursor_after);
        self.cursor.move_to(cursor_after.row, cursor_after.col);
        self.ensure_cursor_visible();
        true
    }

    /// Outdent the current Markdown list item by one level. A leading tab is
    /// one level; space-indented items lose up to the configured tab width.
    pub fn outdent_current_list_item(&mut self) -> bool {
        if self.has_selection() {
            return false;
        }
        let cursor_before = self.cursor.pos();
        let Some(line) = self.buffer.line(cursor_before.row) else {
            return false;
        };
        if self.is_frontmatter_row(cursor_before.row) || self.is_fenced_code_row(cursor_before.row) || ListPrefix::detect(line).is_none() {
            return false;
        }

        let remove_len = if line.starts_with('\t') { 1 } else { line.chars().take(self.tab_width as usize).take_while(|character| *character == ' ').count() };
        if remove_len == 0 {
            return false;
        }

        let deleted_text = self.buffer.delete_range(cursor_before.row, 0, remove_len);
        self.reconcile_fold_anchors();
        self.update_row_highlights(cursor_before.row);
        let cursor_after = Position::new(cursor_before.row, cursor_before.col.saturating_sub(remove_len));
        self.history.record(EditOperation::Delete { start: Position::new(cursor_before.row, 0), end: Position::new(cursor_before.row, remove_len), deleted_text }, cursor_before, cursor_after);
        self.cursor.move_to(cursor_after.row, cursor_after.col);
        self.ensure_cursor_visible();
        true
    }

    /// Turn the current plain, unordered-list, or checklist line into a managed
    /// task. New checkboxes are unchecked; an existing checklist keeps its
    /// state. Existing managed tasks and non-text Markdown blocks are unchanged.
    pub fn insert_task_on_current_line(&mut self) -> bool {
        if self.has_selection() {
            return false;
        }
        let cursor_before = self.cursor.pos();
        let Some(line) = self.buffer.line(cursor_before.row) else {
            return false;
        };
        if self.is_frontmatter_row(cursor_before.row) || self.is_fenced_code_row(cursor_before.row) {
            return false;
        }
        let trimmed = line.trim_start();
        let indent_col = line.chars().count() - trimmed.chars().count();
        let (insert_col, text) = match ListPrefix::detect(line) {
            Some(ListPrefix::Checkbox { managed: true, .. }) | Some(ListPrefix::Ordered { .. }) => return false,
            Some(ListPrefix::Checkbox { managed: false, .. }) => {
                let prefix_end = indent_col + 5;
                if line.chars().count() == prefix_end {
                    (prefix_end, " #task ")
                } else {
                    (prefix_end + 1, "#task ")
                }
            }
            Some(ListPrefix::Unordered { .. }) => (indent_col + 2, "[ ] #task "),
            None if crate::core::markdown::heading(line).is_some() || trimmed.starts_with('>') || trimmed.starts_with('|') || trimmed.starts_with("<details") || trimmed.starts_with("<summary") || crate::core::markdown::is_display_math_delimiter(line) => {
                return false;
            }
            None => (indent_col, "- [ ] #task "),
        };
        self.buffer.insert_str(cursor_before.row, insert_col, text);
        self.update_row_highlights(cursor_before.row);
        let inserted_len = text.chars().count();
        let cursor_after = Position::new(cursor_before.row, if cursor_before.col >= insert_col { cursor_before.col + inserted_len } else { cursor_before.col });
        self.history.record(EditOperation::Insert { pos: Position::new(cursor_before.row, insert_col), text: text.to_string() }, cursor_before, cursor_after);
        self.cursor.move_to(cursor_after.row, cursor_after.col);
        self.reconcile_fold_anchors();
        self.ensure_cursor_visible();
        true
    }

    pub fn delete_current_line(&mut self) {
        let pos = self.cursor.pos();
        let row = pos.row;
        let line_count = self.buffer.line_count();
        let line_text = self.buffer.line(row).unwrap_or("").to_string();
        let deleted_text = format!("{}\n", line_text);
        self.clipboard = Some(deleted_text.clone());
        let _ = self.clipboard_port.set_text(&deleted_text);
        self.buffer.delete_line(row);
        if line_count > 1 {
            self.remap_folds_for_deleted_rows(row, 1);
        } else {
            self.reconcile_fold_anchors();
        }
        let cursor_after = Position { row: row.min(self.buffer.line_count().saturating_sub(1)), col: 0 };
        if line_count == 1 {
            self.history.record(EditOperation::Delete { start: Position { row: 0, col: 0 }, end: Position { row: 0, col: line_text.chars().count() }, deleted_text: line_text }, pos, cursor_after);
        } else {
            self.history.record(EditOperation::LineDelete { row, lines: vec![line_text] }, pos, cursor_after);
        }
        let new_row = if line_count == 1 {
            0
        } else if row >= self.buffer.line_count() {
            self.buffer.line_count().saturating_sub(1)
        } else {
            row
        };
        self.cursor.move_to(new_row, 0);
        self.cursor.cancel_selection();
        self.ensure_cursor_visible();
    }

    pub fn paste(&mut self) {
        let text = self.clipboard.clone().or_else(|| self.clipboard_port.get_text().ok().flatten());
        if let Some(text) = text {
            self.insert_str(&text);
        }
    }

    /// Paste after cursor (vim 'p' command)
    /// For line-wise content: paste below current line
    /// For character-wise content: paste after cursor
    pub fn paste_after(&mut self) {
        let (text, linewise) = if let Some(text) = self.clipboard.clone() {
            (text, self.clipboard_linewise)
        } else if let Some(text) = self.clipboard_port.get_text().ok().flatten() {
            let linewise = text.ends_with('\n');
            (text, linewise)
        } else {
            return;
        };
        if linewise {
            let (row, col) = self.cursor();
            let cursor_before = Position { row, col };
            let new_row = row + 1;
            let text_to_insert = text.trim_end_matches('\n');
            let lines: Vec<String> = text_to_insert.split('\n').map(|s| s.to_string()).collect();
            for (i, line) in lines.iter().enumerate() {
                self.buffer.insert_line(new_row + i, line.clone());
            }
            self.remap_folds_for_inserted_rows(new_row, lines.len());
            self.cursor.move_to(new_row, 0);
            self.history.record(EditOperation::LineInsert { row: new_row, lines }, cursor_before, Position { row: new_row, col: 0 });
        } else {
            let (row, col) = self.cursor();
            let line_len = self.buffer.line(row).map(|l| l.chars().count()).unwrap_or(0);
            let new_col = (col + 1).min(line_len);
            self.cursor.move_to(row, new_col);
            self.insert_str(&text);
        }
        self.ensure_cursor_visible();
    }

    /// Paste before cursor (vim 'P' command)
    /// For line-wise content: paste above current line
    /// For character-wise content: paste before cursor
    pub fn paste_before(&mut self) {
        let (text, linewise) = if let Some(text) = self.clipboard.clone() {
            (text, self.clipboard_linewise)
        } else if let Some(text) = self.clipboard_port.get_text().ok().flatten() {
            let linewise = text.ends_with('\n');
            (text, linewise)
        } else {
            return;
        };
        if linewise {
            let (row, col) = self.cursor();
            let cursor_before = Position { row, col };
            let text_to_insert = text.trim_end_matches('\n');
            let lines: Vec<String> = text_to_insert.split('\n').map(|s| s.to_string()).collect();
            for (i, line) in lines.iter().enumerate() {
                self.buffer.insert_line(row + i, line.clone());
            }
            self.remap_folds_for_inserted_rows(row, lines.len());
            self.cursor.move_to(row, 0);
            self.history.record(EditOperation::LineInsert { row, lines }, cursor_before, Position { row, col: 0 });
        } else {
            self.insert_str(&text);
        }
        self.ensure_cursor_visible();
    }
    pub fn insert_char(&mut self, c: char) {
        let cursor_before = self.cursor.pos();
        let deleted_selection = self.take_selection_operation();
        let pos = self.cursor.pos();
        self.buffer.insert_char(pos.row, pos.col, c);
        self.reconcile_fold_anchors();
        self.update_row_highlights(pos.row);
        let cursor_after = Position::new(pos.row, pos.col + 1);
        let insertion = EditOperation::Insert { pos, text: c.to_string() };
        if let Some(deletion) = deleted_selection {
            self.history.record_group(vec![deletion, insertion], cursor_before, cursor_after);
        } else {
            self.history.record(insertion, cursor_before, cursor_after);
        }
        self.cursor.move_to(cursor_after.row, cursor_after.col);
        self.ensure_cursor_visible();
    }

    /// Insert string at cursor, handling multi-line text and selection replacement
    pub fn insert_str(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        let cursor_before = self.cursor.pos();
        let deleted_selection = self.take_selection_operation();
        let pos = self.cursor.pos();
        let newline_count = s.bytes().filter(|byte| *byte == b'\n').count();
        if newline_count == 0 {
            self.buffer.insert_str(pos.row, pos.col, s);
            self.reconcile_fold_anchors();
            self.update_row_highlights(pos.row);
            self.cursor.move_to(pos.row, pos.col + s.chars().count());
        } else {
            let mut parts = s.split('\n');
            let first_part = parts.next().unwrap_or_default();
            if !first_part.is_empty() {
                self.buffer.insert_str(pos.row, pos.col, first_part);
            }
            let split_col = pos.col + first_part.chars().count();
            self.buffer.split_line(pos.row, split_col);
            let mut remaining = parts.peekable();
            let mut inserted_rows = 0;
            let mut last_part = "";
            while let Some(part) = remaining.next() {
                if remaining.peek().is_none() {
                    last_part = part;
                } else {
                    self.buffer.insert_line(pos.row + 1 + inserted_rows, part.to_string());
                    inserted_rows += 1;
                }
            }
            let last_idx = pos.row + newline_count;
            if !last_part.is_empty() {
                self.buffer.insert_str(last_idx, 0, last_part);
            }
            self.remap_folds_for_inserted_rows(pos.row + 1, newline_count);
            self.highlight_index.shift_rows_after(pos.row + 1, newline_count as isize);
            self.row_style_cache.borrow_mut().shift_rows_after(pos.row + 1, newline_count as isize);
            self.recalc_code_blocks_from(pos.row);
            self.cursor.move_to(last_idx, last_part.chars().count());
        }
        let insertion = EditOperation::Insert { pos, text: s.to_string() };
        if let Some(deletion) = deleted_selection {
            self.history.record_group(vec![deletion, insertion], cursor_before, self.cursor.pos());
        } else {
            self.history.record(insertion, cursor_before, self.cursor.pos());
        }
        self.ensure_cursor_visible();
    }

    pub fn insert_newline(&mut self) {
        let cursor_before = self.cursor.pos();
        let folded_content_end = (!self.has_selection() && self.is_heading_folded(cursor_before.row) && cursor_before.col == self.buffer.line_len(cursor_before.row)).then(|| {
            let row = self.heading_section_end(cursor_before.row).saturating_sub(1);
            Position::new(row, self.buffer.line_len(row))
        });
        if let Some(content_end) = folded_content_end {
            self.reveal_row(content_end.row);
            self.cursor.move_to(content_end.row, content_end.col);
        } else {
            self.unfold_heading(cursor_before.row);
        }
        let deleted_selection = self.take_selection_operation();
        let pos = self.cursor.pos();
        let list_prefix = self.buffer.line(pos.row).and_then(|line| {
            let prefix = ListPrefix::detect(line)?;
            let prefix_len = prefix.prefix_len(line);
            let line_char_count = line.chars().count();
            let is_empty_item = line_char_count <= prefix_len;
            Some((prefix, prefix_len, is_empty_item))
        });
        if let Some((_, prefix_len, true)) = &list_prefix {
            let deleted = self.buffer.delete_range(pos.row, 0, *prefix_len);
            self.reconcile_fold_anchors();
            self.update_row_highlights(pos.row);
            let mut operations = Vec::with_capacity(2);
            if let Some(deletion) = deleted_selection {
                operations.push(deletion);
            }
            operations.push(EditOperation::Delete { start: Position::new(pos.row, 0), end: Position::new(pos.row, *prefix_len), deleted_text: deleted });
            self.history.record_group(operations, cursor_before, Position::new(pos.row, 0));
            self.cursor.move_to(pos.row, 0);
            self.ensure_cursor_visible();
            return;
        }
        self.buffer.split_line(pos.row, pos.col);
        self.remap_folds_for_inserted_rows(pos.row + 1, 1);
        self.highlight_index.shift_rows_after(pos.row + 1, 1);
        self.row_style_cache.borrow_mut().shift_rows_after(pos.row + 1, 1);
        let mut operations = Vec::with_capacity(3);
        if let Some(deletion) = deleted_selection {
            operations.push(deletion);
        }
        operations.push(EditOperation::SplitLine { pos });
        if let Some((prefix, _, false)) = list_prefix {
            let next_prefix = prefix.next_prefix();
            let prefix_char_count = next_prefix.chars().count();
            self.buffer.insert_str(pos.row + 1, 0, &next_prefix);
            operations.push(EditOperation::Insert { pos: Position::new(pos.row + 1, 0), text: next_prefix });
            self.cursor.move_to(pos.row + 1, prefix_char_count);
        } else {
            self.cursor.move_to(pos.row + 1, 0);
        }
        self.reconcile_fold_anchors();
        self.history.record_group(operations, cursor_before, self.cursor.pos());
        self.update_row_highlights(pos.row);
        self.update_row_highlights(pos.row + 1);
        self.ensure_cursor_visible();
    }

    pub fn open_line_above(&mut self) {
        let pos = self.cursor.pos();
        let cursor_before = pos;
        let indent: String = self.buffer.line(pos.row).map(|line| line.chars().take_while(|c| c.is_whitespace()).collect()).unwrap_or_default();
        let indent_len = indent.chars().count();
        self.buffer.insert_line(pos.row, indent.clone());
        self.remap_folds_for_inserted_rows(pos.row, 1);
        self.highlight_index.shift_rows_after(pos.row, 1);
        self.row_style_cache.borrow_mut().shift_rows_after(pos.row, 1);
        self.update_row_highlights(pos.row);
        self.history.record(EditOperation::LineInsert { row: pos.row, lines: vec![indent] }, cursor_before, Position::new(pos.row, indent_len));
        self.cursor.move_to(pos.row, indent_len);
        self.ensure_cursor_visible();
    }

    pub fn delete_char(&mut self) {
        let pos = self.cursor.pos();
        let line_len = self.buffer.line_len(pos.row);
        if pos.col < line_len {
            if let Some(c) = self.buffer.delete_char(pos.row, pos.col) {
                self.reconcile_fold_anchors();
                self.update_row_highlights(pos.row);
                self.history.record(EditOperation::Delete { start: pos, end: Position::new(pos.row, pos.col + 1), deleted_text: c.to_string() }, pos, pos);
            }
        } else if pos.row + 1 < self.buffer.line_count() {
            self.buffer.join_with_previous(pos.row + 1);
            self.remap_folds_for_deleted_rows(pos.row + 1, 1);
            self.highlight_index.shift_rows_after(pos.row + 1, -1);
            self.row_style_cache.borrow_mut().shift_rows_after(pos.row + 1, -1);
            self.update_row_highlights(pos.row);
            self.history.record(EditOperation::JoinLine { row: pos.row + 1, col: line_len }, pos, pos);
        }
    }

    pub fn delete_newline(&mut self) {
        let pos = self.cursor.pos();
        if pos.col > 0 {
            let cursor_before = pos;
            self.cursor.move_to(pos.row, pos.col - 1);
            if let Some(c) = self.buffer.delete_char(pos.row, pos.col - 1) {
                self.reconcile_fold_anchors();
                self.update_row_highlights(pos.row);
                self.history.record(EditOperation::Delete { start: Position::new(pos.row, pos.col - 1), end: pos, deleted_text: c.to_string() }, cursor_before, self.cursor.pos());
            }
        } else if pos.row > 0 {
            let prev_len = self.buffer.line_len(pos.row - 1);
            let cursor_before = pos;
            self.buffer.join_with_previous(pos.row);
            self.remap_folds_for_deleted_rows(pos.row, 1);
            self.highlight_index.shift_rows_after(pos.row, -1);
            self.row_style_cache.borrow_mut().shift_rows_after(pos.row, -1);
            self.update_row_highlights(pos.row - 1);
            self.history.record(EditOperation::JoinLine { row: pos.row, col: prev_len }, cursor_before, Position::new(pos.row - 1, prev_len));
            self.cursor.move_to(pos.row - 1, prev_len);
        }
        self.ensure_cursor_visible();
    }

    /// Replace source lines `first..` with `lines` (the same number of lines) as one undoable edit, then put the
    /// cursor at `cursor` (clamped) with no selection. Used for edits made from outside the keyboard (highlights
    /// and comments). Returns false when nothing changed.
    pub fn replace_lines(&mut self, first: usize, lines: &[String], cursor: Position) -> bool {
        if lines.is_empty() || first + lines.len() > self.buffer.line_count() {
            return false;
        }
        let cursor_before = self.cursor.pos();
        let helix_before = self.helix_selections.clone();
        let mut operations = Vec::new();
        for (offset, text) in lines.iter().enumerate() {
            let row = first + offset;
            if self.buffer.line(row) == Some(text.as_str()) {
                continue;
            }
            let len = self.buffer.line_len(row);
            let deleted_text = self.buffer.delete_text_range(row, 0, row, len);
            self.buffer.insert_str(row, 0, text);
            self.update_row_highlights(row);
            operations.push(EditOperation::Delete { start: Position::new(row, 0), end: Position::new(row, len), deleted_text });
            operations.push(EditOperation::Insert { pos: Position::new(row, 0), text: text.clone() });
        }
        if operations.is_empty() {
            return false;
        }
        self.reconcile_fold_anchors();
        self.cursor.cancel_selection();
        self.inclusive_selection = false;
        self.pointer_selection = false;
        let row = cursor.row.min(self.buffer.line_count().saturating_sub(1));
        let cursor_after = Position::new(row, cursor.col.min(self.buffer.line_len(row)));
        self.cursor.move_to(cursor_after.row, cursor_after.col);
        if self.helix_active() {
            let caret = HelixSelection::caret(self.helix_offset(cursor_after));
            self.helix_set_selections(vec![caret], 0);
            self.history.record_helix_group(operations, cursor_before, cursor_after, helix_before, self.helix_selections.clone());
        } else {
            // Two operations (delete + insert) or more: always one group, never merged with typing.
            self.history.record_group(operations, cursor_before, cursor_after);
        }
        self.ensure_cursor_visible();
        true
    }

    pub fn undo(&mut self) -> bool {
        let mut history = std::mem::take(&mut self.history);
        let undone = if let Some(entry) = history.pop_undo() {
            for op in entry.operations.iter().rev() {
                self.apply_inverse_operation(op);
            }
            self.cursor.move_to(entry.cursor_before.row, entry.cursor_before.col);
            if self.helix_active() {
                let set = entry.helix_before.clone().unwrap_or_else(|| HelixSelectionSet { selections: vec![HelixSelection::caret(self.helix_offset(entry.cursor_before))], primary: 0 });
                self.helix_set_selections(set.selections, set.primary);
                self.highlight_index.clear();
                self.row_style_cache.borrow_mut().invalidate_all();
                self.recalc_code_blocks_from(0);
                self.update_line_number_width();
            }
            self.reveal_row(entry.cursor_before.row);
            self.cursor.cancel_selection();
            self.ensure_cursor_visible();
            true
        } else {
            false
        };
        self.history = history;
        undone
    }

    pub fn redo(&mut self) -> bool {
        let mut history = std::mem::take(&mut self.history);
        let redone = if let Some(entry) = history.pop_redo() {
            for op in &entry.operations {
                self.apply_operation(op);
            }
            self.cursor.move_to(entry.cursor_after.row, entry.cursor_after.col);
            if self.helix_active() {
                let set = entry.helix_after.clone().unwrap_or_else(|| HelixSelectionSet { selections: vec![HelixSelection::caret(self.helix_offset(entry.cursor_after))], primary: 0 });
                self.helix_set_selections(set.selections, set.primary);
                self.highlight_index.clear();
                self.row_style_cache.borrow_mut().invalidate_all();
                self.recalc_code_blocks_from(0);
                self.update_line_number_width();
            }
            self.reveal_row(entry.cursor_after.row);
            self.cursor.cancel_selection();
            self.ensure_cursor_visible();
            true
        } else {
            false
        };
        self.history = history;
        redone
    }
    fn apply_inverse_operation(&mut self, op: &EditOperation) {
        match op {
            EditOperation::Insert { pos, text } => {
                let end = history::calculate_end_position(*pos, text);
                self.buffer.discard_text_range(pos.row, pos.col, end.row, end.col);
                let removed_rows = end.row.saturating_sub(pos.row);
                if removed_rows > 0 {
                    self.remap_folds_for_deleted_rows(pos.row + 1, removed_rows);
                } else {
                    self.reconcile_fold_anchors();
                }
            }
            EditOperation::Delete { start, deleted_text, .. } => self.apply_insert(*start, deleted_text),
            EditOperation::SplitLine { pos } => {
                self.buffer.join_with_previous(pos.row + 1);
                self.remap_folds_for_deleted_rows(pos.row + 1, 1);
            }
            EditOperation::JoinLine { row, col } => {
                self.buffer.split_line(row - 1, *col);
                self.remap_folds_for_inserted_rows(*row, 1);
            }
            EditOperation::BlockDelete { start_row, start_col, deleted_lines, .. } => {
                for (index, text) in deleted_lines.iter().enumerate() {
                    let row = start_row + index;
                    if row < self.buffer.line_count() {
                        self.buffer.insert_str(row, *start_col, text);
                    }
                }
                self.reconcile_fold_anchors();
            }
            #[cfg(test)]
            EditOperation::BlockInsert { start_row, col, lines } => {
                let width = lines.iter().map(|line| line.chars().count()).max().unwrap_or(0);
                if width > 0 {
                    self.delete_block(*start_row, start_row + lines.len().saturating_sub(1), *col, col + width - 1);
                }
            }
            EditOperation::LineInsert { row, lines } => {
                for _ in 0..lines.len() {
                    if *row < self.buffer.line_count() {
                        self.buffer.delete_line(*row);
                    }
                }
                self.remap_folds_for_deleted_rows(*row, lines.len());
            }
            EditOperation::LineDelete { row, lines } => {
                for (index, line) in lines.iter().enumerate() {
                    self.buffer.insert_line(row + index, line.clone());
                }
                self.remap_folds_for_inserted_rows(*row, lines.len());
            }
        }
    }
    pub(super) fn apply_insert(&mut self, pos: Position, text: &str) {
        let inserted_rows = text.bytes().filter(|byte| *byte == b'\n').count();
        if text.contains('\n') {
            let mut parts = text.split('\n');
            let first = parts.next().unwrap_or_default();
            self.buffer.insert_str(pos.row, pos.col, first);
            let mut current_row = pos.row;
            let mut split_col = pos.col + first.chars().count();
            for part in parts {
                self.buffer.split_line(current_row, split_col);
                current_row += 1;
                if !part.is_empty() {
                    self.buffer.insert_str(current_row, 0, part);
                }
                split_col = part.chars().count();
            }
        } else {
            self.buffer.insert_str(pos.row, pos.col, text);
        }
        if inserted_rows > 0 {
            self.remap_folds_for_inserted_rows(pos.row + 1, inserted_rows);
        } else {
            self.reconcile_fold_anchors();
        }
    }
    fn delete_block(&mut self, start_row: usize, end_row: usize, start_col: usize, end_col: usize) {
        for row in (start_row..=end_row).rev() {
            self.buffer.delete_range(row, start_col, end_col.saturating_add(1));
        }
    }
    pub(super) fn apply_operation(&mut self, op: &EditOperation) {
        match op {
            EditOperation::Insert { pos, text } => {
                self.apply_insert(*pos, text);
            }
            EditOperation::Delete { start, end, .. } => {
                self.buffer.discard_text_range(start.row, start.col, end.row, end.col);
                let removed_rows = end.row.saturating_sub(start.row);
                if removed_rows > 0 {
                    self.remap_folds_for_deleted_rows(start.row + 1, removed_rows);
                } else {
                    self.reconcile_fold_anchors();
                }
            }
            EditOperation::SplitLine { pos } => {
                self.buffer.split_line(pos.row, pos.col);
                self.remap_folds_for_inserted_rows(pos.row + 1, 1);
            }
            EditOperation::JoinLine { row, .. } => {
                self.buffer.join_with_previous(*row);
                self.remap_folds_for_deleted_rows(*row, 1);
            }
            EditOperation::BlockDelete { start_row, end_row, start_col, end_col, .. } => {
                self.delete_block(*start_row, *end_row, *start_col, *end_col);
                self.reconcile_fold_anchors();
            }
            #[cfg(test)]
            EditOperation::BlockInsert { start_row, col, lines } => {
                for (i, text) in lines.iter().enumerate() {
                    let row = start_row + i;
                    if row < self.buffer.line_count() {
                        self.buffer.insert_str(row, *col, text);
                    }
                }
            }
            EditOperation::LineInsert { row, lines } => {
                for (i, line) in lines.iter().enumerate() {
                    self.buffer.insert_line(row + i, line.clone());
                }
                self.remap_folds_for_inserted_rows(*row, lines.len());
            }
            EditOperation::LineDelete { row, lines } => {
                for _ in 0..lines.len() {
                    if *row < self.buffer.line_count() {
                        self.buffer.delete_line(*row);
                    }
                }
                self.remap_folds_for_deleted_rows(*row, lines.len());
            }
        }
    }
    pub fn input(&mut self, key: KeyEvent) {
        match process_key(key) {
            InputAction::InsertChar(c) => self.insert_char(c),
            InputAction::InsertNewline => self.insert_newline(),
            InputAction::DeleteChar => self.delete_char(),
            InputAction::DeleteCharBefore => self.delete_newline(),
            InputAction::Move(movement) => self.move_cursor(movement),
            InputAction::None => {}
        }
    }
    pub fn iter_lines(&self) -> impl Iterator<Item = &str> {
        self.buffer.iter_lines()
    }

    pub fn snapshot(&self) -> EditorSnapshot {
        self.buffer.snapshot()
    }

    pub fn text(&self) -> String {
        self.snapshot().to_text()
    }

    pub fn line(&self, row: usize) -> Option<&str> {
        self.buffer.line(row)
    }

    pub fn line_count(&self) -> usize {
        self.buffer.line_count()
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }
}
