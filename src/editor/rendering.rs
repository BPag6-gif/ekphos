use super::*;

impl Widget for &Editor {
    fn render(self, area: Rect, buf: &mut RatatuiBuffer) {
        let inner_area = self.render_frame(area, buf);
        if inner_area.width == 0 || inner_area.height == 0 {
            return;
        }
        let line_count = self.buffer.line_count();
        if self.line_wrap_enabled {
            self.render_wrapped_rows(inner_area, buf, self.scroll_offset.min(line_count), self.scroll_clip, line_count);
            if self.buffer.is_empty() {
                self.render_cursor_at(buf, self.text_start_x(inner_area), inner_area.y, ' ', Style::default());
            }
        } else {
            self.render_no_wrap_rows(inner_area, buf, self.scroll_offset, line_count);
            if line_count <= self.scroll_offset {
                self.render_cursor_at(buf, self.text_start_x(inner_area), inner_area.y, ' ', Style::default());
            }
        }
    }
}

/// The buffer row to draw screen row `screen_y` on, or a coordinate outside any buffer (drawing there is a
/// no-op) when that row is scrolled off above the pane.
fn row_cell_y(screen_y: i32, top_y: i32) -> u16 {
    if screen_y >= top_y {
        screen_y as u16
    } else {
        u16::MAX
    }
}

impl Editor {
    /// Draw the pane's border block (if any) and return the area inside it.
    pub fn render_frame(&self, area: Rect, buf: &mut RatatuiBuffer) -> Rect {
        match self.block {
            Some(ref block) => {
                let inner = block.inner(area);
                block.clone().render(area, buf);
                inner
            }
            None => area,
        }
    }

    fn text_start_x(&self, area: Rect) -> u16 {
        let gutter_width = if self.line_number_mode != LineNumberMode::None { self.line_number_width } else { 0 };
        area.x + self.left_padding + gutter_width
    }

    /// Draw source lines `first_row..end_row` as editable text from the top of `area`, the first `clip` rows of
    /// `first_row` scrolled off above it (wrapping as configured). The live editor draws the block holding the
    /// cursor through this, exactly as the plain editor draws every line.
    pub fn render_source_rows(&self, area: Rect, buf: &mut RatatuiBuffer, first_row: usize, clip: usize, end_row: usize) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        let end_row = end_row.min(self.buffer.line_count());
        if self.line_wrap_enabled {
            self.render_wrapped_rows(area, buf, first_row.min(end_row), clip, end_row);
        } else {
            self.render_no_wrap_rows(area, buf, first_row, end_row);
        }
        if self.buffer.is_empty() {
            self.render_cursor_at(buf, self.text_start_x(area), area.y, ' ', Style::default());
        }
    }

    /// Renders a cursor at the given position in the buffer
    fn render_cursor_at(&self, buf: &mut RatatuiBuffer, x: u16, y: u16, ch: char, base_style: Style) {
        if let Some(cell) = buf.cell_mut((x, y)) {
            match self.cursor_shape {
                CursorShape::Block => {
                    cell.set_char(ch);
                    cell.set_style(base_style.add_modifier(Modifier::REVERSED));
                }
                CursorShape::Bar => {
                    cell.set_char(ch);
                    cell.set_style(base_style);
                }
                CursorShape::Underline => {
                    cell.set_char(ch);
                    cell.set_style(base_style.add_modifier(Modifier::UNDERLINED | Modifier::REVERSED));
                }
            }
        }
    }

    /// Returns true if the cursor shape uses the terminal's native cursor (not rendered by editor)
    pub fn uses_native_cursor(&self) -> bool {
        matches!(self.cursor_shape, CursorShape::Bar)
    }
    fn render_wrapped_rows(&self, area: Rect, buf: &mut RatatuiBuffer, first_row: usize, clip: usize, end_row: usize) {
        let gutter_width = if self.line_number_mode != LineNumberMode::None { self.line_number_width } else { 0 };
        let content_start_x = area.x + self.left_padding + gutter_width;
        let content_end_x = area.x + area.width.saturating_sub(self.right_padding);
        let content_width = content_end_x.saturating_sub(content_start_x) as usize;
        if content_width == 0 {
            return;
        }
        let cursor_pos = self.cursor.pos();
        let selection = if let Some((anchor_row, current_row)) = self.visual_line_selection {
            let (start_row, end_row) = if anchor_row <= current_row { (anchor_row, current_row) } else { (current_row, anchor_row) };
            let end_line_len = self.buffer.line(end_row).map(|l| l.chars().count()).unwrap_or(0);
            Some((Position { row: start_row, col: 0 }, Position { row: end_row, col: end_line_len + 1 }))
        } else {
            self.effective_selection_range()
        };
        let block_selection = self.visual_block_selection;
        let line_count = end_row;
        let mut row = first_row;
        // Rows of the first line scrolled off above the pane are laid out like the rest but not drawn.
        let top_y = i32::from(area.y);
        let bottom_y = i32::from(area.y) + i32::from(area.height);
        let mut screen_y = top_y - clip as i32;
        while row < line_count {
            if screen_y >= bottom_y {
                break;
            }
            let y = row_cell_y(screen_y, top_y);
            let line = self.buffer.line(row).unwrap_or("");
            let is_cursor_line = row == cursor_pos.row;
            let line_len = line.chars().count();
            let line_top = screen_y;
            let first_row_drawn = screen_y >= top_y;
            if let Some(ln_str) = self.get_line_number_str(row, cursor_pos.row).filter(|_| first_row_drawn) {
                let ln_style = if is_cursor_line { self.line_number_style.add_modifier(Modifier::BOLD) } else { self.line_number_style };
                for (i, ch) in ln_str.chars().enumerate() {
                    if let Some(cell) = buf.cell_mut((area.x + self.left_padding + i as u16, y)) {
                        cell.set_char(ch);
                        cell.set_style(ln_style);
                    }
                }
            }
            if line_len == 0 {
                if is_cursor_line {
                    self.render_cursor_at(buf, content_start_x, y, ' ', Style::default());
                } else if self.helix_render_heads.binary_search(&Position::new(row, 0)).is_ok() {
                    if let Some(cell) = buf.cell_mut((content_start_x, y)) {
                        cell.set_char(' ');
                        cell.set_style(self.selection_style.add_modifier(Modifier::REVERSED));
                    }
                }
                self.tint_line_rows(buf, area, line_top, screen_y + 1, is_cursor_line);
                screen_y += 1;
                let Some(next_row) = self.next_visible_row(row) else { break };
                row = next_row;
                continue;
            }
            let row_styles = self.get_row_styles_cached(row);
            let mut chars = line.chars().enumerate().peekable();
            let mut is_wrapped_continuation = false;
            while chars.peek().is_some() {
                if screen_y >= bottom_y {
                    self.tint_line_rows(buf, area, line_top, screen_y, is_cursor_line);
                    return;
                }
                let y = row_cell_y(screen_y, top_y);
                let mut x = content_start_x;
                if is_wrapped_continuation && chars.peek().is_some_and(|(_, ch)| *ch == ' ') {
                    let col = chars.peek().map_or(0, |(col, _)| *col);
                    let is_cursor_on_space = is_cursor_line && col == cursor_pos.col;
                    if !is_cursor_on_space {
                        chars.next();
                        if chars.peek().is_none() {
                            if is_cursor_line && cursor_pos.col >= line_len {
                                self.render_cursor_at(buf, x, y, ' ', Style::default());
                            }
                            screen_y += 1;
                            break;
                        }
                    }
                }
                while chars.peek().is_some() && x < content_end_x {
                    let (col, ch) = chars.next().expect("peeked above");
                    let base_style = self.get_char_style_fast(&row_styles, col, row, selection, block_selection);
                    let is_cursor = is_cursor_line && col == cursor_pos.col;
                    let ch_width = char_display_width(ch, self.tab_width);
                    if ch == '\t' {
                        for i in 0..ch_width {
                            if x >= content_end_x {
                                break;
                            }
                            if i == 0 && is_cursor {
                                self.render_cursor_at(buf, x, y, ' ', base_style);
                            } else if let Some(cell) = buf.cell_mut((x, y)) {
                                cell.set_char(' ');
                                cell.set_style(base_style);
                            }
                            x += 1;
                        }
                    } else {
                        if is_cursor {
                            self.render_cursor_at(buf, x, y, ch, base_style);
                        } else if let Some(cell) = buf.cell_mut((x, y)) {
                            cell.set_char(ch);
                            cell.set_style(base_style);
                        }
                        x += ch_width;
                    }
                }
                if is_cursor_line && cursor_pos.col >= line_len && chars.peek().is_none() && x < area.x + area.width {
                    self.render_cursor_at(buf, x, y, ' ', Style::default());
                } else if chars.peek().is_none() && self.helix_render_heads.binary_search(&Position::new(row, line_len)).is_ok() && x < area.x + area.width {
                    if let Some(cell) = buf.cell_mut((x, y)) {
                        cell.set_char(' ');
                        cell.set_style(self.selection_style.add_modifier(Modifier::REVERSED));
                    }
                }
                let marker_x = if is_cursor_line && cursor_pos.col >= line_len { x + 1 } else { x };
                if chars.peek().is_none() && self.is_heading_folded(row) && marker_x + 1 < content_end_x {
                    if let Some(cell) = buf.cell_mut((marker_x, y)) {
                        cell.set_char(' ');
                    }
                    if let Some(cell) = buf.cell_mut((marker_x + 1, y)) {
                        cell.set_char('…');
                        cell.set_style(self.line_number_style.add_modifier(Modifier::BOLD));
                    }
                }
                is_wrapped_continuation = true;
                screen_y += 1;
            }
            self.tint_line_rows(buf, area, line_top, screen_y, is_cursor_line);
            let Some(next_row) = self.next_visible_row(row) else { break };
            row = next_row;
        }
    }
    fn render_no_wrap_rows(&self, area: Rect, buf: &mut RatatuiBuffer, first_row: usize, end_row: usize) {
        let gutter_width = if self.line_number_mode != LineNumberMode::None { self.line_number_width } else { 0 };
        let content_start_x = area.x + self.left_padding + gutter_width;
        let content_end_x = area.x + area.width.saturating_sub(self.right_padding);
        let cursor_pos = self.cursor.pos();
        let selection = if let Some((anchor_row, current_row)) = self.visual_line_selection {
            let (start_row, end_row) = if anchor_row <= current_row { (anchor_row, current_row) } else { (current_row, anchor_row) };
            let end_line_len = self.buffer.line(end_row).map(|l| l.chars().count()).unwrap_or(0);
            Some((Position { row: start_row, col: 0 }, Position { row: end_row, col: end_line_len + 1 }))
        } else {
            self.effective_selection_range()
        };
        let block_selection = self.visual_block_selection;
        let h_scroll = self.h_scroll_offset;
        let mut y = area.y;
        let mut row = first_row;
        while row < end_row {
            if y >= area.y + area.height {
                break;
            }
            let line = self.buffer.line(row).unwrap_or("");
            let is_cursor_line = row == cursor_pos.row;
            let line_len = line.chars().count();
            let line_h_scroll = if is_cursor_line { h_scroll } else { 0 };
            if let Some(ln_str) = self.get_line_number_str(row, cursor_pos.row) {
                let ln_style = if is_cursor_line { self.line_number_style.add_modifier(Modifier::BOLD) } else { self.line_number_style };
                for (i, ch) in ln_str.chars().enumerate() {
                    if let Some(cell) = buf.cell_mut((area.x + self.left_padding + i as u16, y)) {
                        cell.set_char(ch);
                        cell.set_style(ln_style);
                    }
                }
            }
            let row_styles = self.get_row_styles_cached(row);
            let mut x = content_start_x;
            for (col, ch) in line.chars().enumerate().skip(line_h_scroll) {
                if x >= content_end_x {
                    break;
                }
                let base_style = self.get_char_style_fast(&row_styles, col, row, selection, block_selection);
                let is_cursor = is_cursor_line && col == cursor_pos.col;
                let ch_width = char_display_width(ch, self.tab_width);
                if ch == '\t' {
                    for i in 0..ch_width {
                        if x >= content_end_x {
                            break;
                        }
                        if i == 0 && is_cursor {
                            self.render_cursor_at(buf, x, y, ' ', base_style);
                        } else if let Some(cell) = buf.cell_mut((x, y)) {
                            cell.set_char(' ');
                            cell.set_style(base_style);
                        }
                        x += 1;
                    }
                } else {
                    if is_cursor {
                        self.render_cursor_at(buf, x, y, ch, base_style);
                    } else if let Some(cell) = buf.cell_mut((x, y)) {
                        cell.set_char(ch);
                        cell.set_style(base_style);
                    }
                    x += ch_width;
                }
            }
            if is_cursor_line && cursor_pos.col >= line_len && x < area.x + area.width {
                self.render_cursor_at(buf, x, y, ' ', Style::default());
            } else if self.helix_render_heads.binary_search(&Position::new(row, line_len)).is_ok() && x < area.x + area.width {
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_char(' ');
                    cell.set_style(self.selection_style.add_modifier(Modifier::REVERSED));
                }
            }
            let marker_x = if is_cursor_line && cursor_pos.col >= line_len { x + 1 } else { x };
            if self.is_heading_folded(row) && marker_x + 1 < content_end_x {
                if let Some(cell) = buf.cell_mut((marker_x, y)) {
                    cell.set_char(' ');
                }
                if let Some(cell) = buf.cell_mut((marker_x + 1, y)) {
                    cell.set_char('…');
                    cell.set_style(self.line_number_style.add_modifier(Modifier::BOLD));
                }
            }
            self.tint_line_rows(buf, area, i32::from(y), i32::from(y) + 1, is_cursor_line);
            y += 1;
            let Some(next_row) = self.next_visible_row(row) else { break };
            row = next_row;
        }
    }

    #[inline]
    fn apply_selection_style(&self, base_style: Style, row: usize, col: usize, selection: Option<(Position, Position)>, block_selection: Option<(Position, Position)>) -> Style {
        let position = Position::new(row, col);
        if self.helix_render_heads.binary_search(&position).is_ok() {
            return self.selection_style.add_modifier(Modifier::REVERSED);
        }
        let index = self.helix_render_ranges.partition_point(|(_, end)| *end <= position);
        if let Some((start, end)) = self.helix_render_ranges.get(index) {
            if *start <= position && position < *end {
                return self.selection_style;
            }
        }
        if let Some((anchor, current)) = block_selection {
            let (start_row, end_row) = if anchor.row <= current.row { (anchor.row, current.row) } else { (current.row, anchor.row) };
            let (start_col, end_col) = if anchor.col <= current.col { (anchor.col, current.col) } else { (current.col, anchor.col) };
            let in_block = row >= start_row && row <= end_row && col >= start_col && col <= end_col;
            if in_block {
                return self.selection_style;
            }
        }
        if let Some((start, end)) = selection {
            let in_selection = if start.row == end.row {
                row == start.row && col >= start.col && col < end.col
            } else if row == start.row {
                col >= start.col
            } else if row == end.row {
                col < end.col
            } else {
                row > start.row && row < end.row
            };
            if in_selection {
                return self.selection_style;
            }
        }
        base_style
    }
    fn get_char_style_fast(&self, row_styles: &[Style], col: usize, row: usize, selection: Option<(Position, Position)>, block_selection: Option<(Position, Position)>) -> Style {
        let base_style = self.text_style.patch(row_styles.get(col).copied().unwrap_or_default());
        self.apply_selection_style(base_style, row, col, selection, block_selection)
    }
}
