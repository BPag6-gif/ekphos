use crate::csvlens::columns_filter::ColumnsFilter;
use crate::csvlens::csv;
use crate::csvlens::delimiter::{Delimiter, sniff_delimiter};
use crate::csvlens::errors::CsvlensResult;
use crate::csvlens::find;
use crate::csvlens::help;
use crate::csvlens::input::{Control, InputHandler};
use crate::csvlens::sort::{self, SortOrder, SorterStatus};
use crate::csvlens::theme::Theme;
use crate::csvlens::ui::{CsvTable, CsvTableState, FilterColumnsState, FinderState};
use crate::csvlens::view::{self, ColumnsOffset, SelectionType};

use crossterm::event::KeyEvent;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::widgets::StatefulWidget;

use regex::Regex;
use std::cmp::min;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn get_offsets_to_make_visible(
    found_record: &find::FoundEntry,
    rows_view: &view::RowsView,
    csv_table_state: &CsvTableState,
) -> (Option<u64>, Option<u64>) {
    // TODO: row_index() should probably be u64
    let new_rows_offset = if let find::FoundEntry::Row(entry) = found_record {
        if rows_view.in_view(entry.row_order() as u64) {
            None
        } else {
            Some(entry.row_order() as u64)
        }
    } else {
        None
    };

    let column_index = match found_record {
        find::FoundEntry::Header(entry) => entry.column_index(),
        find::FoundEntry::Row(entry) => entry.column_index(),
    } as u64;
    let cols_offset = rows_view.cols_offset();
    let new_cols_offset_num_skip = if cols_offset
        .is_filtered_column_index_visible(column_index, csv_table_state.num_cols_rendered)
    {
        None
    } else {
        Some(cols_offset.get_num_skip_to_make_visible(column_index))
    };

    (new_rows_offset, new_cols_offset_num_skip)
}

fn scroll_to_found_entry(
    found_entry: find::FoundEntry,
    rows_view: &mut view::RowsView,
    csv_table_state: &mut CsvTableState,
) {
    let (new_rows_offset, new_cols_offset_num_skip) =
        get_offsets_to_make_visible(&found_entry, rows_view, csv_table_state);

    // csv_table_state.debug = format!("{:?} {:?}", new_rows_offset, new_cols_offset);
    // csv_table_state.debug = format!("{:?}", found_record);
    if let Some(rows_offset) = new_rows_offset {
        rows_view.set_rows_from(rows_offset).unwrap();
        csv_table_state.set_rows_offset(rows_offset);
    }

    if let Some(cols_offset_num_skip) = new_cols_offset_num_skip {
        rows_view.set_cols_offset_num_skip(cols_offset_num_skip);
        csv_table_state.set_cols_offset(rows_view.cols_offset());
    }
}

/// Returns the offset of the first column that can be shown in the current frame, while keeping the
/// column corresponding to right_most_cols_offset in view.
fn get_cols_offset_to_fill_frame_width(
    frame_width: u16,
    right_most_cols_offset: u64,
    csv_table_state: &CsvTableState,
) -> Option<u64> {
    let view_layout = csv_table_state.view_layout.as_ref();
    let mut total: u16 = 0;
    let mut new_cols_offset = None;
    let unusable_width = csv_table_state.line_number_and_spaces_width();
    if let Some(layout) = view_layout {
        for c in (0..right_most_cols_offset.saturating_add(1) as usize).rev() {
            let maybe_width = layout.column_widths.get(c);
            if let Some(w) = maybe_width {
                if total + w > frame_width.saturating_sub(unusable_width) {
                    break;
                }
                new_cols_offset = Some(c as u64);
                total += w;
            } else {
                break;
            }
        }
        new_cols_offset
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WrapMode {
    Chars,
    Words,
    #[default]
    Disabled,
}

impl WrapMode {
    pub fn toggle(&mut self, mode: WrapMode) {
        if self.is_enabled() {
            if *self == mode {
                // Toggling the same mode disables line wrap
                *self = WrapMode::Disabled;
            } else {
                // Just switch between line wrap and word wrap if already enabled
                *self = mode;
            }
        } else {
            // If currently disabled, just enable it with the specified mode
            *self = mode;
        }
    }

    pub fn transient_message(&self) -> String {
        match self {
            WrapMode::Chars => "Line wrap enabled".to_string(),
            WrapMode::Words => "Word wrap enabled".to_string(),
            WrapMode::Disabled => "Line wrap disabled".to_string(),
        }
    }

    pub fn is_enabled(&self) -> bool {
        !matches!(self, WrapMode::Disabled)
    }

    pub fn is_word_wrap(&self) -> bool {
        matches!(self, WrapMode::Words)
    }
}

enum ScrollToFoundState {
    Pending,
    Done,
}

fn poll_finder_first_match(finder: &find::Finder, timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if finder.found_any() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    false
}

/// The table viewer: csvlens' `App` without its terminal loop. The embedding application feeds it keys
/// ([`App::handle_key`]), scrolls it ([`App::scroll_rows`], [`App::scroll_columns`]) and draws it into a rectangle
/// of its own buffer ([`App::render`]).
pub struct App {
    input_handler: InputHandler,
    num_rows_not_visible: u16,
    shared_config: Arc<csv::CsvConfig>,
    rows_view: view::RowsView,
    columns_filter: Option<Arc<ColumnsFilter>>,
    csv_table_state: CsvTableState,
    finder: Option<find::Finder>,
    scroll_to_found_state: ScrollToFoundState,
    frame_width: Option<u16>,
    transient_message: Option<String>,
    ignore_case: bool,
    help_page_state: help::HelpPageState,
    sorter: Option<Arc<sort::Sorter>>,
    sort_order: SortOrder,
    wrap_mode: WrapMode,
    /// Text the last key asked to put on the clipboard (the embedder does it).
    pending_copy: Option<String>,
    /// A first row to scroll to once enough of the file has been counted (see [`App::restore_position`]).
    pending_rows_from: Option<u64>,
    pub theme: Theme,
}

impl App {
    /// Open `filename`. `delimiter` `None` detects it from the file's first records (csvlens' `--delimiter auto`).
    pub fn open(filename: &str, delimiter: Option<u8>) -> CsvlensResult<Self> {
        // Some lines are reserved for plotting headers (3 lines for headers + 2 lines for status bar)
        let num_rows_not_visible: u16 = 5;

        // Number of rows that are visible in the current frame
        let num_rows = 50 - num_rows_not_visible;

        let delimiter = match delimiter {
            Some(delimiter) => delimiter,
            None => match Delimiter::Default {
                Delimiter::Default | Delimiter::Auto => sniff_delimiter(filename).unwrap_or(b','),
                Delimiter::Comma => b',',
                Delimiter::Tab => b'\t',
                Delimiter::Character(d) => d,
            },
        };
        let base_config = csv::CsvBaseConfig::new(delimiter, false);
        let config = csv::CsvConfig::new(filename, None, base_config);
        let shared_config = Arc::new(config);

        let csvlens_reader = csv::CsvLensReader::new(shared_config.clone())?;
        let rows_view = view::RowsView::new(csvlens_reader, num_rows as u64)?;

        let csv_table_state = CsvTableState::new(Some(filename.to_string()), rows_view.headers().len(), &None, false, false, None);

        let mut app = App {
            input_handler: InputHandler::new(),
            num_rows_not_visible,
            shared_config,
            rows_view,
            columns_filter: None,
            csv_table_state,
            finder: None,
            scroll_to_found_state: ScrollToFoundState::Done,
            frame_width: None,
            transient_message: None,
            ignore_case: false,
            help_page_state: help::HelpPageState::new(),
            sorter: None,
            sort_order: SortOrder::Ascending,
            wrap_mode: WrapMode::default(),
            pending_copy: None,
            pending_rows_from: None,
            theme: Theme::default(),
        };
        app.rows_view.set_sort_order(app.sort_order)?;
        Ok(app)
    }

    /// A key while the table has the content pane. Returns whether it was used (otherwise the application sees
    /// it). Copies and the like are left in [`App::take_copy`].
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        let buffering = self.input_handler.is_input_buffering();
        let control = self.input_handler.handle_key_event(key);
        match control {
            // While a find, filter or goto prompt is being typed every plain key belongs to it.
            Control::Nothing => return buffering && !key.modifiers.intersects(crossterm::event::KeyModifiers::CONTROL | crossterm::event::KeyModifiers::ALT | crossterm::event::KeyModifiers::SUPER),
            // `q` closes the help page; elsewhere it is not a key of the viewer (the application owns closing).
            Control::Quit => {
                if self.help_page_state.is_active() {
                    self.help_page_state.deactivate();
                    self.input_handler.exit_help_mode();
                    return true;
                }
                return false;
            }
            Control::Select => {
                // csvlens prints the selected cell and exits; here Enter copies it.
                if let Some(result) = self.get_selection() {
                    self.transient_message = Some(format!("Copied {} to clipboard", result.replace(['\n', '\r'], "")));
                    self.pending_copy = Some(result);
                }
                return true;
            }
            Control::SelectMarks => {
                if let Some(result) = self.get_marked_rows() {
                    self.transient_message = Some("Copied the marked rows to clipboard".to_string());
                    self.pending_copy = Some(result);
                }
                return true;
            }
            Control::Help => {
                self.help_page_state.activate();
                self.input_handler.enter_help_mode();
            }
            _ => {}
        }
        // A failed step leaves the state as it was; the message says why.
        if let Err(error) = self.step(&control) {
            self.transient_message = Some(format!("{error}"));
        }
        true
    }

    /// Text a key asked to copy (Enter, `y`, Ctrl+E), once.
    pub fn take_copy(&mut self) -> Option<String> {
        self.pending_copy.take()
    }

    /// Show `message` on the status row until the next key.
    pub fn say(&mut self, message: String) {
        self.transient_message = Some(message);
    }

    /// Move the viewport `delta` rows (down positive) without moving the selection: the wheel.
    pub fn scroll_rows(&mut self, delta: isize) {
        let from = self.rows_view.rows_from();
        let max = self.rows_view.get_total_line_numbers().map_or(u64::MAX, |total| total.saturating_sub(1) as u64);
        let target = (from as i64).saturating_add(delta as i64).clamp(0, max.min(i64::MAX as u64) as i64) as u64;
        if target != from {
            let _ = self.rows_view.set_rows_from(target);
        }
    }

    /// Move the viewport `delta` columns (right positive): the horizontal wheel.
    pub fn scroll_columns(&mut self, delta: isize) {
        for _ in 0..delta.unsigned_abs() {
            if delta > 0 {
                self.increase_cols_offset();
            } else {
                self.decrease_cols_offset();
            }
        }
    }

    /// Rows known so far (the file is counted in the background; `None` while that is unknown).
    pub fn total_rows(&self) -> Option<usize> {
        self.rows_view.get_total_line_numbers()
    }

    /// First visible row (0-based).
    pub fn rows_from(&self) -> u64 {
        self.rows_view.rows_from()
    }

    /// Rows the last frame could show.
    pub fn rows_visible(&self) -> usize {
        usize::from(self.frame_height_rows())
    }

    fn frame_height_rows(&self) -> u16 {
        self.csv_table_state.view_layout.as_ref().map_or(0, |layout| layout.num_rows_renderable(u16::MAX) as u16)
    }

    /// First column shown after the frozen ones, and how many columns the file has.
    pub fn cols_skip(&self) -> usize {
        self.rows_view.cols_offset().num_skip as usize
    }

    pub fn cols_total(&self) -> usize {
        self.rows_view.headers().len()
    }

    /// Let the background work (search, sort, row counting) show up without a key: csvlens' 250 ms tick. Returns
    /// whether more is still to come (the caller keeps polling).
    pub fn tick(&mut self) -> bool {
        self.apply_pending_rows_from();
        let _ = self.step(&Control::Nothing);
        self.is_busy()
    }

    /// csvlens cannot scroll past the part of the file it has counted so far; a position to restore waits for it.
    fn apply_pending_rows_from(&mut self) {
        if let Some(target) = self.pending_rows_from {
            let _ = self.rows_view.set_rows_from(target);
            if self.rows_view.rows_from() == target || self.rows_view.get_total_line_numbers().is_some() {
                self.pending_rows_from = None;
            }
        }
    }

    /// Something is still being computed in the background.
    pub fn is_busy(&self) -> bool {
        let finding = self.finder.as_ref().is_some_and(|finder| !finder.done());
        let sorting = self.sorter.as_ref().is_some_and(|sorter| sorter.status() == SorterStatus::Running);
        finding || sorting || self.rows_view.get_total_line_numbers().is_none()
    }

    /// Where the view is, to put back later: `(first row, first column, wrap mode)`.
    pub fn position(&self) -> (u64, usize, WrapMode) {
        (self.rows_from(), self.cols_skip(), self.wrap_mode)
    }

    pub fn restore_position(&mut self, rows_from: u64, cols_skip: usize, wrap: WrapMode) {
        self.pending_rows_from = Some(rows_from);
        self.apply_pending_rows_from();
        self.rows_view.set_cols_offset_num_skip(cols_skip as u64);
        if wrap != self.wrap_mode {
            self.handle_line_wrap_toggle(wrap, false);
        }
    }

    /// The selected row, 1-based (`None` in column mode), and the number of rows when known.
    pub fn position_label(&self) -> (Option<u64>, Option<usize>) {
        (self.rows_view.selected_offset().map(|offset| offset + 1), self.total_rows())
    }

    pub fn help_active(&self) -> bool {
        self.help_page_state.is_active()
    }

    pub fn is_streaming(&self) -> bool {
        self.shared_config.is_streaming()
    }

    fn step_help(&mut self, control: &Control) -> CsvlensResult<()> {
        match &control {
            Control::ScrollDown => {
                self.help_page_state.scroll_down();
            }
            Control::ScrollUp => {
                self.help_page_state.scroll_up();
            }
            _ => {}
        }
        Ok(())
    }

    fn step(&mut self, control: &Control) -> CsvlensResult<()> {
        if self.help_page_state.is_active() {
            return self.step_help(control);
        }

        // Clear message without changing other states on any action. FileChanged is excluded since
        // it is not initiated by user and can mask other messages on streaming input.
        if !matches!(control, Control::Nothing) {
            self.transient_message = None;
        }

        self.rows_view.handle_control(control)?;
        self.rows_view
            .selection
            .column
            .set_bound(self.csv_table_state.num_cols_rendered);

        match &control {
            Control::ScrollTo(_) => {
                self.csv_table_state.reset_buffer();
            }
            Control::ScrollLeft => {
                if let Some(i) = self.rows_view.selection.column.index() {
                    if i == 0 {
                        self.decrease_cols_offset();
                    } else {
                        self.rows_view.selection.column.select_previous();
                    }
                } else {
                    self.decrease_cols_offset();
                }
            }
            Control::ScrollRight => {
                if let Some(i) = self.rows_view.selection.column.index() {
                    if i == self.csv_table_state.num_cols_rendered - 1 {
                        self.increase_cols_offset();
                    } else {
                        self.rows_view.selection.column.select_next();
                    }
                } else {
                    self.increase_cols_offset();
                }
            }
            Control::ScrollPageLeft => {
                let new_cols_offset = match self.frame_width {
                    Some(frame_width) => get_cols_offset_to_fill_frame_width(
                        frame_width,
                        self.csv_table_state.cols_offset.num_skip.saturating_sub(1),
                        &self.csv_table_state,
                    ),
                    _ => Some(0),
                };
                if let Some(new_cols_offset) = new_cols_offset {
                    self.rows_view.set_cols_offset_num_skip(new_cols_offset);
                }
            }
            Control::ScrollPageRight => {
                if self.csv_table_state.has_more_cols_to_show() {
                    // num_cols_rendered includes the last truncated column
                    let mut new_cols_offset_num_skip =
                        self.csv_table_state.cols_offset.num_skip.saturating_add(
                            self.csv_table_state.num_cols_rendered.saturating_sub(1),
                        );
                    new_cols_offset_num_skip = min(
                        new_cols_offset_num_skip,
                        self.rows_view.max_cols_offset_num_skip(),
                    );
                    if new_cols_offset_num_skip != self.csv_table_state.cols_offset.num_skip {
                        self.rows_view
                            .set_cols_offset_num_skip(new_cols_offset_num_skip);
                    }
                }
            }
            Control::ScrollLeftMost => {
                self.rows_view.set_cols_offset_num_skip(0);
            }
            Control::ScrollRightMost => {
                if self.csv_table_state.has_more_cols_to_show() {
                    let new_cols_offset = match self.frame_width {
                        Some(frame_width) => get_cols_offset_to_fill_frame_width(
                            frame_width,
                            self.rows_view.max_cols_offset_num_skip(),
                            &self.csv_table_state,
                        ),
                        _ => Some(0),
                    };
                    if let Some(new_cols_offset) = new_cols_offset {
                        self.rows_view.set_cols_offset_num_skip(new_cols_offset);
                    }
                }
            }
            Control::ScrollToNextFound if !self.rows_view.is_filter() => {
                if let Some(fdr) = self.finder.as_mut() {
                    if let Some(found_entry) = fdr.next() {
                        scroll_to_found_entry(
                            found_entry,
                            &mut self.rows_view,
                            &mut self.csv_table_state,
                        );
                    }
                }
            }
            Control::ScrollToPrevFound if !self.rows_view.is_filter() => {
                if let Some(fdr) = self.finder.as_mut() {
                    if let Some(found_entry) = fdr.prev() {
                        scroll_to_found_entry(
                            found_entry,
                            &mut self.rows_view,
                            &mut self.csv_table_state,
                        );
                    }
                }
            }
            Control::Find(s) | Control::Filter(s) => {
                self.handle_find_or_filter(s, matches!(control, Control::Filter(_)), false);
            }
            Control::FindLikeCell | Control::FilterLikeCell => {
                if let Some(value) = self.rows_view.get_cell_value_from_selection() {
                    self.handle_find_or_filter(
                        value.as_str(),
                        matches!(control, Control::FilterLikeCell),
                        true,
                    );
                } else {
                    self.transient_message.replace(
                        "Select a cell first before finding (#) or filtering (@) rows like it"
                            .to_string(),
                    );
                }
            }
            Control::FilterColumns(pat) => {
                self.set_columns_filter(pat);
            }
            Control::FreezeColumns(num_cols) => {
                self.rows_view.set_cols_offset_num_freeze(*num_cols as u64);
                self.csv_table_state.reset_buffer();
            }
            Control::BufferContent(input) => {
                self.csv_table_state
                    .set_buffer(self.input_handler.mode(), input.clone());
            }
            Control::BufferReset => {
                self.csv_table_state.reset_buffer();
                self.reset_filter(true);
                self.reset_columns_filter();
            }
            Control::ToggleSelectionType => {
                self.rows_view.selection.toggle_selection_type();
            }
            Control::ToggleMark => {
                if let SelectionType::Row = self.rows_view.selection.selection_type() {
                    if let Some(row_index) = self.rows_view.selection.row.index() {
                        if let Some(toggle_result) = self.rows_view.toggle_mark(row_index as usize)
                        {
                            if toggle_result.marked {
                                self.transient_message
                                    .replace(format!("Marked line {}", toggle_result.record_num));
                            } else {
                                self.transient_message
                                    .replace(format!("Unmarked line {}", toggle_result.record_num));
                            }
                        } else {
                            self.transient_message
                                .replace("Unable to mark this line".to_string());
                        }
                    }
                } else {
                    self.transient_message
                        .replace("Marking of rows only works in row mode".to_string());
                }
            }
            Control::ResetMarks => {
                self.rows_view.clear_marks();
                self.transient_message
                    .replace("All marks cleared".to_string());
            }
            Control::ToggleLineWrap(word_wrap) => {
                self.handle_line_wrap_toggle(*word_wrap, true);
            }
            Control::ToggleSort | Control::ToggleNaturalSort => {
                if self.shared_config.is_streaming() {
                    self.transient_message.replace(
                        "Sorting is not supported when data is still streaming".to_string(),
                    );
                } else {
                    self.handle_sort(control)?;
                }
            }
            Control::IncreaseWidth => {
                self.adjust_column_width(4);
            }
            Control::DecreaseWidth => {
                self.adjust_column_width(-4);
            }
            Control::CopySelection => {
                if let Some(selected) = self.rows_view.get_cell_value_from_selection() {
                    let selected_cleaned = selected.replace(['\n', '\r'], "");
                    self.transient_message.replace(format!("Copied {} to clipboard", selected_cleaned.as_str()));
                    self.pending_copy = Some(selected);
                } else if let Some((index, row)) = self.rows_view.get_row_value() {
                    self.transient_message.replace(format!("Copied row {} to clipboard", index));
                    self.pending_copy = Some(row);
                }
            }
            Control::Reset => {
                self.csv_table_state.column_width_overrides.reset();
                self.reset_filter(false);
                self.reset_columns_filter();
                self.reset_sorter();
            }
            Control::UnknownOption(s) => {
                self.csv_table_state.reset_buffer();
                self.transient_message
                    .replace(format!("Unknown option: {s}"));
            }
            Control::UserError(s) => {
                self.csv_table_state.reset_buffer();
                self.transient_message.replace(s.clone());
            }
            _ => {}
        }

        if let Some(sorter) = &self.sorter {
            // Update rows_view sorter if outdated
            let mut should_set_rows_view_sorter = false;
            if sorter.status() == SorterStatus::Finished {
                if let Some(rows_view_sorter) = self.rows_view.sorter() {
                    // Sorter can be reused by rows view even if sort order is different.
                    if rows_view_sorter.column_index != sorter.column_index
                        || rows_view_sorter.sort_type() != sorter.sort_type()
                    {
                        should_set_rows_view_sorter = true;
                    }
                } else {
                    should_set_rows_view_sorter = true;
                }
            }
            if should_set_rows_view_sorter {
                self.rows_view.set_sorter(sorter).unwrap();
            }

            // Update finder if sorter outdated
            let mut should_create_new_finder = false;
            if let (SorterStatus::Finished, Some(finder)) = (sorter.status(), &self.finder) {
                if let Some(finder_sorter) = finder.sorter() {
                    // Internal state of finder needs to be rebuilt if sorter is different,
                    // including sort order.
                    if finder_sorter.column_index != sorter.column_index
                        || finder_sorter.sort_type() != sorter.sort_type()
                        || finder.sort_order != self.sort_order
                    {
                        should_create_new_finder = true;
                    }
                } else {
                    should_create_new_finder = true;
                }
            }
            if should_create_new_finder {
                let target = self.finder.as_ref().unwrap().target();
                let sorter = self.sorter.clone();
                if let Some(finder) = &self.finder {
                    // Inherit previous finder's column index if any, instead of using the current
                    // selected column intended for sorter
                    self.create_finder_with_params(
                        target,
                        self.rows_view.is_filter(),
                        finder.column_index(),
                        finder.starting_row_index(),
                        sorter,
                    );
                } else {
                    self.create_finder(target, self.rows_view.is_filter(), sorter);
                }
            }
        }

        if let Some(fdr) = self.finder.as_mut() {
            if !self.rows_view.is_filter() {
                // scroll to first result once ready
                match self.scroll_to_found_state {
                    ScrollToFoundState::Pending => {
                        if let Some(found_entry) = fdr.set_initial_cursor_if_ready() {
                            scroll_to_found_entry(
                                found_entry,
                                &mut self.rows_view,
                                &mut self.csv_table_state,
                            );
                            self.scroll_to_found_state = ScrollToFoundState::Done;
                        }
                    }
                    ScrollToFoundState::Done => {
                        // reset cursor if out of view
                        if let Some(cursor_row_order) = fdr.cursor_row_order() {
                            if !self.rows_view.in_view(cursor_row_order as u64) {
                                fdr.reset_cursor();
                                                    }
                        }

                        fdr.set_row_hint(self.rows_view.rows_from() as usize);
                    }
                }
            } else {
                self.rows_view.set_filter(fdr).unwrap();
            }
        }

        // update rows and elapsed time if there are new results
        self.update_debug_stats();

        // TODO: is this update too late?
        self.csv_table_state
            .set_rows_offset(self.rows_view.rows_from());
        self.csv_table_state
            .set_cols_offset(self.rows_view.cols_offset());
        self.csv_table_state.selection = Some(self.rows_view.selection.clone());
        self.csv_table_state.marked_rows = Some(self.rows_view.marked_rows().clone());

        if let Some(n) = self.rows_view.get_total_line_numbers() {
            self.csv_table_state.set_total_line_number(n, false);
        } else if let Some(n) = self.rows_view.get_total_line_numbers_approx() {
            self.csv_table_state.set_total_line_number(n, true);
        }

        self.csv_table_state
            .set_total_cols(self.rows_view.headers().len());

        if let Some(f) = &self.finder {
            // TODO: need to create a new finder every time?
            self.csv_table_state.finder_state = FinderState::from_finder(f, &self.rows_view);
        }
        self.csv_table_state.filter_columns_state =
            FilterColumnsState::from_rows_view(&self.rows_view);

        self.csv_table_state
            .update_sorter(&self.sorter, self.sort_order);

        self.csv_table_state
            .transient_message
            .clone_from(&self.transient_message);

        // if let Some(finder) = &self.finder {
        //     self.csv_table_state.debug = format!("cursor: {:?}", finder.cursor);
        // }
        // self.csv_table_state.debug =
        //     format!("last reload: {:?}", self.csv_table_state.last_autoreload_at);

        Ok(())
    }

    fn update_debug_stats(&mut self) {
        let debug_stats = &mut self.csv_table_state.debug_stats;
        debug_stats.rows_view_perf(self.rows_view.perf_stats());
        if let Some(fdr) = &self.finder {
            debug_stats.finder_elapsed(fdr.elapsed());
        } else {
            debug_stats.finder_elapsed(None);
        }
        if let Some(sorter) = &self.sorter {
            debug_stats.sorter_elapsed(sorter.elapsed());
        } else {
            debug_stats.sorter_elapsed(None);
        }
    }

    fn get_selection(&self) -> Option<String> {
        if let Some(result) = self.rows_view.get_cell_value_from_selection() {
            return Some(result);
        }
        None
    }

    fn get_marked_rows(&mut self) -> Option<String> {
        let marked = self.rows_view.marked_rows();
        if marked.is_empty() {
            return None;
        }

        let mut record_numbers: Vec<usize> = marked.iter().copied().collect();
        record_numbers.sort_unstable();

        let headers_line = self.rows_view.get_headers_line();
        match self.rows_view.get_rows_values(&record_numbers) {
            Ok(lines) => {
                let mut content_lines = Vec::with_capacity(lines.len().saturating_add(1));
                content_lines.push(headers_line);
                content_lines.extend(lines);
                Some(content_lines.join("\n"))
            }
            Err(_) => None,
        }
    }

    fn get_finder_starting_row_index(&self) -> usize {
        self.rows_view.selected_offset().unwrap_or(0) as usize
    }

    fn create_finder(&mut self, target: Regex, is_filter: bool, sorter: Option<Arc<sort::Sorter>>) {
        self.create_finder_with_params(
            target,
            is_filter,
            self.get_selected_column_index().map(|x| x as usize),
            self.get_finder_starting_row_index(),
            sorter,
        );
    }

    fn create_finder_with_params(
        &mut self,
        target: Regex,
        is_filter: bool,
        column_index: Option<usize>,
        starting_row_index: usize,
        sorter: Option<Arc<sort::Sorter>>,
    ) {
        let finder = find::Finder::new(
            self.shared_config.clone(),
            target,
            column_index,
            starting_row_index,
            sorter,
            self.sort_order,
            self.columns_filter.clone(),
        )
        .unwrap();

        // Instead of calling rows_view.set_filter() right away, wait for a bit until the first
        // match. Otherwise, it's almost guaranteed that no match will be found yet and the view
        // port becomes empty and comes back again in the next tick at rate of 250ms. This appears
        // as flickering. Also do this even when not filtering so jumping to first match is faster.
        // For most small files, 5ms should be sufficient to prevent flickering while not
        // introducing visible delays.
        poll_finder_first_match(&finder, Duration::from_millis(5));

        if is_filter {
            self.rows_view.set_rows_from(0).unwrap();
            self.rows_view.set_filter(&finder).unwrap();
        } else {
            self.rows_view.reset_filter(false).unwrap();
            self.scroll_to_found_state = ScrollToFoundState::Pending;
        }
        self.finder = Some(finder);
    }

    fn create_regex(&mut self, s: &str, escape: bool) -> std::result::Result<Regex, regex::Error> {
        let s = if escape {
            format!("^{}$", regex::escape(s))
        } else {
            s.to_string()
        };
        let lower_s = s.to_lowercase();
        if self.ignore_case && lower_s.starts_with(s.as_str()) {
            Regex::new(&format!("(?i){}", s))
        } else {
            Regex::new(s.as_str())
        }
    }

    fn set_columns_filter(&mut self, pat: &str) {
        let re = self.create_regex(pat, false);
        if let Ok(target) = re {
            let columns_filter = Arc::new(ColumnsFilter::new(target, self.rows_view.raw_headers()));
            self.columns_filter = Some(columns_filter.clone());
            self.rows_view.set_columns_filter(&columns_filter).unwrap();
        } else {
            self.reset_columns_filter();
            self.transient_message = Some(format!("Invalid regex: {pat}"));
        }
        self.csv_table_state.reset_buffer();
        self.csv_table_state
            .set_cols_offset(ColumnsOffset::default());
    }

    fn reset_columns_filter(&mut self) {
        self.columns_filter = None;
        self.rows_view.reset_columns_filter().unwrap();
    }

    fn handle_find_or_filter(&mut self, pat: &str, is_filter: bool, escape: bool) {
        if pat.is_empty() {
            // This can occur only when the regex is directly provided via CLI argument. Empty regex
            // would match everything and is almost certainly not what user intends, so just ignore
            // it for now.
            return;
        }
        let re = self.create_regex(pat, escape);
        if let Ok(target) = re {
            let _sorter = if let Some(s) = &self.sorter {
                if s.status() == SorterStatus::Finished {
                    Some(s.clone())
                } else {
                    None
                }
            } else {
                None
            };
            self.create_finder(target, is_filter, _sorter);
        } else {
            self.finder = None;
            // TODO: how to show multi-line error
            self.transient_message = Some(format!("Invalid regex: {pat}"));
        }
        self.csv_table_state.reset_buffer();
    }

    fn handle_sort(&mut self, control: &Control) -> CsvlensResult<()> {
        let desired_sort_type = if matches!(control, Control::ToggleNaturalSort) {
            sort::SortType::Natural
        } else {
            sort::SortType::Auto
        };
        if let Some(selected_column_index) = self.get_global_selected_column_index() {
            let mut should_create_new_sorter = false;
            if let Some(sorter) = &self.sorter {
                if selected_column_index as usize != sorter.column_index
                    || desired_sort_type != sorter.sort_type()
                {
                    should_create_new_sorter = true;
                } else {
                    match self.sort_order {
                        SortOrder::Ascending => {
                            self.sort_order = SortOrder::Descending;
                        }
                        SortOrder::Descending => {
                            self.sort_order = SortOrder::Ascending;
                        }
                    }
                    self.rows_view.set_sort_order(self.sort_order)?;
                }
            } else {
                should_create_new_sorter = true;
            }
            if should_create_new_sorter {
                let column_name = self
                    .rows_view
                    .get_column_name_from_global_index(selected_column_index as usize);
                let _sorter = sort::Sorter::new(
                    self.shared_config.clone(),
                    selected_column_index as usize,
                    column_name,
                    desired_sort_type,
                );
                self.sorter = Some(Arc::new(_sorter));
            }
        } else {
            self.transient_message
                .replace("Press TAB and select a column before sorting".to_string());
        }
        Ok(())
    }

    fn increase_cols_offset(&mut self) {
        if self.csv_table_state.has_more_cols_to_show() {
            // TODO: should this be a &mut method in RowsView that modifies cols_offset directly?
            let new_cols_offset = self.rows_view.cols_offset().num_skip.saturating_add(1);
            self.rows_view.set_cols_offset_num_skip(new_cols_offset);
        }
    }

    fn decrease_cols_offset(&mut self) {
        let new_cols_offset = self.rows_view.cols_offset().num_skip.saturating_sub(1);
        self.rows_view.set_cols_offset_num_skip(new_cols_offset);
    }

    fn adjust_column_width(&mut self, delta: i16) {
        if let Some(column_index) = self.get_selected_column_index() {
            if let Some(view_layout) = &mut self.csv_table_state.view_layout {
                let current_width = view_layout.column_widths[column_index as usize];
                let new_width = (current_width as i16).saturating_add(delta);

                if new_width > 0 {
                    let origin_index = self
                        .rows_view
                        .get_column_origin_index(column_index as usize);
                    self.csv_table_state
                        .column_width_overrides
                        .set(origin_index, new_width as u16);
                }
            }
        }
    }

    fn get_selected_column_index(&self) -> Option<u64> {
        // local index as in local to the view port
        if let Some(local_column_index) = self.rows_view.selection.column.index() {
            // return Some(local_column_index.saturating_add(self.csv_table_state.cols_offset));
            return Some(
                self.csv_table_state
                    .cols_offset
                    .get_filtered_column_index(local_column_index),
            );
        }
        None
    }

    fn get_global_selected_column_index(&self) -> Option<u64> {
        // TODO: maybe this and above should be methods provided by RowsView directly?
        self.get_selected_column_index()
            .map(|local_index| self.rows_view.get_column_origin_index(local_index as usize) as u64)
    }

    fn reset_filter(&mut self, preserve_row_selection: bool) {
        if self.finder.is_some() {
            self.finder = None;
            self.csv_table_state.finder_state = FinderState::FinderInactive;
            self.rows_view.reset_filter(preserve_row_selection).unwrap();
        }
    }

    fn reset_sorter(&mut self) {
        // TODO: consolidate rows_view reset
        self.sorter = None;
        self.rows_view.reset_sorter().unwrap();
    }

    fn handle_line_wrap_toggle(&mut self, mode: WrapMode, with_message: bool) {
        self.wrap_mode.toggle(mode);
        self.csv_table_state.enable_line_wrap = self.wrap_mode.is_enabled();
        self.csv_table_state.is_word_wrap = self.wrap_mode.is_word_wrap();
        if with_message {
            self.csv_table_state.reset_buffer();
            self.transient_message
                .replace(self.wrap_mode.transient_message());
        }
    }

    /// Draw into `area` of `buf`: the table, or the help page. Also tells the table how many rows fit.
    ///
    /// csvlens lays its table out from the screen's origin (it owns the whole terminal), so it is drawn into a
    /// scratch buffer of the area's size and copied to its place: only the cells of the visible area are touched.
    pub fn render(&mut self, area: Rect, buf: &mut Buffer) {
        if area.area() == 0 {
            return;
        }
        let local = Rect::new(0, 0, area.width, area.height);
        let mut scratch = Buffer::empty(local);
        scratch.set_style(local, buf[(area.x, area.y)].style());
        self.render_local(local, &mut scratch);
        for y in 0..area.height {
            for x in 0..area.width {
                if let (Some(from), Some(to)) = (scratch.cell((x, y)), buf.cell_mut((area.x + x, area.y + y))) {
                    *to = from.clone();
                }
            }
        }
    }

    fn render_local(&mut self, area: Rect, buf: &mut Buffer) {
        // Render help; if so exit early.
        if self.help_page_state.is_active() {
            help::HelpPage::new().render(area, buf, &mut self.help_page_state);
            return;
        }

        // csvlens steps (updating its selection, counts and search state) before every frame.
        self.apply_pending_rows_from();
        let _ = self.step(&Control::Nothing);

        // Render table
        let num_rows_adjusted = area.height.saturating_sub(self.num_rows_not_visible) as u64;
        if let Some(view_layout) = &self.csv_table_state.view_layout {
            self.rows_view.set_num_rows_rendered(view_layout.num_rows_renderable(num_rows_adjusted as u16) as u64);
        }
        let _ = self.rows_view.set_num_rows(num_rows_adjusted);
        self.frame_width = Some(area.width);
        self.csv_table_state.theme = self.theme.clone();

        let rows = self.rows_view.rows();
        let csv_table = CsvTable::new(self.rows_view.headers(), rows);
        csv_table.render(area, buf, &mut self.csv_table_state);
    }
}
