//! Screen-row heights of content items, shared by the rendered note (`layout.rs`) and the live editor
//! (`live.rs`) so both lay out a block in exactly the rows its renderer draws.
use super::*;
use crate::app::{DocumentLinkRange, TableMetadata};

/// What an item's height depends on besides the item itself.
pub(super) struct ItemMetrics<'a> {
    pub(super) theme: &'a Theme,
    /// Width of the pane inside its border (items are drawn across all of it).
    pub(super) width: u16,
    /// No item is taller than the pane.
    pub(super) max_item_height: u16,
    pub(super) image_height: u16,
    pub(super) inline_image_height: u16,
    pub(super) document: &'a DocumentSnapshot,
    pub(super) tables: &'a [TableMetadata],
    pub(super) link_ranges: &'a [DocumentLinkRange],
    /// Headings H1-H3 are drawn as 2-3 row big text (Kitty text sizing); see `big_heading`.
    pub(super) big_headings: bool,
    /// Spaces after each blockquote bar (`content.blockquote_indent`).
    pub(super) quote_indent: usize,
}

/// Per-item render state the height also depends on.
#[derive(Clone, Copy, Default)]
pub(super) struct ItemExtras<'a> {
    pub(super) math: Option<&'a MathBlockRenderState>,
    pub(super) diagram: Option<&'a DiagramBlockState>,
    pub(super) highlight: Option<&'a Vec<Span<'static>>>,
    pub(super) details_open: bool,
}

impl ItemMetrics<'_> {
    fn available_width(&self) -> usize {
        self.width.saturating_sub(4) as usize
    }

    fn inline_image_count(&self, index: usize) -> usize {
        self.link_ranges.get(index).map_or(0, |range| range.image_count as usize)
    }

    /// Rows of word-wrapped prose `text` after a `prefix_len`-column prefix.
    pub(super) fn prose_height(&self, text: &str, prefix_len: usize) -> u16 {
        let available_width = self.available_width();
        if text.is_empty() || available_width == 0 {
            return 1;
        }
        let content_width = available_width.saturating_sub(prefix_len);
        if content_width == 0 {
            return 1;
        }
        let mut lines = 1u16;
        let mut current_line_width = 0usize;
        for word in text.split_whitespace() {
            let word_width = cell_visible_width(word);
            if current_line_width == 0 {
                if word_width > content_width {
                    lines += ((word_width - 1) / content_width) as u16;
                }
                current_line_width = word_width;
            } else if current_line_width + 1 + word_width <= content_width {
                current_line_width += 1 + word_width;
            } else {
                lines += 1;
                if word_width > content_width {
                    lines += ((word_width - 1) / content_width) as u16;
                }
                current_line_width = word_width.min(content_width);
            }
        }
        lines.min(self.max_item_height)
    }

    fn inline_math_height(&self, spans: Vec<Span<'_>>, states: &[InlineMathRenderState]) -> u16 {
        let wrapped = wrap_line_for_cursor(spans, (self.width as usize).saturating_sub(1), self.theme);
        inline_math_visual_height(&wrapped, states).min(self.max_item_height)
    }

    /// Text rows of a prose-like item (text line, task, callout header); 0 for every other kind.
    pub(super) fn text_height(&self, index: usize, item: &ContentItem, inline_math: &[InlineMathRenderState]) -> u16 {
        let theme = self.theme;
        match item {
            ContentItem::TextLine { range, callout, .. } => {
                let line = normalize_whitespace(self.document.slice(*range));
                if callout.is_some() || line.starts_with('>') {
                    if let Some(quote) = crate::core::markdown::quote_line(&line) {
                        if !inline_math.is_empty() || self.inline_image_count(index) == 0 {
                            // Measured from the very rows the renderer draws.
                            let draw = QuoteDraw { theme, callout: *callout, indent: self.quote_indent, available_width: (self.width as usize).saturating_sub(1), selected: None, validator: None::<fn(&str) -> bool>, math_states: inline_math };
                            let rows = draw.lines(&line, "  ", None).map_or(1, |rows| inline_math_visual_height(&rows, inline_math));
                            return rows.min(self.max_item_height);
                        }
                        let prose = inline_prose_text_with_math(quote.body, theme, inline_math);
                        return if prose.is_empty() { 0 } else { self.prose_height(&prose, 2 + quote.depth * (1 + self.quote_indent)) };
                    }
                }
                if self.big_headings && inline_math.is_empty() && self.inline_image_count(index) == 0 {
                    if let Some(plan) = big_heading::plan(&line, self.width, self.max_item_height) {
                        return plan.height();
                    }
                }
                let (prose_source, prefix_len) = unordered_list_parts(&line).map_or((line.as_str(), 4), |(indent, body)| (body, 4 + indent.len()));
                // Highlight markers and comments take no room once drawn.
                let visible = crate::core::annotations::may_have_annotations(prose_source).then(|| crate::core::annotations::visible_text(prose_source));
                let prose_source = visible.as_deref().unwrap_or(prose_source);
                if !inline_math.is_empty() {
                    let mut spans = vec![Span::raw("  ")];
                    if let Some((indent, body)) = unordered_list_parts(&line) {
                        if !indent.is_empty() {
                            spans.push(Span::raw(indent.to_string()));
                        }
                        spans.push(Span::raw("• "));
                        spans.extend(parse_inline_formatting_with_math::<fn(&str) -> bool>(body, theme, None, None, inline_math));
                    } else {
                        spans.extend(parse_inline_formatting_with_math::<fn(&str) -> bool>(&line, theme, None, None, inline_math));
                    }
                    return self.inline_math_height(spans, inline_math);
                }
                if self.inline_image_count(index) == 0 {
                    self.prose_height(&inline_math_layout_source(prose_source, inline_math), prefix_len)
                } else {
                    let prose = inline_prose_text_with_math(prose_source, theme, inline_math);
                    if prose.is_empty() {
                        0
                    } else {
                        self.prose_height(&prose, prefix_len)
                    }
                }
            }
            ContentItem::TaskItem { text, indent, .. } => {
                let text = self.document.slice(*text);
                if !inline_math.is_empty() {
                    let expanded = expand_tabs(text);
                    let mut spans = vec![Span::raw("  ")];
                    if *indent > 0 {
                        spans.push(Span::raw(task_tree_prefix(*indent as usize, false)));
                    }
                    spans.extend([Span::raw("["), Span::raw(" "), Span::raw("]"), Span::raw(" ")]);
                    spans.extend(parse_inline_formatting_with_math::<fn(&str) -> bool>(&expanded, theme, None, None, inline_math));
                    return self.inline_math_height(spans, inline_math);
                }
                if self.inline_image_count(index) == 0 {
                    let visible = crate::core::annotations::may_have_annotations(text).then(|| crate::core::annotations::visible_text(text));
                    self.prose_height(&inline_math_layout_source(visible.as_deref().unwrap_or(text), inline_math), 6 + *indent as usize)
                } else {
                    let prose = inline_prose_text_with_math(text, theme, inline_math);
                    self.prose_height(&prose, 6 + *indent as usize)
                }
            }
            ContentItem::Callout { range, .. } => callout_header_height(self.document.slice(*range), self.width, theme, self.quote_indent).min(self.max_item_height),
            _ => 0,
        }
    }

    /// Full screen rows of an item; `text_height` is what [`Self::text_height`] gave for it.
    pub(super) fn item_height(&self, index: usize, item: &ContentItem, text_height: u16, extras: ItemExtras<'_>) -> u16 {
        let theme = self.theme;
        match item {
            ContentItem::TextLine { .. } | ContentItem::TaskItem { .. } => {
                let inline_image_count = self.inline_image_count(index);
                if inline_image_count == 0 {
                    text_height
                } else {
                    text_height.saturating_add(inline_thumbnails_height(inline_image_count, self.width, self.inline_image_height))
                }
            }
            ContentItem::Callout { .. } => text_height,
            ContentItem::MathBlock { .. } => extras.math.map_or(3, MathBlockRenderState::height),
            ContentItem::Image { .. } => self.image_height,
            ContentItem::Diagram { range, .. } => diagram_block_height(extras.diagram, self.document.slice(*range), diagram_card_width(self.width)).min(self.max_item_height),
            ContentItem::CodeLine { range, .. } => code_line_height(self.document.slice(*range), extras.highlight, self.width, theme).min(self.max_item_height),
            ContentItem::CodeFence { .. } => 1u16,
            ContentItem::TableRow { cells, is_separator, table, .. } => {
                if *is_separator {
                    1u16
                } else {
                    let metadata = self.tables.get(*table as usize);
                    let column_widths = metadata.map_or(&[][..], |metadata| metadata.column_widths.as_ref());
                    let n = column_widths.len();
                    let overhead = 3 + 3 * n;
                    let budget = (self.width as usize).saturating_sub(overhead);
                    let natural: Vec<usize> = column_widths.iter().map(|width| *width as usize).collect();
                    let capped = cap_column_widths(&natural, budget);
                    let text_color = theme.content.text;
                    let row_lines = cells
                        .iter()
                        .enumerate()
                        .map(|(i, cell)| {
                            let w = capped.get(i).copied().unwrap_or(0);
                            let expanded = expand_tabs(self.document.slice(*cell));
                            let mut total: usize = 0;
                            for logical in split_cell_by_br(&expanded) {
                                let spans = parse_inline_formatting::<fn(&str) -> bool>(logical, theme, None, None);
                                total += distribute_spans_across_lines(spans, w, text_color).len();
                            }
                            total.max(1)
                        })
                        .max()
                        .unwrap_or(1)
                        .max(1);
                    (row_lines as u16).min(self.max_item_height)
                }
            }
            ContentItem::Details { content_lines, .. } => {
                if extras.details_open {
                    1 + content_lines.len() as u16
                } else {
                    1u16
                }
            }
            ContentItem::FrontmatterLine { .. } => 1u16,
            ContentItem::FrontmatterDelimiter { .. } => 1u16,
            ContentItem::TagBadges => 2u16, // 1 line padding + 1 line for tags
        }
    }
}
