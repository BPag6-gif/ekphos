//! The spreadsheet view's state and what the keyboard, mouse and menus do to it (see `crate::sheet`).
//!
//! Scrolling is not implemented here: both axes go through `ui::row_viewport` (the vertical axis over rows, the
//! horizontal one over columns, one unit each), exactly like the rendered note and the editor.
use super::*;

use crate::sheet::load::LoadResult;
use crate::sheet::{CellRange, SheetData, Workbook};
use crate::ui::row_viewport::{self, CursorRows, RowGeometry, RowViewport, WheelQueue};
use std::sync::mpsc::Sender;

/// Rows (or columns) of one unit each: the geometry the shared viewport functions scroll over.
pub struct Lines(pub usize);

impl RowGeometry for Lines {
    fn unit_count(&self) -> usize {
        self.0
    }
    fn unit_height(&self, _unit: usize) -> usize {
        1
    }
}

/// Where a sheet's cursor is, what is selected and what is scrolled into view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SheetCursor {
    pub row: usize,
    pub column: usize,
    /// The other corner of the selected range (set while selecting, by `v`, Shift+arrows or a drag).
    pub anchor: Option<(usize, usize)>,
    /// `v` is on: plain movement keeps extending the range (Shift+arrows extend it for that move only).
    pub visual: bool,
    /// First visible row and column.
    pub top: usize,
    pub left: usize,
}

impl SheetCursor {
    pub fn range(&self) -> CellRange {
        CellRange::between(self.anchor.unwrap_or((self.row, self.column)), (self.row, self.column))
    }
}

/// A column as drawn in the last frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawnColumn {
    pub column: usize,
    pub x: u16,
    pub width: u16,
}

/// What the last frame drew, for the mouse and for keeping the cursor in view.
#[derive(Clone, Debug, Default)]
pub struct SheetGeometry {
    /// The rows of cells (below the column letters).
    pub body: Rect,
    pub header_row: u16,
    pub gutter_width: u16,
    pub columns: Vec<DrawnColumn>,
    pub tab_rects: Vec<(usize, Rect)>,
    /// Cells that fit across / down, for paging and for following the cursor.
    pub rows_visible: usize,
    pub width_visible: u16,
}

pub struct SheetViewState {
    pub workbook: Option<Arc<Workbook>>,
    pub loading: bool,
    /// Why the file could not be shown.
    pub error: Option<String>,
    pub active: usize,
    pub cursors: Vec<SheetCursor>,
    pub view: SheetGeometry,
    pub wheel: WheelQueue,
    pub wheel_columns: WheelQueue,
    /// The cell a mouse press started on, while the button is down.
    pub drag_from: Option<(usize, usize)>,
    pub drag_moved: bool,
    pub(crate) generation: u64,
    pub(crate) loaded_note: Option<NoteId>,
    /// The active sheet and cell cursors to put back once the file has been read (a tab coming back).
    pub(crate) restore: Option<(usize, Vec<SheetCursor>)>,
    /// The file as it was when last read: an unchanged file is not read again.
    loaded_fingerprint: Option<crate::vault::FileFingerprint>,
    sender: Sender<LoadResult>,
    receiver: Receiver<LoadResult>,
}

impl Default for SheetViewState {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self { workbook: None, loading: false, error: None, active: 0, cursors: Vec::new(), view: SheetGeometry::default(), wheel: WheelQueue::default(), wheel_columns: WheelQueue::default(), drag_from: None, drag_moved: false, generation: 0, loaded_note: None, restore: None, loaded_fingerprint: None, sender, receiver }
    }
}

impl SheetViewState {
    pub fn sheet(&self) -> Option<&SheetData> {
        self.workbook.as_ref()?.sheets.get(self.active)
    }

    pub fn cursor(&self) -> SheetCursor {
        self.cursors.get(self.active).copied().unwrap_or_default()
    }

    /// Put back the active sheet and cell cursors of a tab that was left (clamped to what the file holds now).
    pub(crate) fn apply_restore(&mut self, active: usize, cursors: Vec<SheetCursor>) {
        let Some(workbook) = self.workbook.clone() else {
            self.restore = Some((active, cursors));
            return;
        };
        self.cursors.resize(workbook.sheets.len(), SheetCursor::default());
        for ((slot, saved), data) in self.cursors.iter_mut().zip(cursors).zip(&workbook.sheets) {
            *slot = saved;
            slot.row = slot.row.min(data.row_count().saturating_sub(1));
            slot.column = slot.column.min(data.column_count().saturating_sub(1));
            slot.top = slot.top.min(slot.row);
            slot.left = slot.left.min(slot.column);
        }
        self.active = active.min(workbook.sheets.len().saturating_sub(1));
    }

    pub(crate) fn cursor_mut(&mut self) -> &mut SheetCursor {
        let active = self.active;
        if self.cursors.len() <= active {
            self.cursors.resize(active + 1, SheetCursor::default());
        }
        &mut self.cursors[active]
    }

    /// The cell at screen position `(x, y)`: `None` outside the cells. With `clamp`, a position beside or past the
    /// drawn cells gives the nearest one (a drag that leaves the grid keeps selecting).
    pub fn cell_at(&self, x: u16, y: u16, clamp: bool) -> Option<(usize, usize)> {
        let sheet = self.sheet()?;
        let view = &self.view;
        let cursor = self.cursor();
        let body = view.body;
        if body.width == 0 || body.height == 0 || view.columns.is_empty() {
            return None;
        }
        let row = if y < body.y {
            clamp.then_some(cursor.top.saturating_sub(1))?
        } else if y >= body.bottom() {
            clamp.then_some(cursor.top + view.rows_visible)?
        } else {
            cursor.top + usize::from(y - body.y)
        };
        let column = match view.columns.iter().find(|drawn| x >= drawn.x && x < drawn.x + drawn.width) {
            Some(drawn) => drawn.column,
            None if !clamp => return None,
            None if x < view.columns[0].x => view.columns[0].column.saturating_sub(1),
            None => view.columns.last().map_or(0, |drawn| drawn.column + 1),
        };
        Some((row.min(sheet.row_count().saturating_sub(1)), column.min(sheet.column_count().saturating_sub(1))))
    }
}

impl App {
    pub fn sheet_view(&self) -> &SheetViewState {
        &self.structured.sheet
    }

    /// Start reading the open spreadsheet (a changed file reads again; the cursor stays where it was).
    pub(crate) fn refresh_sheet(&mut self) {
        let Some((note_id, path)) = self.current_note().and_then(|note| note.file_path.clone().map(|path| (note.id, path))) else {
            return;
        };
        let fingerprint = self.vault.fingerprint(note_id);
        let sheet = &mut self.structured.sheet;
        if sheet.loaded_note == Some(note_id) && sheet.loaded_fingerprint == fingerprint && (sheet.loading || sheet.workbook.is_some() || sheet.error.is_some()) {
            return;
        }
        if sheet.loaded_note != Some(note_id) {
            sheet.workbook = None;
            sheet.active = 0;
            sheet.cursors.clear();
            sheet.view = SheetGeometry::default();
            sheet.drag_from = None;
            sheet.restore = None;
        }
        sheet.generation = sheet.generation.wrapping_add(1);
        sheet.loaded_note = Some(note_id);
        sheet.loaded_fingerprint = fingerprint;
        sheet.loading = true;
        sheet.error = None;
        crate::sheet::load::spawn_load(path, sheet.generation, sheet.sender.clone());
    }

    /// Take a finished read. Returns true when the screen changed.
    pub(crate) fn poll_sheet_load(&mut self) -> bool {
        let sheet = &mut self.structured.sheet;
        let current = sheet.generation;
        let Some((_, result)) = sheet.receiver.try_iter().filter(|(generation, _)| *generation == current).last() else {
            return false;
        };
        sheet.loading = false;
        match result {
            Ok(workbook) => {
                sheet.cursors.resize(workbook.sheets.len(), SheetCursor::default());
                sheet.active = sheet.active.min(workbook.sheets.len().saturating_sub(1));
                for (cursor, data) in sheet.cursors.iter_mut().zip(&workbook.sheets) {
                    cursor.row = cursor.row.min(data.row_count().saturating_sub(1));
                    cursor.column = cursor.column.min(data.column_count().saturating_sub(1));
                    cursor.anchor = None;
                    cursor.visual = false;
                }
                sheet.workbook = Some(Arc::new(workbook));
                sheet.error = None;
                if let Some((active, cursors)) = sheet.restore.take() {
                    sheet.apply_restore(active, cursors);
                }
            }
            Err(message) => {
                sheet.workbook = None;
                sheet.error = Some(message);
            }
        }
        self.sync_sheet_outline();
        true
    }

    pub(crate) fn sheet_loading(&self) -> bool {
        self.structured.sheet.loading
    }

    /// The outline pane lists the sheets: one level-1 entry per sheet, the active one selected.
    pub(crate) fn sync_sheet_outline(&mut self) {
        if self.active_document_kind() != Some(crate::vault::VaultFileKind::Sheet) {
            return;
        }
        let count = self.structured.sheet.workbook.as_ref().map_or(0, |workbook| workbook.sheets.len());
        self.document.outline = (0..count).map(|index| OutlineItem { level: 1, source_line: index as u32, line: index }).collect();
        self.document.outline_state.select((count > 0).then_some(self.structured.sheet.active));
    }

    /// Move the cursor by `rows` and `columns`. `extend` keeps (or starts) the selected range.
    pub fn sheet_move(&mut self, rows: isize, columns: isize, extend: bool) {
        let cursor = self.structured.sheet.cursor();
        self.sheet_jump(cursor.row.saturating_add_signed(rows), cursor.column.saturating_add_signed(columns), extend);
    }

    /// Put the cursor on `(row, column)` (clamped to the data) and scroll it into view.
    pub fn sheet_jump(&mut self, row: usize, column: usize, extend: bool) {
        let Some((rows, columns)) = self.structured.sheet.sheet().map(|sheet| (sheet.row_count(), sheet.column_count())) else {
            return;
        };
        let cursor = self.structured.sheet.cursor_mut();
        let keep = extend || cursor.visual;
        cursor.anchor = if keep { cursor.anchor.or(Some((cursor.row, cursor.column))) } else { None };
        cursor.visual &= keep;
        cursor.row = row.min(rows.saturating_sub(1));
        cursor.column = column.min(columns.saturating_sub(1));
        self.sheet_follow();
    }

    /// Scroll the minimum that shows the cursor: rows through the shared viewport code, columns by their widths.
    pub fn sheet_follow(&mut self) {
        let Some(workbook) = self.structured.sheet.workbook.clone() else {
            return;
        };
        let Some(sheet) = workbook.sheets.get(self.structured.sheet.active) else {
            return;
        };
        let (rows_visible, width) = (self.structured.sheet.view.rows_visible.max(1), self.structured.sheet.view.width_visible);
        let cursor = self.structured.sheet.cursor_mut();
        let viewport = row_viewport::follow_cursor(&Lines(sheet.row_count()), RowViewport::at(cursor.top), CursorRows::row(cursor.row, 0), rows_visible, 0);
        cursor.top = viewport.top;
        if cursor.column < cursor.left {
            cursor.left = cursor.column;
        } else if width > 0 {
            while cursor.left < cursor.column && (cursor.left..=cursor.column).map(|column| sheet.drawn_width(column)).sum::<u16>() > width {
                cursor.left += 1;
            }
        }
    }

    /// Move a page (or half of one) up or down.
    pub fn sheet_page(&mut self, pages: f32, extend: bool) {
        let rows = (self.structured.sheet.view.rows_visible.max(1) as f32 * pages).round() as isize;
        self.sheet_move(if rows == 0 { pages.signum() as isize } else { rows }, 0, extend);
    }

    /// `0`, `Home`: the first column. `$`, `End`: the last cell of the row.
    pub fn sheet_row_edge(&mut self, last: bool, extend: bool) {
        let cursor = self.structured.sheet.cursor();
        let target = if last { self.structured.sheet.sheet().map_or(0, |sheet| sheet.rows.get(cursor.row).map_or(0, |row| row.len().saturating_sub(1))) } else { 0 };
        self.sheet_jump(cursor.row, target, extend);
    }

    pub fn sheet_first_row(&mut self) {
        let column = self.structured.sheet.cursor().column;
        self.sheet_jump(0, column, false);
    }

    pub fn sheet_last_row(&mut self) {
        let column = self.structured.sheet.cursor().column;
        self.sheet_jump(usize::MAX, column, false);
    }

    /// `v`: start selecting a range from the cursor, or stop.
    pub fn sheet_toggle_visual(&mut self) {
        let cursor = self.structured.sheet.cursor_mut();
        cursor.visual = !cursor.visual;
        cursor.anchor = cursor.visual.then_some((cursor.row, cursor.column));
    }

    /// Drop the selected range. Returns whether there was one.
    pub fn sheet_clear_selection(&mut self) -> bool {
        self.structured.sheet.drag_from = None;
        let cursor = self.structured.sheet.cursor_mut();
        cursor.visual = false;
        cursor.anchor.take().is_some()
    }

    /// Show another sheet of the workbook, wrapping around.
    pub fn sheet_switch(&mut self, delta: isize) {
        let count = self.structured.sheet.workbook.as_ref().map_or(0, |workbook| workbook.sheets.len());
        if count > 1 {
            self.sheet_select(((self.structured.sheet.active as isize + delta).rem_euclid(count as isize)) as usize);
        }
    }

    pub fn sheet_select(&mut self, index: usize) {
        let count = self.structured.sheet.workbook.as_ref().map_or(0, |workbook| workbook.sheets.len());
        if index < count {
            self.structured.sheet.active = index;
            self.structured.sheet.drag_from = None;
            self.end_buffer_search();
            self.sync_sheet_outline();
            self.sheet_follow();
        }
    }

    /// The selected cells (or the cursor's cell) as tab-separated text.
    pub fn sheet_selection_text(&self) -> Option<String> {
        let sheet = self.structured.sheet.sheet()?;
        (sheet.row_count() > 0).then(|| sheet.tsv(self.structured.sheet.cursor().range()))
    }

    /// Put the selection on the clipboard as TSV. Returns whether it was copied.
    pub fn sheet_copy(&mut self) -> bool {
        let Some(text) = self.sheet_selection_text() else {
            return false;
        };
        let range = self.structured.sheet.cursor().range();
        if let Err(error) = self.clipboard().set_text(&text) {
            self.show_error_toast(format!("Couldn't copy the cells: {error}"));
            return false;
        }
        self.show_toast(if range.is_single() { format!("Copied {}", range.label()) } else { format!("Copied {} cells ({})", range.cell_count(), range.label()) }, ToastKind::Success);
        true
    }

    /// Mouse press on `(x, y)`: select the cell and start a drag. Returns whether a cell was hit.
    pub fn sheet_press(&mut self, x: u16, y: u16) -> bool {
        let Some((row, column)) = self.structured.sheet.cell_at(x, y, false) else {
            return false;
        };
        let cursor = self.structured.sheet.cursor_mut();
        cursor.anchor = None;
        cursor.visual = false;
        self.sheet_jump(row, column, false);
        self.structured.sheet.drag_from = Some((row, column));
        self.structured.sheet.drag_moved = false;
        true
    }

    /// Mouse drag to `(x, y)`: select the rectangle from the pressed cell.
    pub fn sheet_drag(&mut self, x: u16, y: u16) {
        let Some(origin) = self.structured.sheet.drag_from else {
            return;
        };
        let Some((row, column)) = self.structured.sheet.cell_at(x, y, true) else {
            return;
        };
        self.structured.sheet.cursor_mut().anchor = Some(origin);
        self.structured.sheet.drag_moved |= (row, column) != origin;
        self.sheet_jump(row, column, true);
    }

    /// Mouse release: a dragged range goes to the clipboard (like selected text in the note).
    pub fn sheet_release(&mut self) {
        let dragged = self.structured.sheet.drag_from.take().is_some() && std::mem::take(&mut self.structured.sheet.drag_moved);
        if dragged {
            self.sheet_copy();
        }
    }

    /// Wheel notches (vertical, or horizontal with `sideways`), applied by the next frame.
    pub fn sheet_wheel(&mut self, forward: bool, sideways: bool) {
        if sideways {
            self.structured.sheet.wheel_columns.push(forward);
        } else {
            self.structured.sheet.wheel.push(forward);
        }
    }

    /// Buffer-search hits: every cell whose text contains `query`, as `(row, column)` in reading order.
    pub fn sheet_search(&self, query: &str, case_sensitive: bool) -> Vec<BufferSearchMatch> {
        const LIMIT: usize = 10_000;
        let Some(sheet) = self.structured.sheet.sheet() else {
            return Vec::new();
        };
        let needle = if case_sensitive { query.to_string() } else { query.to_lowercase() };
        let mut matches = Vec::new();
        'rows: for (row, cells) in sheet.rows.iter().enumerate() {
            for (column, cell) in cells.iter().enumerate() {
                let text = cell.display();
                let found = if case_sensitive { text.contains(&needle) } else { text.to_lowercase().contains(&needle) };
                if found {
                    matches.push(BufferSearchMatch { row, start_col: column, end_col: column + 1 });
                    if matches.len() >= LIMIT {
                        break 'rows;
                    }
                }
            }
        }
        matches
    }

    /// Put the cursor on the current buffer-search hit.
    pub(crate) fn sheet_show_match(&mut self) {
        if let Some(found) = self.search.buffer_search.current_match() {
            self.sheet_jump(found.row, found.start_col, false);
        }
    }
}
