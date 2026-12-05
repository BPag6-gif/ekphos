//! The one dropdown widget: right-click menus and the menu bar both draw their popups through it.
//!
//! A popup is a list of [`DropdownRow`]s. [`dropdown_size`] says how big it wants to be, [`row_rects`] lays the rows
//! that fit inside a (possibly clamped, hence scrolled) popup area, and [`draw_dropdown`] paints it. Rows are plain
//! data (label, shortcut hint, checkmark, mnemonic, disabled, separator, submenu arrow); what choosing one does is
//! the caller's business.
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};
use unicode_width::UnicodeWidthStr;

use crate::app::HighlightColor;
use crate::config::Theme;

/// What a row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Item,
    /// A dim line between groups; never selectable.
    Separator,
    /// Opens a submenu (drawn with a `›` at the right edge).
    Submenu,
}

/// One row of a popup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropdownRow {
    pub label: String,
    /// Right-aligned shortcut text.
    pub hint: Option<String>,
    pub kind: RowKind,
    /// A disabled row is dimmed and cannot be chosen.
    pub enabled: bool,
    /// `Some` reserves a check column for the whole popup; `Some(true)` draws the mark.
    pub checked: Option<bool>,
    /// Index (in characters) of the label's mnemonic letter, which is underlined.
    pub mnemonic: Option<usize>,
    /// A colour swatch drawn before the label (highlight colours).
    pub swatch: Option<HighlightColor>,
    /// Drawn in the error colour (Delete).
    pub danger: bool,
}

impl DropdownRow {
    pub fn item(label: impl Into<String>) -> Self {
        Self { label: label.into(), hint: None, kind: RowKind::Item, enabled: true, checked: None, mnemonic: None, swatch: None, danger: false }
    }

    pub fn separator() -> Self {
        Self { kind: RowKind::Separator, ..Self::item("") }
    }

    /// Whether the keyboard and the pointer can land on this row.
    pub fn is_selectable(&self) -> bool {
        self.kind != RowKind::Separator && self.enabled
    }
}

/// Columns of blank space inside the border, each side of a row.
const PADDING: u16 = 1;
/// Columns between a label and its shortcut hint.
const HINT_GAP: usize = 3;
/// Width of the check column (mark and a space).
const CHECK_WIDTH: usize = 2;
/// Width of a swatch (block and a space).
const SWATCH_WIDTH: usize = 2;
/// Width the submenu arrow needs (a space and the arrow).
const ARROW_WIDTH: usize = 2;

fn has_check_column(rows: &[DropdownRow]) -> bool {
    rows.iter().any(|row| row.checked.is_some())
}

/// The width of a row's content without padding.
fn content_width(row: &DropdownRow, check_column: bool) -> usize {
    if row.kind == RowKind::Separator {
        return 0;
    }
    let mut width = UnicodeWidthStr::width(row.label.as_str());
    if check_column {
        width += CHECK_WIDTH;
    }
    if row.swatch.is_some() {
        width += SWATCH_WIDTH;
    }
    if let Some(hint) = &row.hint {
        width += HINT_GAP + UnicodeWidthStr::width(hint.as_str());
    }
    if row.kind == RowKind::Submenu {
        width += ARROW_WIDTH;
    }
    width
}

/// Outer size (border included) of a popup showing `rows`.
pub fn dropdown_size(rows: &[DropdownRow]) -> (u16, u16) {
    let check_column = has_check_column(rows);
    let widest = rows.iter().map(|row| content_width(row, check_column)).max().unwrap_or(0) as u16;
    (widest + 2 * PADDING + 2, rows.len() as u16 + 2)
}

/// How many rows fit inside a popup of `area` (the border takes two lines).
pub fn visible_rows(area: Rect) -> usize {
    area.height.saturating_sub(2) as usize
}

/// The screen rect of each row that is shown in `area`, scrolled by `scroll`: `(row index, rect)`.
pub fn row_rects(area: Rect, row_count: usize, scroll: usize) -> Vec<(usize, Rect)> {
    let inner_width = area.width.saturating_sub(2);
    let shown = visible_rows(area).min(row_count.saturating_sub(scroll));
    (0..shown).map(|offset| (scroll + offset, Rect::new(area.x + 1, area.y + 1 + offset as u16, inner_width, 1))).collect()
}

/// Draw the popup into `area`. `rects` are the rows laid out by [`row_rects`] for the same `scroll`; `selected` is
/// the highlighted row (an index into `rows`). A scrolled popup shows `▲` / `▼` in its border.
pub fn draw_dropdown(f: &mut Frame, theme: &Theme, area: Rect, rows: &[DropdownRow], rects: &[(usize, Rect)], selected: Option<usize>, scroll: usize) {
    f.render_widget(Clear, area);
    let block = Block::default().borders(Borders::ALL).border_style(Style::default().fg(theme.border)).style(Style::default().bg(theme.background_secondary));
    f.render_widget(block, area);
    let check_column = has_check_column(rows);
    for &(index, rect) in rects {
        let Some(row) = rows.get(index) else { continue };
        if row.kind == RowKind::Separator {
            let rule = "─".repeat(rect.width as usize);
            f.render_widget(Paragraph::new(rule).style(Style::default().fg(theme.border).bg(theme.background_secondary)), rect);
            continue;
        }
        let is_selected = selected == Some(index);
        let base = if is_selected {
            Style::default().fg(theme.background).bg(theme.primary).add_modifier(Modifier::BOLD)
        } else if !row.enabled {
            Style::default().fg(theme.muted).bg(theme.background_secondary)
        } else if row.danger {
            Style::default().fg(theme.error).bg(theme.background_secondary)
        } else {
            Style::default().fg(theme.foreground).bg(theme.background_secondary)
        };
        let hint_style = if is_selected { base } else { Style::default().fg(theme.muted).bg(theme.background_secondary) };
        let mut spans = vec![Span::styled(" ", base)];
        let mut used = 1usize;
        if check_column {
            let mark = if row.checked == Some(true) { "✓ " } else { "  " };
            spans.push(Span::styled(mark, base));
            used += CHECK_WIDTH;
        }
        if let Some(color) = row.swatch {
            let (r, g, b) = color.rgb();
            spans.push(Span::styled("■ ", base.fg(ratatui::style::Color::Rgb(r, g, b))));
            used += SWATCH_WIDTH;
        }
        let mnemonic_style = base.add_modifier(Modifier::UNDERLINED);
        for (position, character) in row.label.chars().enumerate() {
            let style = if row.mnemonic == Some(position) { mnemonic_style } else { base };
            spans.push(Span::styled(character.to_string(), style));
        }
        used += UnicodeWidthStr::width(row.label.as_str());
        let width = rect.width as usize;
        let tail = match (&row.hint, row.kind) {
            (_, RowKind::Submenu) => Some(("›".to_string(), base)),
            (Some(hint), _) => Some((hint.clone(), hint_style)),
            _ => None,
        };
        match tail {
            Some((text, style)) => {
                let tail_width = UnicodeWidthStr::width(text.as_str());
                let gap = width.saturating_sub(used + tail_width + PADDING as usize);
                spans.push(Span::styled(" ".repeat(gap), base));
                spans.push(Span::styled(text, style));
                spans.push(Span::styled(" ".repeat(width.saturating_sub(used + gap + tail_width)), base));
            }
            None => spans.push(Span::styled(" ".repeat(width.saturating_sub(used)), base)),
        }
        f.render_widget(Paragraph::new(Line::from(spans)).style(base), rect);
    }
    let border = Style::default().fg(theme.muted).bg(theme.background_secondary);
    if scroll > 0 && area.width > 2 {
        f.render_widget(Paragraph::new("▲").style(border), Rect::new(area.right() - 2, area.y, 1, 1));
    }
    if scroll + visible_rows(area) < rows.len() && area.width > 2 && area.height > 1 {
        f.render_widget(Paragraph::new("▼").style(border), Rect::new(area.right() - 2, area.bottom() - 1, 1, 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};

    fn rows() -> Vec<DropdownRow> {
        vec![
            DropdownRow { checked: Some(true), mnemonic: Some(0), ..DropdownRow::item("Sidebar") },
            DropdownRow { hint: Some("Ctrl+O".to_string()), checked: Some(false), ..DropdownRow::item("Outline") },
            DropdownRow::separator(),
            DropdownRow { kind: RowKind::Submenu, checked: Some(false), ..DropdownRow::item("Theme") },
            DropdownRow { enabled: false, checked: Some(false), ..DropdownRow::item("Save") },
        ]
    }

    #[test]
    fn size_covers_check_column_label_hint_and_arrow() {
        let (width, height) = dropdown_size(&rows());
        // check column (2) + widest label/hint row ("Outline" + gap + "Ctrl+O") + padding and border.
        assert_eq!(width as usize, CHECK_WIDTH + "Outline".len() + HINT_GAP + "Ctrl+O".len() + 2 * PADDING as usize + 2);
        assert_eq!(height, 7);
        assert_eq!(dropdown_size(&[]), (4, 2));
    }

    #[test]
    fn rows_are_clipped_and_scrolled_to_the_area() {
        let area = Rect::new(2, 1, 20, 5);
        let rects = row_rects(area, 10, 0);
        assert_eq!(rects.iter().map(|(index, _)| *index).collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(rects[0].1, Rect::new(3, 2, 18, 1));
        assert_eq!(row_rects(area, 10, 4).iter().map(|(index, _)| *index).collect::<Vec<_>>(), [4, 5, 6]);
        assert_eq!(row_rects(area, 5, 4).iter().map(|(index, _)| *index).collect::<Vec<_>>(), [4], "no rows past the end");
    }

    #[test]
    fn the_popup_draws_ticks_hints_arrows_separators_and_dims_disabled_rows() {
        let mut terminal = Terminal::new(TestBackend::new(30, 9)).unwrap();
        let theme = crate::config::Theme::default();
        let rows = rows();
        let (width, height) = dropdown_size(&rows);
        let area = Rect::new(1, 1, width, height);
        let rects = row_rects(area, rows.len(), 0);
        terminal.draw(|frame| draw_dropdown(frame, &theme, area, &rows, &rects, Some(0), 0)).unwrap();
        let buffer = terminal.backend().buffer();
        let line = |y: u16| (0..30).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>();
        assert!(line(2).contains("✓ Sidebar"), "{:?}", line(2));
        assert!(buffer[(5, 2)].modifier.contains(ratatui::style::Modifier::UNDERLINED), "the mnemonic is underlined");
        assert!(line(3).contains("Outline") && line(3).trim_end().trim_end_matches('│').trim_end().ends_with("Ctrl+O"), "{:?}", line(3));
        assert!(line(4).contains("────"), "separator: {:?}", line(4));
        assert!(line(5).contains("Theme") && line(5).trim_end().trim_end_matches('│').trim_end().ends_with('›'), "{:?}", line(5));
        assert_eq!(buffer[(5, 6)].fg, theme.muted, "a disabled row is dimmed");
        assert_eq!(buffer[(5, 2)].bg, theme.primary, "the selected row is highlighted");
    }
}
