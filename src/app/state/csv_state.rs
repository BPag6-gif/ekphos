//! The table viewer's place in the application (see `crate::csvlens`): one table for the open `.csv` / `.tsv`,
//! opened when the file becomes the active document and dropped (its background readers stop) when anything else
//! does. Like the PDF viewer it takes over the content and outline panes (`VaultFileKind::takes_over_outline`).
//!
//! Scrolling by wheel goes through `ui::row_viewport` (rows vertically, columns horizontally), exactly like the
//! note, the editor and the spreadsheet grid; csvlens' own keys move the selection and scroll as csvlens does.
use super::*;
use crate::csvlens::{Table, WrapMode};
use crate::ui::row_viewport::{self, RowViewport, WheelQueue};

/// How a table tab was left: where the view was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CsvMemento {
    pub rows_from: u64,
    pub cols_skip: usize,
    pub wrap: WrapMode,
}

pub struct CsvViewState {
    pub table: Option<Table>,
    /// Why the file could not be shown.
    pub error: Option<String>,
    pub wheel: WheelQueue,
    pub wheel_columns: WheelQueue,
    /// The pane the table was drawn in (last frame).
    pub area: ratatui::layout::Rect,
    pub(crate) loaded_note: Option<NoteId>,
    loaded_fingerprint: Option<crate::vault::FileFingerprint>,
    /// What to put back once the file has opened (a tab coming back).
    pub(crate) restore: Option<CsvMemento>,
    was_busy: bool,
}

impl Default for CsvViewState {
    fn default() -> Self {
        Self { table: None, error: None, wheel: WheelQueue::default(), wheel_columns: WheelQueue::default(), area: ratatui::layout::Rect::default(), loaded_note: None, loaded_fingerprint: None, restore: None, was_busy: false }
    }
}

impl App {
    pub fn csv_table(&self) -> Option<&Table> {
        self.structured.csv.table.as_ref().filter(|_| self.active_document_kind() == Some(crate::vault::VaultFileKind::Csv))
    }

    /// Open the active table (a changed file opens again at the same place).
    pub(crate) fn refresh_csv(&mut self) {
        let Some((note_id, path)) = self.current_note().and_then(|note| note.file_path.clone().map(|path| (note.id, path))) else {
            return;
        };
        let fingerprint = self.vault.fingerprint(note_id);
        let state = &self.structured.csv;
        if state.loaded_note == Some(note_id) && state.loaded_fingerprint == fingerprint && (state.table.is_some() || state.error.is_some()) {
            return;
        }
        let kept = if state.loaded_note == Some(note_id) { self.csv_memento() } else { None };
        self.close_csv();
        // A `.tsv` is tab-separated; for anything else the delimiter is detected from the first records.
        let delimiter = path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("tsv")).then_some(b'\t');
        match path.to_str().map_or_else(|| Err("The file name is not valid UTF-8".to_string()), |name| Table::open(name, delimiter).map_err(|error| error.to_string())) {
            Ok(mut table) => {
                if let Some(memento) = kept.or_else(|| self.structured.csv.restore.take()) {
                    table.restore_position(memento.rows_from, memento.cols_skip, memento.wrap);
                }
                self.structured.csv.table = Some(table);
            }
            Err(message) => self.structured.csv.error = Some(message),
        }
        self.structured.csv.loaded_note = Some(note_id);
        self.structured.csv.loaded_fingerprint = fingerprint;
    }

    /// Drop the table: its search, sort and row-counting threads end with it.
    pub(crate) fn close_csv(&mut self) {
        self.structured.csv.table = None;
        self.structured.csv.error = None;
        self.structured.csv.loaded_note = None;
        self.structured.csv.loaded_fingerprint = None;
        self.structured.csv.wheel = WheelQueue::default();
        self.structured.csv.wheel_columns = WheelQueue::default();
        self.structured.csv.was_busy = false;
    }

    pub fn csv_memento(&self) -> Option<CsvMemento> {
        let (rows_from, cols_skip, wrap) = self.structured.csv.table.as_ref()?.position();
        Some(CsvMemento { rows_from, cols_skip, wrap })
    }

    /// Let the table's background work (search, sort, counting rows) reach the screen. Returns true when it did.
    pub(crate) fn poll_csv(&mut self) -> bool {
        if self.active_document_kind() != Some(crate::vault::VaultFileKind::Csv) {
            return false;
        }
        let state = &mut self.structured.csv;
        let Some(table) = state.table.as_mut() else { return false };
        let busy = table.is_busy();
        let redraw = busy || state.was_busy;
        if redraw {
            table.tick();
        }
        state.was_busy = busy;
        redraw
    }

    pub(crate) fn csv_busy(&self) -> bool {
        self.structured.csv.table.as_ref().is_some_and(Table::is_busy)
    }

    /// A key for the table. Returns whether it was used. What the key copied goes to the clipboard.
    pub fn csv_key(&mut self, key: crossterm::event::KeyEvent) -> bool {
        if self.active_document_kind() != Some(crate::vault::VaultFileKind::Csv) {
            return false;
        }
        let Some(table) = self.structured.csv.table.as_mut() else { return false };
        let used = table.handle_key(key);
        let copied = table.take_copy();
        if let Some(text) = copied {
            if let Err(error) = self.clipboard().set_text(&text) {
                if let Some(table) = self.structured.csv.table.as_mut() {
                    table.say(format!("Failed to copy to clipboard: {error}"));
                }
            }
        }
        used
    }

    /// Wheel notches over the table (vertical, or horizontal with `sideways`), applied by the next frame.
    pub fn csv_wheel(&mut self, forward: bool, sideways: bool) {
        if sideways {
            self.structured.csv.wheel_columns.push(forward);
        } else {
            self.structured.csv.wheel.push(forward);
        }
    }

    /// Apply the wheel notches that arrived since the last frame, through the shared scroll code.
    pub(crate) fn csv_apply_wheel(&mut self) {
        let state = &mut self.structured.csv;
        let Some(table) = state.table.as_mut() else { return };
        if let Some(delta) = state.wheel.take() {
            let from = table.rows_from() as usize;
            let visible = table.rows_visible().max(1);
            // While the file is still being counted the end is unknown: allow the move itself.
            let total = table.total_rows().unwrap_or_else(|| from + visible + delta.max(0) as usize + 1);
            let top = row_viewport::apply_wheel(&Lines(total), RowViewport::at(from), delta, visible).top;
            table.scroll_rows(top as isize - from as isize);
        }
        if let Some(delta) = state.wheel_columns.take() {
            let from = table.cols_skip();
            let top = row_viewport::apply_wheel(&Lines(table.cols_total()), RowViewport::at(from), delta, 1).top;
            table.scroll_columns(top as isize - from as isize);
        }
    }

    /// `row x/y` for the status bar.
    pub fn csv_status(&self) -> Option<(String, String)> {
        let table = self.csv_table()?;
        let (selected, total) = table.position_label();
        let rows = total.map_or_else(|| "counting rows…".to_string(), |total| format!("{total} rows"));
        Some((rows, selected.map_or_else(String::new, |row| format!("  row {row}"))))
    }
}
