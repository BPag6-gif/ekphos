use super::*;

impl Editor {
    pub fn h_scroll_offset(&self) -> usize {
        self.h_scroll_offset
    }

    /// Returns the horizontal scroll offset in display units (accounting for Unicode widths).
    /// This calculates the display width of characters from 0 to h_scroll_offset on the cursor line.
    pub fn h_scroll_display_offset(&self) -> usize {
        if self.h_scroll_offset == 0 {
            return 0;
        }
        let pos = self.cursor.pos();
        let line = self.buffer.line(pos.row).unwrap_or("");
        line.chars().take(self.h_scroll_offset).map(|ch| char_display_width(ch, self.tab_width) as usize).sum()
    }

    pub fn line_number_gutter_width(&self) -> u16 {
        if self.line_number_mode != LineNumberMode::None {
            self.line_number_width
        } else {
            0
        }
    }
    pub fn content_left_offset(&self) -> u16 {
        self.left_padding + self.line_number_gutter_width()
    }

    /// Returns the cursor's display column position, accounting for Unicode character widths and tabs.
    pub fn cursor_display_col(&self) -> usize {
        let pos = self.cursor.pos();
        let line = self.buffer.line(pos.row).unwrap_or("");
        line.chars().take(pos.col).map(|ch| char_display_width(ch, self.tab_width) as usize).sum()
    }

    /// Returns the cursor screen position info for native cursor positioning.
    pub fn cursor_screen_info(&self) -> (usize, bool, usize) {
        let pos = self.cursor.pos();
        let line = self.buffer.line(pos.row).unwrap_or("");
        let mut display_col: usize = 0;
        let mut line_display_width: usize = 0;
        let mut line_len = 0;
        for (i, ch) in line.chars().enumerate() {
            let ch_width = char_display_width(ch, self.tab_width) as usize;
            if i < pos.col {
                display_col += ch_width;
            }
            line_display_width += ch_width;
            line_len = i + 1;
        }
        let is_at_line_end = pos.col >= line_len;
        (display_col, is_at_line_end, line_display_width)
    }

    /// The wrap width used for line wrapping — identical to what the renderer
    /// and `cursor_wrapped_position` use (content area minus gutter/padding).
    pub(super) fn wrap_content_width(&self) -> usize {
        let content_x_offset = self.content_x_offset() as usize;
        self.view_width.saturating_sub(content_x_offset).saturating_sub(self.right_padding as usize)
    }

    /// Inverse of `cursor_wrapped_position`: given a target visual line within a
    /// row and a target display column, return the char column whose cell covers
    /// (or is nearest to) that display column. Mirrors the renderer's wrap walk,
    /// including the leading-space skip on continuation lines, so vertical
    /// navigation stays display-width-correct for wide chars and tabs.
    pub(super) fn col_at_visual_pos(&self, row: usize, target_visual_line: usize, target_x: usize, content_width: usize) -> usize {
        let line = self.buffer.line(row).unwrap_or("");
        if line.is_empty() || content_width == 0 {
            return 0;
        }
        let mut chars = line.chars().enumerate().peekable();
        let mut visual_line = 0;
        let mut is_wrapped_continuation = false;
        while chars.peek().is_some() {
            if is_wrapped_continuation && chars.next_if(|(_, ch)| *ch == ' ').is_some() && chars.peek().is_none() {
                break;
            }
            if visual_line == target_visual_line {
                let mut x = 0;
                let mut last_col = 0;
                while chars.peek().is_some() && x < content_width {
                    let (col, ch) = chars.next().expect("peeked above");
                    let w = char_display_width(ch, self.tab_width) as usize;
                    if x + w > target_x {
                        return col;
                    }
                    x += w;
                    last_col = col + 1;
                }
                if chars.peek().is_some() {
                    return last_col.saturating_sub(1);
                }
                return last_col;
            }
            let mut x = 0;
            while chars.peek().is_some() && x < content_width {
                let (_, ch) = chars.next().expect("peeked above");
                x += char_display_width(ch, self.tab_width) as usize;
            }
            is_wrapped_continuation = true;
            visual_line += 1;
        }
        line.chars().count()
    }

    /// Returns the cursor's screen position accounting for line wrapping.
    pub fn cursor_wrapped_position(&self) -> (usize, usize) {
        if !self.line_wrap_enabled {
            return (0, self.cursor_display_col());
        }
        let content_x_offset = self.content_x_offset() as usize;
        let content_width = self.view_width.saturating_sub(content_x_offset).saturating_sub(self.right_padding as usize);
        if content_width == 0 {
            return (0, 0);
        }
        let pos = self.cursor.pos();
        let line = self.buffer.line(pos.row).unwrap_or("");
        let line_len = line.chars().count();
        if line_len == 0 {
            return (0, 0);
        }
        let mut chars = line.chars().enumerate().peekable();
        let mut visual_line: usize = 0;
        let mut is_wrapped_continuation = false;
        while chars.peek().is_some() {
            let mut x: usize = 0;
            if is_wrapped_continuation && chars.peek().is_some_and(|(_, ch)| *ch == ' ') {
                let col = chars.peek().map_or(0, |(col, _)| *col);
                let is_cursor_on_space = col == pos.col;
                if !is_cursor_on_space {
                    chars.next();
                    if chars.peek().is_none() {
                        if pos.col >= line_len {
                            return (visual_line, 0);
                        }
                        visual_line += 1;
                        continue;
                    }
                }
            }
            while chars.peek().is_some() && x < content_width {
                let (col, ch) = chars.next().expect("peeked above");
                let ch_width = char_display_width(ch, self.tab_width) as usize;
                if col == pos.col {
                    return (visual_line, x);
                }
                x += ch_width;
            }
            if pos.col >= line_len && chars.peek().is_none() {
                return (visual_line, x);
            }
            is_wrapped_continuation = true;
            visual_line += 1;
        }
        (visual_line.saturating_sub(1), 0)
    }
    pub fn set_view_size(&mut self, width: usize, height: usize) {
        self.view_width = width;
        self.view_height = height;
    }

    pub fn get_overflow_info(&self) -> (bool, bool) {
        let (cursor_row, _) = self.cursor();
        let line_len = self.buffer.line_len(cursor_row);
        (self.h_scroll_offset > 0, line_len > self.h_scroll_offset + self.view_width)
    }

    pub fn content_x_offset(&self) -> u16 {
        let gutter_width = if self.line_number_mode != LineNumberMode::None { self.line_number_width } else { 0 };
        self.left_padding + gutter_width
    }
}
