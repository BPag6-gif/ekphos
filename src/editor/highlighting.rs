use super::*;

#[derive(Debug, Clone, Copy)]
pub struct MarkdownColors {
    pub headings: [Color; 6],
    pub code: Color,
    pub link: Color,
    pub blockquote: Color,
    pub list_marker: Color,
    pub bold: Option<Color>,
    pub italic: Option<Color>,
}

/// Colours of highlights in the raw editor: the markers and comments, and each highlight colour's background.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnnotationColors {
    pub marker: Color,
    pub backgrounds: [Color; 5],
}

impl Default for AnnotationColors {
    fn default() -> Self {
        let rgb = |color: crate::core::annotations::HighlightColor| {
            let (r, g, b) = color.rgb();
            Color::Rgb(r, g, b)
        };
        Self { marker: Color::DarkGray, backgrounds: crate::core::annotations::HighlightColor::ALL.map(rgb) }
    }
}

impl AnnotationColors {
    pub fn from_theme(theme: &crate::config::Theme) -> Self {
        Self { marker: theme.muted, backgrounds: crate::core::annotations::HighlightColor::ALL.map(|color| theme.highlight_bg(color)) }
    }

    fn background(&self, color: crate::core::annotations::HighlightColor) -> Color {
        let index = crate::core::annotations::HighlightColor::ALL.iter().position(|candidate| *candidate == color).unwrap_or(0);
        self.backgrounds[index]
    }
}

/// Raw-editor styles of the highlights on one source line: `==`/`<mark>` markers and `%%…%%` comments dim, the
/// highlighted text on its colour. Shared by the editor and the background highlight worker.
pub fn annotation_highlights(row: usize, line: &str, colors: &AnnotationColors) -> Vec<HighlightRange> {
    let mut out = Vec::new();
    for annotation in crate::core::annotations::line_annotations(line) {
        let cols = |range: std::ops::Range<usize>| (crate::core::annotations::col_of_byte(line, range.start), crate::core::annotations::col_of_byte(line, range.end));
        let marker = Style::default().fg(colors.marker).add_modifier(Modifier::DIM);
        for range in [annotation.open.clone(), annotation.close.clone()] {
            let (start, end) = cols(range);
            out.push(HighlightRange::new(row, start, end, marker, HighlightType::Annotation).with_priority(2));
        }
        if let Some(comment) = annotation.comment.clone() {
            let (start, end) = cols(comment);
            out.push(HighlightRange::new(row, start, end, marker.add_modifier(Modifier::ITALIC), HighlightType::Annotation).with_priority(2));
        }
        let (start, end) = cols(annotation.text.clone());
        out.push(HighlightRange::new(row, start, end, Style::default().bg(colors.background(annotation.color)), HighlightType::Annotation).with_priority(1));
    }
    out
}

impl Editor {
    pub fn set_annotation_colors(&mut self, colors: AnnotationColors) {
        if self.annotation_colors != colors {
            self.annotation_colors = colors;
            self.row_style_cache.borrow_mut().invalidate_all();
        }
    }

    pub fn set_wiki_link_styles(&mut self, valid_style: Style, invalid_style: Style) {
        self.wiki_link_valid_style = valid_style;
        self.wiki_link_invalid_style = invalid_style;
    }

    pub fn set_markdown_colors(&mut self, colors: MarkdownColors) {
        self.heading_colors = colors.headings;
        self.code_color = colors.code;
        self.link_color = colors.link;
        self.blockquote_color = colors.blockquote;
        self.list_marker_color = colors.list_marker;
        self.bold_color = colors.bold;
        self.italic_color = colors.italic;
    }

    pub fn set_frontmatter_color(&mut self, color: Color) {
        self.frontmatter_color = color;
    }

    pub fn update_wiki_links<F>(&mut self, validator: F)
    where
        F: Fn(&str) -> bool,
    {
        self.wiki_link_ranges.clear();
        let mut in_code_block = false;
        let mut math_block = None;
        let active_rows = self.active_highlight_rows();
        for (row, line) in self.buffer.iter_lines().take(active_rows.end).enumerate() {
            if math_block.is_some() {
                crate::core::markdown::update_display_math_block(&mut math_block, line, |_| false);
                continue;
            }
            if line.trim_start().starts_with("```") {
                in_code_block = !in_code_block;
                continue;
            }
            if in_code_block {
                continue;
            }
            if crate::core::markdown::update_display_math_block(&mut math_block, line, |opening| self.has_matching_math_closer(row, opening)) {
                continue;
            }
            if !active_rows.contains(&row) {
                continue;
            }
            for link in crate::core::markdown::wiki_links(line) {
                let columns = link.char_range(line);
                self.wiki_link_ranges.push(WikiLinkRange { row, start_col: columns.start, end_col: columns.end, is_valid: validator(link.target) });
            }
        }
    }
    pub(super) fn wiki_link_style_at(&self, row: usize, col: usize) -> Option<Style> {
        for range in &self.wiki_link_ranges {
            if range.row == row && col >= range.start_col && col < range.end_col {
                return if range.is_valid { Some(self.wiki_link_valid_style) } else { Some(self.wiki_link_invalid_style) };
            }
        }
        None
    }

    pub fn set_wiki_link_ranges(&mut self, ranges: Vec<WikiLinkRange>) {
        self.wiki_link_ranges = ranges;
        self.row_style_cache.borrow_mut().invalidate_all();
    }

    pub fn invalidate_all_styles(&mut self) {
        self.row_style_cache.borrow_mut().invalidate_all();
    }

    pub fn add_highlight(&mut self, highlight: HighlightRange) {
        let row = highlight.row;
        self.highlight_index.insert(highlight);
        self.row_style_cache.borrow_mut().invalidate_row(row);
    }

    pub fn add_highlights(&mut self, highlights: impl IntoIterator<Item = HighlightRange>) {
        for highlight in highlights {
            let row = highlight.row;
            self.highlight_index.insert(highlight);
            self.row_style_cache.borrow_mut().invalidate_row(row);
        }
    }

    pub fn clear_highlights(&mut self) {
        self.highlight_index.clear();
        self.row_style_cache.borrow_mut().invalidate_all();
    }

    pub fn clear_highlights_of_type(&mut self, highlight_type: HighlightType) {
        self.highlight_index.retain(|h| h.highlight_type != highlight_type);
        self.row_style_cache.borrow_mut().invalidate_all();
    }

    pub fn clear_highlights_for_row(&mut self, row: usize) {
        self.highlight_index.clear_row(row);
        self.row_style_cache.borrow_mut().invalidate_row(row);
    }

    pub fn clear_highlights_for_row_and_type(&mut self, row: usize, highlight_type: HighlightType) {
        self.highlight_index.clear_row_of_type(row, highlight_type);
        self.row_style_cache.borrow_mut().invalidate_row(row);
    }
    pub(super) fn highlight_style_at(&self, row: usize, col: usize) -> Option<Style> {
        let mut best_match: Option<&HighlightRange> = None;
        let mut layers: Vec<&HighlightRange> = Vec::new();
        for highlight in self.highlight_index.get_row(row) {
            if highlight.highlight_type == HighlightType::Annotation {
                if highlight.contains(row, col) {
                    layers.push(highlight);
                }
                continue;
            }
            if highlight.contains(row, col) {
                match best_match {
                    None => best_match = Some(highlight),
                    Some(current) if highlight.priority > current.priority => {
                        best_match = Some(highlight);
                    }
                    _ => {}
                }
            }
        }
        if layers.is_empty() {
            return best_match.map(|h| h.style);
        }
        layers.sort_by_key(|layer| layer.priority);
        Some(layers.into_iter().fold(best_match.map(|h| h.style).unwrap_or_default(), |style, layer| style.patch(layer.style)))
    }

    pub fn get_row_styles_cached(&self, row: usize) -> Vec<Style> {
        {
            let cache = self.row_style_cache.borrow();
            if let Some(styles) = cache.get_row_styles(row) {
                return styles.to_vec();
            }
        }
        let styles = self.compute_row_styles_readonly(row);
        self.row_style_cache.borrow_mut().set_row_styles(row, styles.clone());
        styles
    }
    pub(super) fn compute_row_styles_readonly(&self, row: usize) -> Vec<Style> {
        let line_len = self.buffer.line_len(row);
        let mut styles = Vec::with_capacity(line_len);
        for col in 0..line_len {
            let style = self.highlight_style_at(row, col).or_else(|| self.wiki_link_style_at(row, col)).unwrap_or_default();
            styles.push(style);
        }
        styles
    }
    pub fn get_row_styles(&mut self, row: usize) -> Vec<Style> {
        self.get_row_styles_cached(row)
    }
    pub fn invalidate_row_styles(&mut self, row: usize) {
        self.row_style_cache.borrow_mut().invalidate_row(row);
    }
    pub fn invalidate_styles_from(&mut self, row: usize) {
        self.row_style_cache.borrow_mut().invalidate_from(row);
    }

    pub fn highlights_for_row(&self, row: usize) -> Vec<&HighlightRange> {
        self.highlight_index.get_row(row).iter().collect()
    }

    pub fn highlights_of_type(&self, highlight_type: HighlightType) -> Vec<&HighlightRange> {
        self.highlight_index.iter().filter(|h| h.highlight_type == highlight_type).collect()
    }

    pub fn has_highlights(&self) -> bool {
        !self.highlight_index.is_empty()
    }

    pub fn highlight_count(&self) -> usize {
        self.highlight_index.len()
    }

    pub fn update_markdown_highlights(&mut self) {
        self.highlight_index.retain(|h| h.highlight_type == HighlightType::WikiLink);
        self.row_style_cache.borrow_mut().invalidate_all();
        let active_rows = self.active_highlight_rows();
        self.code_block_rows.retain(|row| active_rows.contains(row));
        let mut in_code_block = false;
        let mut math_block = None;
        self.frontmatter_end = self.detect_frontmatter_end();
        for row in 0..active_rows.end {
            let line = self.buffer.line(row).unwrap_or("");
            if let Some(fm_end) = self.frontmatter_end {
                if row <= fm_end {
                    if active_rows.contains(&row) {
                        self.highlight_index.insert(HighlightRange::new(row, 0, line.chars().count(), Style::default().fg(self.frontmatter_color), HighlightType::Frontmatter));
                    }
                    continue;
                }
            }
            if math_block.is_some() {
                crate::core::markdown::update_display_math_block(&mut math_block, line, |_| false);
                if active_rows.contains(&row) {
                    self.highlight_index.insert(HighlightRange::new(row, 0, line.chars().count(), Style::default().fg(self.link_color).add_modifier(Modifier::ITALIC), HighlightType::Math).with_priority(2));
                }
                continue;
            }
            if line.trim_start().starts_with("```") {
                in_code_block = !in_code_block;
                if active_rows.contains(&row) {
                    self.code_block_rows.insert(row);
                    let byte_start = line.find("```").unwrap_or(0);
                    let start = line[..byte_start].chars().count();
                    self.highlight_index.insert(HighlightRange::new(row, start, line.chars().count(), Style::default().fg(self.code_color), HighlightType::CodeBlock));
                }
                continue;
            }
            if in_code_block {
                if active_rows.contains(&row) {
                    self.code_block_rows.insert(row);
                    self.highlight_index.insert(HighlightRange::new(row, 0, line.chars().count(), Style::default().fg(self.code_color), HighlightType::CodeBlock));
                }
                continue;
            }
            if crate::core::markdown::update_display_math_block(&mut math_block, line, |opening| self.has_matching_math_closer(row, opening)) {
                if active_rows.contains(&row) {
                    self.highlight_index.insert(HighlightRange::new(row, 0, line.chars().count(), Style::default().fg(self.link_color).add_modifier(Modifier::ITALIC), HighlightType::Math).with_priority(2));
                }
                continue;
            }
            if active_rows.contains(&row) {
                let line = line.to_owned();
                self.highlight_line_markdown(row, &line);
            }
        }
    }

    pub fn update_row_highlights(&mut self, row: usize) {
        self.highlight_index.clear_row_of_type(row, HighlightType::Frontmatter);
        self.highlight_index.clear_row_of_type(row, HighlightType::CodeBlock);
        self.highlight_index.clear_row_of_type(row, HighlightType::Header);
        self.highlight_index.clear_row_of_type(row, HighlightType::Blockquote);
        self.highlight_index.clear_row_of_type(row, HighlightType::ListMarker);
        self.highlight_index.clear_row_of_type(row, HighlightType::InlineCode);
        self.highlight_index.clear_row_of_type(row, HighlightType::Math);
        self.highlight_index.clear_row_of_type(row, HighlightType::Link);
        self.highlight_index.clear_row_of_type(row, HighlightType::Bold);
        self.highlight_index.clear_row_of_type(row, HighlightType::Italic);
        self.highlight_index.clear_row_of_type(row, HighlightType::Annotation);
        self.row_style_cache.borrow_mut().invalidate_row(row);
        let line = match self.buffer.line(row) {
            Some(l) => l.to_string(),
            None => return,
        };
        if let Some(fm_end) = self.frontmatter_end {
            if row <= fm_end {
                self.highlight_index.insert(HighlightRange::new(row, 0, line.chars().count(), Style::default().fg(self.frontmatter_color), HighlightType::Frontmatter));
                return;
            }
        }
        let mut math_block = self.math_block_state(row);
        if math_block.is_some() {
            crate::core::markdown::update_display_math_block(&mut math_block, &line, |_| false);
            self.highlight_index.insert(HighlightRange::new(row, 0, line.chars().count(), Style::default().fg(self.link_color).add_modifier(Modifier::ITALIC), HighlightType::Math).with_priority(2));
            return;
        }
        let is_code_fence = line.trim_start().starts_with("```");
        let was_in_code_block = self.code_block_rows.contains(&row);
        if is_code_fence {
            self.code_block_rows.insert(row);
            let byte_start = line.find("```").unwrap_or(0);
            let start = line[..byte_start].chars().count();
            self.highlight_index.insert(HighlightRange::new(row, start, line.chars().count(), Style::default().fg(self.code_color), HighlightType::CodeBlock));
            if !was_in_code_block || self.is_in_code_block(row) != self.is_in_code_block(row.saturating_sub(1)) {
                self.recalc_code_blocks_from(row);
            }
            return;
        }
        if self.is_in_code_block(row) {
            self.code_block_rows.insert(row);
            self.highlight_index.insert(HighlightRange::new(row, 0, line.chars().count(), Style::default().fg(self.code_color), HighlightType::CodeBlock));
            return;
        }
        if crate::core::markdown::update_display_math_block(&mut math_block, &line, |opening| self.has_matching_math_closer(row, opening)) {
            self.highlight_index.insert(HighlightRange::new(row, 0, line.chars().count(), Style::default().fg(self.link_color).add_modifier(Modifier::ITALIC), HighlightType::Math).with_priority(2));
            return;
        }
        self.code_block_rows.remove(&row);
        self.highlight_line_markdown(row, &line);
    }
    pub(super) fn is_in_code_block(&self, row: usize) -> bool {
        let mut in_block = false;
        let mut math_block = None;
        for r in 0..=row {
            if let Some(line) = self.buffer.line(r) {
                if math_block.is_some() {
                    crate::core::markdown::update_display_math_block(&mut math_block, line, |_| false);
                    continue;
                }
                if line.trim_start().starts_with("```") {
                    in_block = !in_block;
                    continue;
                }
                if !in_block {
                    crate::core::markdown::update_display_math_block(&mut math_block, line, |opening| self.has_matching_math_closer(r, opening));
                }
            }
        }
        in_block
    }
    fn has_matching_math_closer(&self, row: usize, opening: crate::core::markdown::DisplayMathDelimiter) -> bool {
        crate::core::markdown::find_display_math_closing_line(opening, self.buffer.iter_lines().enumerate().skip(row + 1)).is_some()
    }
    fn math_block_state(&self, row: usize) -> Option<crate::core::markdown::DisplayMathDelimiter> {
        let mut block = None;
        let mut in_code_block = false;
        for source_row in 0..row {
            if let Some(line) = self.buffer.line(source_row) {
                if block.is_some() {
                    crate::core::markdown::update_display_math_block(&mut block, line, |_| false);
                    continue;
                }
                if line.trim_start().starts_with("```") {
                    in_code_block = !in_code_block;
                    continue;
                }
                if !in_code_block {
                    crate::core::markdown::update_display_math_block(&mut block, line, |opening| self.has_matching_math_closer(source_row, opening));
                }
            }
        }
        block
    }
    pub(super) fn recalc_code_blocks_from(&mut self, start_row: usize) {
        let active_rows = self.active_highlight_rows();
        self.code_block_rows.retain(|row| active_rows.contains(row));
        let start_row = start_row.max(active_rows.start);
        if start_row >= active_rows.end {
            return;
        }
        let mut in_code_block = if start_row > 0 { self.is_in_code_block(start_row - 1) } else { false };
        let mut math_block = if start_row > 0 { self.math_block_state(start_row) } else { None };
        for row in start_row..active_rows.end {
            let line = match self.buffer.line(row) {
                Some(l) => l.to_string(),
                None => continue,
            };
            if let Some(fm_end) = self.frontmatter_end {
                if row <= fm_end {
                    continue;
                }
            }
            self.highlight_index.clear_row_of_type(row, HighlightType::CodeBlock);
            self.highlight_index.clear_row_of_type(row, HighlightType::Header);
            self.highlight_index.clear_row_of_type(row, HighlightType::Blockquote);
            self.highlight_index.clear_row_of_type(row, HighlightType::ListMarker);
            self.highlight_index.clear_row_of_type(row, HighlightType::InlineCode);
            self.highlight_index.clear_row_of_type(row, HighlightType::Math);
            self.highlight_index.clear_row_of_type(row, HighlightType::Link);
            self.highlight_index.clear_row_of_type(row, HighlightType::Bold);
            self.highlight_index.clear_row_of_type(row, HighlightType::Italic);
            self.row_style_cache.borrow_mut().invalidate_row(row);
            if math_block.is_some() {
                crate::core::markdown::update_display_math_block(&mut math_block, &line, |_| false);
                self.code_block_rows.remove(&row);
                self.highlight_index.insert(HighlightRange::new(row, 0, line.chars().count(), Style::default().fg(self.link_color).add_modifier(Modifier::ITALIC), HighlightType::Math).with_priority(2));
                continue;
            }
            if line.trim_start().starts_with("```") {
                in_code_block = !in_code_block;
                self.code_block_rows.insert(row);
                let byte_start = line.find("```").unwrap_or(0);
                let start = line[..byte_start].chars().count();
                self.highlight_index.insert(HighlightRange::new(row, start, line.chars().count(), Style::default().fg(self.code_color), HighlightType::CodeBlock));
                continue;
            }
            if in_code_block {
                self.code_block_rows.insert(row);
                self.highlight_index.insert(HighlightRange::new(row, 0, line.chars().count(), Style::default().fg(self.code_color), HighlightType::CodeBlock));
            } else {
                let is_math_delimiter = crate::core::markdown::update_display_math_block(&mut math_block, &line, |opening| self.has_matching_math_closer(row, opening));
                self.code_block_rows.remove(&row);
                if is_math_delimiter || math_block.is_some() {
                    self.highlight_index.insert(HighlightRange::new(row, 0, line.chars().count(), Style::default().fg(self.link_color).add_modifier(Modifier::ITALIC), HighlightType::Math).with_priority(2));
                } else {
                    self.highlight_line_markdown(row, &line);
                }
            }
        }
    }

    /// detect the line index where frontmatter ends, returns None if no valid frontmatter is found.
    pub(super) fn detect_frontmatter_end(&self) -> Option<usize> {
        crate::core::markdown::frontmatter_end_in_lines(self.buffer.iter_lines())
    }
    pub(super) fn active_highlight_rows(&self) -> std::ops::Range<usize> {
        let active_rows = self.view_height.max(40);
        self.visible_source_window(self.scroll_offset, active_rows, active_rows.saturating_mul(2))
    }
    pub(super) fn highlight_line_markdown(&mut self, row: usize, line: &str) {
        let line_len = line.chars().count();
        if line_len == 0 {
            return;
        }
        for highlight in annotation_highlights(row, line, &self.annotation_colors) {
            self.highlight_index.insert(highlight);
        }
        if let Some(header_end) = self.detect_header(line) {
            let level = line.chars().take_while(|&c| c == '#').count();
            let color = self.heading_colors[level.saturating_sub(1).min(5)];
            self.highlight_index.insert(HighlightRange::new(row, 0, header_end.min(line_len), Style::default().fg(color).add_modifier(Modifier::BOLD), HighlightType::Header));
            return;
        }
        for (range, callout) in crate::core::markdown::quote_marker_ranges(line) {
            let style = Style::default().fg(self.blockquote_color);
            self.highlight_index.insert(HighlightRange::new(row, range.start, range.end, if callout { style.add_modifier(Modifier::BOLD) } else { style }, HighlightType::Blockquote));
        }
        self.highlight_list_marker(row, line);
        self.highlight_inline_code(row, line);
        self.highlight_math(row, line);
        self.highlight_links(row, line);
        self.highlight_bold(row, line);
        self.highlight_italic(row, line);
    }
    pub(super) fn detect_header(&self, line: &str) -> Option<usize> {
        crate::core::markdown::heading(line.trim_start()).map(|_| line.chars().count())
    }
    pub(super) fn highlight_list_marker(&mut self, row: usize, line: &str) {
        let trimmed = line.trim_start();
        let indent_chars = line.chars().take_while(|c| c.is_whitespace()).count();
        if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
            self.highlight_index.insert(HighlightRange::new(row, indent_chars, indent_chars + 1, Style::default().fg(self.list_marker_color), HighlightType::ListMarker));
            if trimmed.len() >= 5 {
                let after_marker = &trimmed[2..];
                if after_marker.starts_with("[ ] ") || after_marker.starts_with("[x] ") || after_marker.starts_with("[X] ") {
                    self.highlight_index.insert(HighlightRange::new(row, indent_chars + 2, indent_chars + 5, Style::default().fg(self.link_color), HighlightType::ListMarker));
                }
            }
        } else if let Some(dot_pos) = trimmed.find(". ") {
            let num_part = &trimmed[..dot_pos];
            if num_part.chars().all(|c| c.is_ascii_digit()) && !num_part.is_empty() {
                self.highlight_index.insert(HighlightRange::new(row, indent_chars, indent_chars + dot_pos + 1, Style::default().fg(self.list_marker_color), HighlightType::ListMarker));
            }
        }
    }
    pub(super) fn highlight_inline_code(&mut self, row: usize, line: &str) {
        let mut chars = line.chars().enumerate().peekable();
        let mut open = None;
        while let Some((col, ch)) = chars.next() {
            if ch != '`' {
                continue;
            }
            if open.is_none() && chars.peek().is_some_and(|(_, next)| *next == '`') {
                chars.next();
                continue;
            }
            if let Some(start) = open.take() {
                self.highlight_index.insert(HighlightRange::new(row, start, col + 1, Style::default().fg(self.code_color), HighlightType::InlineCode).with_priority(2));
            } else {
                open = Some(col);
            }
        }
    }
    pub(super) fn highlight_math(&mut self, row: usize, line: &str) {
        if crate::core::markdown::display_math_body(line).is_some() {
            self.highlight_index.insert(HighlightRange::new(row, 0, line.chars().count(), Style::default().fg(self.link_color).add_modifier(Modifier::ITALIC), HighlightType::Math).with_priority(2));
            return;
        }
        crate::core::markdown::visit_inline_math(line, |expression| {
            let start = line[..expression.range.start].chars().count();
            let end = start + line[expression.range].chars().count();
            self.highlight_index.insert(HighlightRange::new(row, start, end, Style::default().fg(self.link_color).add_modifier(Modifier::ITALIC), HighlightType::Math).with_priority(2));
        });
    }
    pub(super) fn highlight_links(&mut self, row: usize, line: &str) {
        let math = crate::core::markdown::inline_math(line);
        let mut cursor = 0;
        while let Some(relative_start) = line[cursor..].find('[') {
            let start = cursor + relative_start;
            let Some(link) = crate::core::markdown::markdown_link_at(line, start) else {
                cursor = start + 1;
                continue;
            };
            if math.iter().any(|expression| expression.range.contains(&start)) {
                cursor = link.range.end;
                continue;
            }
            let start_col = line[..link.range.start].chars().count();
            let end_col = start_col + line[link.range.clone()].chars().count();
            self.highlight_index.insert(HighlightRange::new(row, start_col, end_col, Style::default().fg(self.link_color).add_modifier(Modifier::UNDERLINED), HighlightType::Link).with_priority(1));
            cursor = link.range.end;
        }
    }
    pub(super) fn highlight_bold(&mut self, row: usize, line: &str) {
        let mut chars = line.chars().enumerate().peekable();
        let mut star_open = None;
        let mut underscore_open = None;
        while let Some((col, marker)) = chars.next() {
            if !matches!(marker, '*' | '_') || chars.peek().is_none_or(|(_, next)| *next != marker) {
                continue;
            }
            chars.next();
            let open = if marker == '*' { &mut star_open } else { &mut underscore_open };
            if let Some(start) = open.take() {
                if !self.is_position_highlighted(row, start) {
                    let mut style = Style::default().add_modifier(Modifier::BOLD);
                    if let Some(color) = self.bold_color {
                        style = style.fg(color);
                    }
                    self.highlight_index.insert(HighlightRange::new(row, start, col + 2, style, HighlightType::Bold));
                }
            } else {
                *open = Some(col);
            }
        }
    }
    pub(super) fn highlight_italic(&mut self, row: usize, line: &str) {
        let mut chars = line.chars().enumerate().peekable();
        let mut star_open = None;
        let mut underscore_open = None;
        let mut previous = None;
        while let Some((col, marker)) = chars.next() {
            if !matches!(marker, '*' | '_') {
                previous = Some(marker);
                continue;
            }
            if chars.peek().is_some_and(|(_, next)| *next == marker) {
                chars.next();
                previous = Some(marker);
                continue;
            }
            if previous == Some(marker) {
                previous = Some(marker);
                continue;
            }
            let open = if marker == '*' { &mut star_open } else { &mut underscore_open };
            if let Some(start) = open.take() {
                if !self.is_position_highlighted(row, start) {
                    let mut style = Style::default().add_modifier(Modifier::ITALIC);
                    if let Some(color) = self.italic_color {
                        style = style.fg(color);
                    }
                    self.highlight_index.insert(HighlightRange::new(row, start, col + 1, style, HighlightType::Italic));
                }
            } else {
                *open = Some(col);
            }
            previous = Some(marker);
        }
    }
    pub(super) fn is_position_highlighted(&self, row: usize, col: usize) -> bool {
        self.highlight_index.get_row(row).iter().any(|h| col >= h.start_col && col < h.end_col && matches!(h.highlight_type, HighlightType::InlineCode | HighlightType::Link | HighlightType::Math))
    }

    pub fn clear_search_highlights(&mut self) {
        self.highlight_index.retain(|h| h.highlight_type != HighlightType::SearchMatch && h.highlight_type != HighlightType::SearchMatchCurrent);
        self.row_style_cache.borrow_mut().invalidate_all();
    }

    pub fn set_search_highlights(&mut self, matches: impl IntoIterator<Item = (usize, usize, usize)>, current_idx: usize, match_color: Color, current_color: Color) {
        self.clear_search_highlights();
        let active_rows = self.view_height.max(40);
        let active_start = self.scroll_offset.saturating_sub(active_rows);
        let active_end = self.scroll_offset.saturating_add(active_rows.saturating_mul(2));
        for (idx, (row, start_col, end_col)) in matches.into_iter().enumerate() {
            if row < active_start || row >= active_end {
                continue;
            }
            let is_current = idx == current_idx;
            let (color, highlight_type) = if is_current { (current_color, HighlightType::SearchMatchCurrent) } else { (match_color, HighlightType::SearchMatch) };
            self.highlight_index.insert(HighlightRange { row, start_col, end_col, style: Style::default().bg(color).fg(Color::Black), highlight_type, priority: 200 });
            self.row_style_cache.borrow_mut().invalidate_row(row);
        }
    }
}
