//! Drawing highlights' companions: the comment box, the comment popover and the "Highlights" list that replaces
//! the outline pane (like Preview's "Highlights and Notes" sidebar). Highlighted text itself is drawn by the note
//! renderers (`content::inline`), the raw editor (`editor::annotation_highlights`) and the live editor (both).
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::panel::{panel_surface, render_panel, PanelFrame, SurfaceKind};
use crate::app::{App, CommentTarget, Focus, HighlightColor, Mode};
use crate::core::annotations::COMMENT_MARKER;

/// The palette colour itself, for swatches and borders.
fn swatch(color: HighlightColor) -> ratatui::style::Color {
    let (r, g, b) = color.rgb();
    ratatui::style::Color::Rgb(r, g, b)
}

/// `text` cut to `width` cells, with `…` when it was longer.
fn fit(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}

/// `text` wrapped into rows of at most `width` cells (line breaks kept, long words broken). Each row is
/// `(first char index, text)`; an empty text is one empty row.
pub(crate) fn wrap_rows(text: &str, width: usize) -> Vec<(usize, String)> {
    let width = width.max(1);
    let mut rows = Vec::new();
    let mut index = 0;
    for line in text.split('\n') {
        let mut row = String::new();
        let mut row_start = index;
        let mut used = 0;
        for ch in line.chars() {
            let w = ch.width().unwrap_or(0);
            if used + w > width && !row.is_empty() {
                // Break at the last space of the row when there is one.
                if let Some(space) = row.rfind(' ').filter(|space| *space > 0) {
                    let tail = row[space + 1..].to_string();
                    row.truncate(space + 1);
                    let kept = row.chars().count();
                    rows.push((row_start, std::mem::take(&mut row)));
                    row_start += kept;
                    used = tail.width();
                    row = tail;
                } else {
                    let kept = row.chars().count();
                    rows.push((row_start, std::mem::take(&mut row)));
                    row_start += kept;
                    used = 0;
                }
            }
            row.push(ch);
            used += w;
            index += 1;
        }
        rows.push((row_start, row));
        index += 1;
    }
    rows
}

/// The comment box, centred: what is being commented, the text being typed (wrapped, cursor shown) and the keys.
pub fn render_comment_dialog(f: &mut Frame, app: &mut App) {
    let screen = f.area();
    let theme = app.state.theme.clone();
    let Some(dialog) = app.document.annotations.dialog.clone() else { return };
    let width = 64.min(screen.width.saturating_sub(4));
    let height = 14.min(screen.height.saturating_sub(2));
    if width < 20 || height < 7 {
        return;
    }
    let area = Rect::new(screen.x + (screen.width - width) / 2, screen.y + (screen.height - height) / 2, width, height);
    let (title, color, quoted) = match dialog.target {
        CommentTarget::NewHighlight { start, end, color } => (" Highlight and comment ", color, app.annotation_range_excerpt(start, end)),
        CommentTarget::Existing(annotation) => {
            let color = app.resolve_annotation(annotation).map_or(HighlightColor::Yellow, |(_, found)| found.color);
            let quoted = app.annotation_entries().into_iter().find(|entry| entry.annotation == annotation).map(|entry| entry.text).unwrap_or_default();
            (" Comment ", color, quoted)
        }
    };
    f.render_widget(Clear, area);
    let block = Block::default().title(Span::styled(title, Style::default().fg(theme.primary).add_modifier(Modifier::BOLD))).borders(Borders::ALL).border_style(Style::default().fg(swatch(color))).style(Style::default().bg(theme.background_secondary));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let text_width = inner.width.saturating_sub(2) as usize;
    let quote = Line::from(vec![Span::styled("▌", Style::default().fg(swatch(color))), Span::styled(fit(&quoted, text_width.saturating_sub(1)), Style::default().fg(theme.muted).add_modifier(Modifier::ITALIC))]);
    f.render_widget(Paragraph::new(quote), Rect::new(inner.x + 1, inner.y, inner.width.saturating_sub(2), 1));
    let text_area = Rect::new(inner.x + 1, inner.y + 2, inner.width.saturating_sub(2), inner.height.saturating_sub(4));
    let rows = wrap_rows(&dialog.text, text_width);
    let cursor_row = rows.iter().rposition(|(start, _)| *start <= dialog.cursor).unwrap_or(0);
    let visible = text_area.height as usize;
    let mut scroll = dialog.scroll.min(rows.len().saturating_sub(1));
    if cursor_row < scroll {
        scroll = cursor_row;
    } else if visible > 0 && cursor_row >= scroll + visible {
        scroll = cursor_row + 1 - visible;
    }
    if let Some(open) = app.document.annotations.dialog.as_mut() {
        open.scroll = scroll;
    }
    let text_style = Style::default().fg(theme.foreground).bg(theme.background);
    f.render_widget(Paragraph::new("").style(text_style), text_area);
    for (offset, (start, row)) in rows.iter().enumerate().skip(scroll).take(visible) {
        let y = text_area.y + (offset - scroll) as u16;
        let mut spans = Vec::new();
        if offset == cursor_row {
            let col = dialog.cursor - start;
            let before: String = row.chars().take(col).collect();
            let at: String = row.chars().nth(col).map_or_else(|| " ".to_string(), |ch| ch.to_string());
            let after: String = row.chars().skip(col + 1).collect();
            spans.push(Span::styled(before, text_style));
            spans.push(Span::styled(at, Style::default().fg(theme.background).bg(theme.cursor)));
            spans.push(Span::styled(after, text_style));
        } else {
            spans.push(Span::styled(row.clone(), text_style));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), Rect::new(text_area.x, y, text_area.width, 1));
    }
    if dialog.text.is_empty() {
        let hint = Span::styled(" Write a comment…", Style::default().fg(theme.muted).bg(theme.background));
        f.render_widget(Paragraph::new(Line::from(hint)), Rect::new(text_area.x + 1, text_area.y, text_area.width.saturating_sub(1), 1));
    }
    let keys = Line::from(Span::styled(fit("Enter save · Alt+Enter / Ctrl+J new line · Esc cancel", text_width), Style::default().fg(theme.muted)));
    f.render_widget(Paragraph::new(keys), Rect::new(inner.x + 1, inner.bottom().saturating_sub(1), inner.width.saturating_sub(2), 1));
}

/// Remember where comment markers were drawn in the note and the editor this frame (they become hand-cursor
/// regions that open the popover). Run after the panes and before any overlay is drawn on top.
pub fn record_comment_markers(f: &mut Frame, app: &mut App) {
    app.document.annotations.marker_cells.clear();
    if !app.annotations_available() || app.state.dialog != crate::app::DialogState::None {
        return;
    }
    let (area, editor) = if app.editor.mode == Mode::Edit { (app.editor.editor_area, true) } else { (app.state.content_area, false) };
    let area = area.intersection(f.area());
    let buffer = f.buffer_mut();
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            if buffer[(x, y)].symbol() == COMMENT_MARKER {
                app.document.annotations.marker_cells.push(((x, y), editor));
            }
        }
    }
}

/// Rows of a popover showing `comment` at most `width` cells wide (border included).
fn popover_rows(comment: &str, width: u16) -> Vec<String> {
    wrap_rows(comment, width.saturating_sub(4) as usize).into_iter().map(|(_, row)| row).collect()
}

/// The comment of the highlight under the popover, hanging below its marker (above when there is no room).
pub fn render_annotation_popover(f: &mut Frame, app: &mut App) {
    let Some(popover) = app.document.annotations.popover.clone() else { return };
    let Some((line, found)) = app.resolve_annotation(popover.annotation).filter(|_| popover.note == app.document.active_note_id) else {
        app.close_annotation_popover();
        return;
    };
    let Some(comment) = found.comment_text(&line) else {
        app.close_annotation_popover();
        return;
    };
    let theme = &app.state.theme;
    let screen = f.area();
    let longest = comment.split('\n').map(UnicodeWidthStr::width).max().unwrap_or(0) as u16;
    let width = (longest + 4).clamp(16, 52).min(screen.width);
    let rows = popover_rows(&comment, width);
    let max_rows = screen.height.saturating_sub(4).clamp(1, 12);
    let shown = (rows.len() as u16).min(max_rows);
    let height = shown + 2;
    let (ax, ay) = popover.anchor;
    let below = ay.saturating_add(1);
    let y = if below + height <= screen.bottom() { below } else { ay.saturating_sub(height).max(screen.y) };
    let x = ax.saturating_sub(2).min(screen.right().saturating_sub(width)).max(screen.x);
    let area = Rect::new(x, y, width, height);
    let scroll = popover.scroll.min((rows.len() as u16).saturating_sub(shown));
    f.render_widget(Clear, area);
    let more = (rows.len() as u16) > shown;
    let title = format!(" {COMMENT_MARKER} Comment ");
    let mut block = Block::default().title(Span::styled(title, Style::default().fg(theme.foreground).add_modifier(Modifier::BOLD))).borders(Borders::ALL).border_style(Style::default().fg(swatch(found.color))).style(Style::default().bg(theme.background_secondary));
    if more {
        let position = format!(" {}/{} ", scroll + shown, rows.len());
        block = block.title_bottom(Line::from(Span::styled(position, Style::default().fg(theme.muted))).right_aligned());
    }
    let inner = block.inner(area);
    f.render_widget(block, area);
    let lines: Vec<Line> = rows.iter().skip(scroll as usize).take(shown as usize).map(|row| Line::from(Span::styled(row.clone(), Style::default().fg(theme.foreground)))).collect();
    f.render_widget(Paragraph::new(lines), Rect::new(inner.x + 1, inner.y, inner.width.saturating_sub(2), inner.height));
    if let Some(open) = app.document.annotations.popover.as_mut() {
        open.area = area;
        open.scroll = scroll;
    }
}

/// The "Highlights" list in the outline pane: one row per highlight in document order (colour swatch, text,
/// comment). Returns the pane's area.
pub fn render_annotation_list(f: &mut Frame, app: &mut App, area: Rect) -> Rect {
    let entries = app.annotation_entries();
    let theme = app.state.theme.clone();
    let focused = app.state.focus == Focus::Outline && app.editor.mode == Mode::Normal;
    let title = format!(" Highlights ({}) ", entries.len());
    let frame = PanelFrame { style: app.state.config.style, theme: &theme, title, focused, accent: theme.primary, surface: panel_surface(&app.state.config, &theme, SurfaceKind::Side) };
    let inner = render_panel(f, &frame, area);
    app.document.annotations.list_rects.clear();
    if inner.width == 0 || inner.height == 0 {
        return area;
    }
    if entries.is_empty() {
        let hint = super::annotations::wrap_rows("No highlights yet. Select text, then right-click or press the highlight key.", inner.width.saturating_sub(1) as usize);
        let lines: Vec<Line> = hint.into_iter().map(|(_, row)| Line::from(Span::styled(row, Style::default().fg(theme.muted)))).collect();
        f.render_widget(Paragraph::new(lines), inner);
        return area;
    }
    let len = entries.len();
    let selected = app.document.annotations.list_state.selected().map(|index| index.min(len - 1));
    app.document.annotations.list_state.select(selected);
    let height = inner.height as usize;
    let mut offset = app.document.annotations.list_state.offset().min(len.saturating_sub(1));
    if let Some(selected) = selected {
        if selected < offset {
            offset = selected;
        } else if selected >= offset + height {
            offset = selected + 1 - height;
        }
    }
    *app.document.annotations.list_state.offset_mut() = offset;
    let width = inner.width as usize;
    for (row, (index, entry)) in entries.iter().enumerate().skip(offset).take(height).enumerate() {
        let rect = Rect::new(inner.x, inner.y + row as u16, inner.width, 1);
        let is_selected = selected == Some(index);
        let base = if is_selected && app.editor.mode == Mode::Normal { Style::default().bg(theme.selection).add_modifier(Modifier::BOLD) } else { Style::default() };
        let mut spans = vec![Span::styled("▌", base.fg(swatch(entry.color))), Span::styled(" ", base)];
        let text_width = width.saturating_sub(2);
        let comment = entry.comment.as_deref().map(|comment| comment.replace('\n', " "));
        let text_room = if comment.is_some() { (text_width * 3 / 5).max(text_width.min(8)) } else { text_width };
        let text = fit(&entry.text, text_room);
        let used = text.width();
        spans.push(Span::styled(text, base.fg(theme.foreground)));
        if let Some(comment) = comment {
            let room = text_width.saturating_sub(used + 3);
            if room > 0 {
                spans.push(Span::styled(format!("  {COMMENT_MARKER}"), base.fg(theme.muted)));
                spans.push(Span::styled(fit(&format!(" {comment}"), room), base.fg(theme.muted).add_modifier(Modifier::ITALIC)));
            }
        }
        f.render_widget(Paragraph::new(Line::from(spans)).style(base), rect);
        app.document.annotations.list_rects.push((index, rect));
    }
    super::scroll::render_vertical_scrollbar(f, &theme, area, inner, len, offset, height);
    area
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_wrap_at_spaces_and_keep_line_breaks() {
        let rows = wrap_rows("one two three\nfour", 8);
        assert_eq!(rows.iter().map(|(_, row)| row.as_str()).collect::<Vec<_>>(), ["one two ", "three", "four"]);
        assert_eq!(rows.iter().map(|(start, _)| *start).collect::<Vec<_>>(), [0, 8, 14]);
        assert_eq!(wrap_rows("", 5), [(0, String::new())]);
        assert_eq!(wrap_rows("abcdefghij", 4).len(), 3, "a long word is broken");
    }
}
