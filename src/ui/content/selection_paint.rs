//! Painting a text selection over rendered content: the read-only note and the live editor's rendered blocks.
//!
//! Selections are source ranges (`(line, column)`, end exclusive). A rendered row shows only some of its source
//! characters, so which cells are selected is decided by the row's own x -> source-column map (the one clicks use,
//! see `source_map`): a cell is selected when the source position under it lies inside the range. Rows of lines
//! strictly inside the range are selected whole. Only cells that show something are tinted (blank cells at the end
//! of a row stay as they are), and only the background changes, so syntax colours stay readable.
use super::*;
use crate::app::SourcePos;
use ratatui::buffer::Buffer;

/// Tint the cells of screen row `y`, columns `x0..x1`, that `selected` accepts. Cells after the last non-blank
/// one are left alone.
pub(super) fn tint_row(buffer: &mut Buffer, theme: &Theme, y: u16, x0: u16, x1: u16, selected: impl Fn(u16) -> bool) {
    let Some(last) = (x0..x1).rev().find(|&x| buffer.cell((x, y)).is_some_and(|cell| !cell.symbol().trim().is_empty())) else { return };
    for x in x0..=last {
        if selected(x) {
            if let Some(cell) = buffer.cell_mut((x, y)) {
                cell.set_bg(theme.selection);
            }
        }
    }
}

/// The first and last source line a content item shows.
fn item_lines(item: &ContentItem) -> (usize, usize) {
    let first = item.source_line();
    match item {
        ContentItem::MathBlock { end_line, .. } | ContentItem::Diagram { end_line, .. } => (first, (*end_line as usize).max(first)),
        _ => (first, first),
    }
}

/// Paint the note's selection over the items drawn this frame. `chunks[i]` is the rect of `visible[i]`; the
/// first item has its first `top_clip` rows scrolled off.
pub(super) fn paint_content_selection(f: &mut Frame, app: &App, visible: &[usize], chunks: &[Rect], top_clip: u16) {
    let Some((start, end)) = app.content_selection_range() else { return };
    let theme = &app.state.theme;
    for (position, &item_index) in visible.iter().enumerate() {
        let Some(&rect) = chunks.get(position) else { break };
        let Some(item) = app.document.content_items.get(item_index) else { continue };
        let (first, last) = item_lines(item);
        if last < start.0 || first > end.0 {
            continue;
        }
        let skipped = if position == 0 { usize::from(top_clip) } else { 0 };
        // Items that start and end on one line, on the first or last line of the range, are cut at the range's
        // columns; every other row inside the range is selected whole.
        let partial = first == last && (first == start.0 || first == end.0);
        let cells = if partial { crate::ui::content::view_selected_cells(app, item_index, rect.width, start, end) } else { None };
        for row in 0..rect.height {
            let mask = cells.as_ref().and_then(|cells| cells.get(skipped + usize::from(row)));
            if partial && mask.is_none() {
                continue;
            }
            tint_row(f.buffer_mut(), theme, rect.y + row, rect.x, rect.right(), |x| mask.is_none_or(|mask| mask.get(usize::from(x - rect.x)).copied().unwrap_or(false)));
        }
    }
}

/// Paint the live editor's selection over rendered block `model` (source line `block_start`) drawn into `area`
/// with its first `clip` rows scrolled off.
pub(super) fn paint_live_selection(f: &mut Frame, app: &App, rows: &[crate::editor::LiveRowTarget], block_start: usize, area: Rect, clip: usize) {
    let Some((start, end)) = app.editor.selected_range().filter(|(start, end)| start != end) else { return };
    let (start, end): (SourcePos, SourcePos) = ((start.row, start.col), (end.row, end.col));
    let theme = &app.state.theme;
    for row in 0..area.height {
        let Some(target) = rows.get(clip + usize::from(row)).or(rows.last()) else { return };
        let line = block_start + target.line;
        if line < start.0 || line > end.0 {
            continue;
        }
        let inside = |x: u16| {
            let col = target.map.col_at(usize::from(x - area.x)).unwrap_or(target.col);
            (start..end).contains(&(line, col))
        };
        if line > start.0 && line < end.0 {
            tint_row(f.buffer_mut(), theme, area.y + row, area.x, area.right(), |_| true);
        } else {
            tint_row(f.buffer_mut(), theme, area.y + row, area.x, area.right(), inside);
        }
    }
}
