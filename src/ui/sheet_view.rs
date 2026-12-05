//! The spreadsheet grid: the address and content bar, column letters over a row-number gutter, the cells with
//! a cursor and a selected range, and a row of sheet tabs. Only the cells on screen are laid out, so a sheet of
//! a hundred thousand rows costs the same as one of ten. The look follows maaslalani/sheets (see `crate::sheet`).
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

use super::panel::{panel_surface, render_panel, PanelFrame, SurfaceKind};
use super::row_viewport::{self, RowViewport};
use crate::app::{App, DrawnColumn, Focus, Lines, SheetGeometry};
use crate::config::Theme;
use crate::sheet::{column_label, text_width, truncate, CellRange, CellValue, SheetData};

const SEPARATOR: &str = "│";

#[cfg(test)]
thread_local! {
    /// Cells laid out since the thread started: proves a frame touches only the cells on screen.
    pub(crate) static CELLS_DRAWN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The rows of the view: the bar, the column letters, the cells and (with several sheets) the tabs.
struct Layout {
    bar: Rect,
    header: Rect,
    body: Rect,
    tabs: Option<Rect>,
}

fn layout(inner: Rect, with_tabs: bool) -> Layout {
    let tabs_height = u16::from(with_tabs);
    Layout { bar: Rect::new(inner.x, inner.y, inner.width, 1), header: Rect::new(inner.x, inner.y + 1, inner.width, 1), body: Rect::new(inner.x, inner.y + 2, inner.width, inner.height.saturating_sub(2 + tabs_height)), tabs: with_tabs.then(|| Rect::new(inner.x, inner.bottom() - 1, inner.width, 1)) }
}

pub fn render_sheet_view(frame: &mut Frame, app: &mut App, area: Rect) {
    app.state.content_area = area;
    app.editor.editor_area = area; // where the find box is drawn
    let theme = app.state.theme.clone();
    let file_name = app.current_note().and_then(|note| note.file_path.as_ref()).and_then(|path| path.file_name()).map_or_else(|| "Spreadsheet".to_string(), |name| name.to_string_lossy().to_string());
    let panel = PanelFrame { style: app.state.config.style, theme: &theme, title: format!(" {file_name} "), focused: app.state.focus == Focus::Content, accent: theme.primary, surface: panel_surface(&app.state.config, &theme, SurfaceKind::Content) };
    let inner = render_panel(frame, &panel, area);
    app.structured.sheet.view = SheetGeometry::default();
    let muted = Style::default().fg(theme.muted);
    if inner.width < 12 || inner.height < 4 {
        frame.render_widget(Paragraph::new("Terminal too small for this spreadsheet").style(muted), inner);
        return;
    }
    if let Some(error) = app.structured.sheet.error.clone() {
        let lines = vec![Line::from(Span::styled("Could not open this spreadsheet", Style::default().fg(theme.error).add_modifier(Modifier::BOLD))), Line::from(Span::styled(error, muted))];
        frame.render_widget(Paragraph::new(lines).wrap(ratatui::widgets::Wrap { trim: false }), inner);
        return;
    }
    let Some(workbook) = app.structured.sheet.workbook.clone() else {
        let message = if app.structured.sheet.loading { "Loading spreadsheet…" } else { "No spreadsheet" };
        frame.render_widget(Paragraph::new(message).alignment(ratatui::layout::Alignment::Center).style(muted), Rect::new(inner.x, inner.y + inner.height / 2, inner.width, 1));
        return;
    };
    let active = app.structured.sheet.active.min(workbook.sheets.len().saturating_sub(1));
    let Some(sheet) = workbook.sheets.get(active) else {
        return;
    };
    let rows = layout(inner, workbook.sheets.len() > 1);
    let rows_visible = usize::from(rows.body.height);
    let digits = sheet.row_count().max(1).to_string().len() as u16;
    let gutter_width = digits + 2;
    let columns_x = inner.x + gutter_width;
    let columns_width = inner.width.saturating_sub(gutter_width);

    // The wheel notches that arrived since the last frame move the viewport, through the shared scroll code.
    let state = &mut app.structured.sheet;
    state.view.rows_visible = rows_visible;
    let cursor = state.cursor_mut();
    cursor.top = row_viewport::settle(&Lines(sheet.row_count()), RowViewport::at(cursor.top)).top;
    cursor.left = cursor.left.min(sheet.column_count().saturating_sub(1));
    let (top, left) = (cursor.top, cursor.left);
    let (mut top, mut left) = (top, left);
    if let Some(delta) = state.wheel.take() {
        top = row_viewport::apply_wheel(&Lines(sheet.row_count()), RowViewport::at(top), delta, rows_visible.max(1)).top;
    }
    if let Some(delta) = state.wheel_columns.take() {
        left = row_viewport::apply_wheel(&Lines(sheet.column_count()), RowViewport::at(left), delta, columns_that_fit_at_end(sheet, columns_width)).top;
    }
    let cursor = state.cursor_mut();
    cursor.top = top;
    cursor.left = left;
    let cursor = *cursor;

    // Which columns are on screen: from the first visible one until the width runs out (the last may be cut).
    let mut drawn = Vec::new();
    let mut x = columns_x;
    for column in left..sheet.column_count() {
        let remaining = (columns_x + columns_width).saturating_sub(x);
        if remaining < 4 {
            break;
        }
        let width = sheet.drawn_width(column).min(remaining);
        drawn.push(DrawnColumn { column, x, width });
        x += width;
    }
    state.view = SheetGeometry { body: Rect::new(columns_x, rows.body.y, columns_width, rows.body.height), header_row: rows.header.y, gutter_width, columns: drawn.clone(), tab_rects: Vec::new(), rows_visible, width_visible: columns_width };

    let range = cursor.range();
    let selecting = !range.is_single();
    frame.render_widget(Paragraph::new(bar_line(&theme, sheet, cursor.row, cursor.column, range, selecting, rows.bar.width)), rows.bar);
    frame.render_widget(Paragraph::new(header_line(&theme, sheet, &drawn, gutter_width, cursor.column, range, selecting)), rows.header);
    if sheet.row_count() == 0 {
        frame.render_widget(Paragraph::new("This sheet is empty").style(muted), Rect::new(rows.body.x + gutter_width, rows.body.y, rows.body.width.saturating_sub(gutter_width), 1));
    }
    let lines: Vec<Line> = (0..rows_visible).filter(|offset| top + offset < sheet.row_count()).map(|offset| row_line(&theme, sheet, top + offset, &drawn, gutter_width, (cursor.row, cursor.column), range, selecting)).collect();
    frame.render_widget(Paragraph::new(lines), rows.body);
    row_viewport::render_scrollbar(frame, &theme, area, rows.body, &Lines(sheet.row_count()), RowViewport::at(top), rows_visible.max(1));
    if let Some(tabs) = rows.tabs {
        let (line, rects) = tabs_line(&theme, &workbook.sheets, active, tabs);
        frame.render_widget(Paragraph::new(line), tabs);
        app.structured.sheet.view.tab_rects = rects;
    }
}

/// How many columns fit when the last one sits at the right edge (the furthest the wheel scrolls sideways).
fn columns_that_fit_at_end(sheet: &SheetData, width: u16) -> usize {
    let mut used = 0u16;
    let mut count = 0;
    for column in (0..sheet.column_count()).rev() {
        used = used.saturating_add(sheet.drawn_width(column));
        if used > width && count > 0 {
            break;
        }
        count += 1;
    }
    count.max(1)
}

/// `text` as exactly `width` cells, cut with `…` when too long and padded on the side away from `right`.
fn fit_cell(text: &str, width: usize, right: bool) -> String {
    let text = truncate(text, width);
    let padding = " ".repeat(width.saturating_sub(text_width(&text)));
    if right {
        format!("{padding}{text}")
    } else {
        format!("{text}{padding}")
    }
}

fn centered(text: &str, width: usize) -> String {
    let text = truncate(text, width);
    let space = width.saturating_sub(text_width(&text));
    format!("{}{text}{}", " ".repeat(space / 2), " ".repeat(space - space / 2))
}

fn bar_line<'a>(theme: &Theme, sheet: &SheetData, row: usize, column: usize, range: CellRange, selecting: bool, width: u16) -> Line<'a> {
    let address = if selecting { range.label() } else { crate::sheet::address(row, column) };
    let badge = format!(" {address} ");
    let (content, content_style) = if selecting { (format!("{} × {} cells", range.bottom - range.top + 1, range.right - range.left + 1), Style::default().fg(theme.muted)) } else { (sheet.raw(row, column).replace(['\n', '\r', '\t'], " "), Style::default().fg(theme.foreground)) };
    let size = format!(" {}×{} ", sheet.row_count(), sheet.column_count());
    let room = usize::from(width).saturating_sub(text_width(&badge) + text_width(&size) + 2);
    let content = truncate(&content, room);
    let filler = " ".repeat(room.saturating_sub(text_width(&content)));
    Line::from(vec![Span::styled(badge, Style::default().fg(theme.background).bg(theme.primary).add_modifier(Modifier::BOLD)), Span::styled(format!(" {content}{filler} "), content_style), Span::styled(size, Style::default().fg(theme.muted))])
}

fn header_line<'a>(theme: &Theme, sheet: &SheetData, columns: &[DrawnColumn], gutter_width: u16, cursor_column: usize, range: CellRange, selecting: bool) -> Line<'a> {
    let plain = Style::default().fg(theme.info).add_modifier(Modifier::BOLD);
    let active = Style::default().fg(theme.primary).bg(theme.selection).add_modifier(Modifier::BOLD);
    let mut spans = vec![Span::raw(" ".repeat(usize::from(gutter_width)))];
    for drawn in columns {
        let width = usize::from(sheet.width_of(drawn.column)).min(usize::from(drawn.width).saturating_sub(1));
        let in_range = if selecting { (range.left..=range.right).contains(&drawn.column) } else { drawn.column == cursor_column };
        spans.push(Span::styled(format!(" {}", centered(&column_label(drawn.column), width)), if in_range { active } else { plain }));
        if usize::from(drawn.width) > usize::from(sheet.width_of(drawn.column)) + 1 {
            spans.push(Span::raw(" "));
        }
    }
    Line::from(spans)
}

#[allow(clippy::too_many_arguments)]
fn row_line<'a>(theme: &Theme, sheet: &SheetData, row: usize, columns: &[DrawnColumn], gutter_width: u16, cursor: (usize, usize), range: CellRange, selecting: bool) -> Line<'a> {
    let number_width = usize::from(gutter_width).saturating_sub(2);
    let row_active = if selecting { (range.top..=range.bottom).contains(&row) } else { cursor.0 == row };
    let gutter_style = if row_active { Style::default().fg(theme.primary).bg(theme.selection).add_modifier(Modifier::BOLD) } else { Style::default().fg(theme.muted) };
    let mut spans = vec![Span::styled(format!(" {:>number_width$}", row + 1), gutter_style), Span::styled(SEPARATOR, Style::default().fg(theme.muted))];
    for drawn in columns {
        let cell = sheet.cell(row, drawn.column);
        #[cfg(test)]
        CELLS_DRAWN.with(|count| count.set(count.get() + 1));
        let full = usize::from(drawn.width) > usize::from(sheet.width_of(drawn.column)) + 1;
        let width = usize::from(sheet.width_of(drawn.column)).min(usize::from(drawn.width).saturating_sub(1));
        let text = fit_cell(&cell.display(), width, cell.is_right_aligned());
        let style = if (row, drawn.column) == cursor {
            Style::default().fg(theme.background).bg(theme.primary).add_modifier(Modifier::BOLD)
        } else if selecting && range.contains(row, drawn.column) {
            value_style(theme, cell).bg(theme.selection)
        } else {
            value_style(theme, cell)
        };
        spans.push(Span::styled(format!(" {text}"), style));
        if full {
            spans.push(Span::styled(SEPARATOR, Style::default().fg(theme.muted)));
        }
    }
    Line::from(spans)
}

/// Booleans are dim, errors the error colour, everything else the text colour.
fn value_style(theme: &Theme, cell: &CellValue) -> Style {
    match cell {
        CellValue::Bool(_) => Style::default().fg(theme.muted),
        CellValue::Error(_) => Style::default().fg(theme.error),
        _ => Style::default().fg(theme.foreground),
    }
}

/// The sheet tabs, scrolled so the active one shows, and where each is drawn.
fn tabs_line<'a>(theme: &Theme, sheets: &[SheetData], active: usize, area: Rect) -> (Line<'a>, Vec<(usize, Rect)>) {
    let labels: Vec<String> = sheets.iter().map(|sheet| format!(" {} ", truncate(&sheet.name, 20))).collect();
    let widths: Vec<u16> = labels.iter().map(|label| text_width(label) as u16 + 1).collect();
    let mut first = 0;
    while first < active && widths[first..=active].iter().sum::<u16>() > area.width {
        first += 1;
    }
    let mut spans = Vec::new();
    let mut rects = Vec::new();
    let mut x = area.x;
    for (index, label) in labels.iter().enumerate().skip(first) {
        let width = text_width(label) as u16;
        if x + width > area.right() {
            break;
        }
        let style = if index == active { Style::default().fg(theme.background).bg(theme.primary).add_modifier(Modifier::BOLD) } else { Style::default().fg(theme.muted) };
        spans.push(Span::styled(label.clone(), style));
        spans.push(Span::raw(" "));
        rects.push((index, Rect::new(x, area.y, width, 1)));
        x += width + 1;
    }
    (Line::from(spans), rects)
}
