//! The editor's row-granular viewport. The scroll semantics live in `crate::ui::row_viewport` (shared with the
//! rendered note); this file only supplies the editor's row geometry (a logical line is one unit that occupies
//! its wrapped height in screen rows) and maps the shared results onto editor state.
use super::*;
use crate::ui::row_viewport::{self, CursorRows, RowGeometry, RowViewport};
use std::cell::Ref;

/// Row geometry of the buffer at the current wrap width: wrapped line heights come from the cached table,
/// folded lines occupy none.
pub struct EditorRows<'a> {
    editor: &'a Editor,
    cache: Option<Ref<'a, WrapCache>>,
    /// Live mode: rendered blocks carry their rendered height (see `LiveRows`); overrides `cache`.
    live: Option<&'a LiveRows>,
}

impl RowGeometry for EditorRows<'_> {
    fn unit_count(&self) -> usize {
        self.editor.buffer.line_count()
    }

    fn unit_height(&self, unit: usize) -> usize {
        if self.editor.is_row_hidden(unit) {
            return 0;
        }
        if let Some(live) = self.live {
            return live.height(unit);
        }
        self.cache.as_ref().map_or(1, |cache| cache.height(unit))
    }

    fn next_unit(&self, unit: usize) -> Option<usize> {
        self.editor.next_visible_row(unit)
    }

    fn prev_unit(&self, unit: usize) -> Option<usize> {
        self.editor.previous_visible_row(unit)
    }

    fn bar_extent(&self, unit: usize) -> (usize, usize) {
        let before = |unit: usize| -> usize {
            let unit = unit.min(self.unit_count());
            if let Some(live) = self.live {
                return live.rows_before(unit) - self.editor.hidden_rows_before(unit, |start, end| live.rows_before(end) - live.rows_before(start));
            }
            match &self.cache {
                Some(cache) => cache.rows_before(unit) - self.editor.hidden_rows_before(unit, |start, end| cache.rows_before(end) - cache.rows_before(start)),
                None => unit - self.editor.hidden_rows_before(unit, |start, end| end - start),
            }
        };
        (before(self.unit_count()), before(unit))
    }
}

impl Editor {
    /// Whether long lines wrap onto several screen rows right now.
    pub(super) fn wrap_active(&self) -> bool {
        self.line_wrap_enabled && self.view_width > 0 && self.wrap_content_width() > 0
    }

    pub fn rows(&self) -> EditorRows<'_> {
        if let Some(live) = self.live_rows.as_ref().filter(|live| live.line_count() == self.buffer.line_count()) {
            return EditorRows { editor: self, cache: None, live: Some(live) };
        }
        self.source_rows()
    }

    /// The source geometry (wrapped line heights), ignoring any live layout.
    fn source_rows(&self) -> EditorRows<'_> {
        if !self.wrap_active() {
            return EditorRows { editor: self, cache: None, live: None };
        }
        let key = WrapKey { revision: self.buffer.revision(), width: self.wrap_content_width(), tab_width: self.tab_width, lines: self.buffer.line_count() };
        if !self.wrap_cache.borrow().is_current(key) {
            self.wrap_cache.borrow_mut().rebuild(key, self.buffer.iter_lines());
        }
        EditorRows { editor: self, cache: Some(self.wrap_cache.borrow()), live: None }
    }

    /// Buffer revision: changes on every edit (keys caches of derived layouts).
    pub fn revision(&self) -> u64 {
        self.buffer.revision()
    }

    /// Install (or clear) the live editor's row geometry. Its line count must match the buffer; a stale
    /// layout (the buffer changed line count since) is ignored until the UI sets a fresh one.
    pub fn set_live_rows(&mut self, rows: Option<LiveRows>) {
        self.live_rows = rows;
    }

    pub fn live_rows(&self) -> Option<&LiveRows> {
        self.live_rows.as_ref().filter(|live| live.line_count() == self.buffer.line_count())
    }

    /// Screen rows logical line `row` takes as source text (its wrapped height), whatever the live layout says.
    pub fn source_line_height(&self, row: usize) -> usize {
        self.source_rows().unit_height(row)
    }

    /// Source lines `(first, last)` that must stay raw in live mode: the cursor line and every selected line.
    /// `None` while a pointer selection is on: the blocks stay rendered under it, so the geometry the drag is
    /// measured against does not change as the selection grows.
    pub fn live_raw_span(&self) -> Option<(usize, usize)> {
        if self.is_pointer_selection() {
            return None;
        }
        let row = self.cursor.pos().row;
        let (mut low, mut high) = (row, row);
        let mut include = |start: usize, end: usize| {
            low = low.min(start);
            high = high.max(end);
        };
        if let Some((start, end)) = self.effective_selection_range() {
            include(start.row, end.row);
        }
        if let Some((anchor, current)) = self.visual_line_selection {
            include(anchor.min(current), anchor.max(current));
        }
        if let Some((anchor, current)) = self.visual_block_selection {
            include(anchor.row.min(current.row), anchor.row.max(current.row));
        }
        if let (Some((first, _)), Some((_, last))) = (self.helix_render_ranges.first(), self.helix_render_ranges.last()) {
            include(first.row, last.row);
        }
        if let (Some(first), Some(last)) = (self.helix_render_heads.first(), self.helix_render_heads.last()) {
            include(first.row, last.row);
        }
        let last_line = self.buffer.line_count().saturating_sub(1);
        Some((low.min(last_line), high.min(last_line)))
    }

    /// Screen rows of logical line `row` (0 when it is folded away).
    pub fn line_wrapped_height(&self, row: usize) -> usize {
        self.rows().unit_height(row)
    }

    pub(super) fn visual_lines_for_row(&self, row: usize, _content_width: usize) -> usize {
        self.line_wrapped_height(row)
    }

    pub fn scroll_offset(&self) -> usize {
        self.scroll_offset
    }

    /// Rows of the first visible line that are scrolled off above the pane.
    pub fn scroll_clip(&self) -> usize {
        self.scroll_clip
    }

    /// Put the first visible line at the top of the pane (any partial scroll within a line is dropped).
    pub fn set_scroll_offset(&mut self, offset: usize) {
        let row = self.normalize_scroll_row(offset);
        self.set_scroll_row(row);
    }

    pub(super) fn set_scroll_row(&mut self, row: usize) {
        if row != self.scroll_offset {
            self.scroll_clip = 0;
        }
        self.scroll_offset = row;
    }

    pub fn viewport(&self) -> RowViewport {
        row_viewport::settle(&self.rows(), RowViewport { top: self.scroll_offset, clip: self.scroll_clip })
    }

    fn store_viewport(&mut self, viewport: RowViewport) {
        self.scroll_offset = viewport.top;
        self.scroll_clip = viewport.clip;
    }

    /// Whether the pane can scroll up (the viewport top is not the first row of the document).
    pub fn can_scroll_up(&self) -> bool {
        self.scroll_clip > 0 || self.previous_visible_row(self.scroll_offset).is_some()
    }

    /// The wheel total for a frame: move `delta` screen rows, clamped to the document.
    pub fn scroll_rows(&mut self, delta: i32) {
        if self.view_height == 0 {
            return;
        }
        let moved = {
            let rows = self.rows();
            row_viewport::apply_wheel(&rows, row_viewport::settle(&rows, RowViewport { top: self.scroll_offset, clip: self.scroll_clip }), delta, self.view_height)
        };
        self.store_viewport(moved);
    }

    pub fn update_scroll(&mut self, view_height: usize) {
        self.view_height = view_height;
        if view_height == 0 {
            return;
        }
        let (cursor_row, cursor_col) = self.cursor();
        let margin = self.scrolloff.min(view_height / 2);
        let cursor_wrap_row = if self.wrap_active() { self.cursor_wrapped_position().0 } else { 0 };
        let followed = {
            let rows = self.rows();
            let current = row_viewport::settle(&rows, RowViewport { top: self.scroll_offset, clip: self.scroll_clip });
            row_viewport::follow_cursor(&rows, current, CursorRows::row(cursor_row, cursor_wrap_row), view_height, margin)
        };
        self.store_viewport(followed);
        if self.view_width > 0 {
            let effective_width = self.view_width.saturating_sub(1);
            if cursor_col < self.h_scroll_offset {
                self.h_scroll_offset = cursor_col;
            } else if cursor_col >= self.h_scroll_offset + effective_width {
                self.h_scroll_offset = cursor_col.saturating_sub(effective_width) + 1;
            }
        }
    }

    pub(super) fn ensure_cursor_visible(&mut self) {
        if self.view_height > 0 {
            self.update_scroll(self.view_height);
        }
    }

    /// Where the cursor's row is on screen: `(screen row, display column within the row)`; `None` when scrolled out.
    pub fn cursor_screen_row(&self) -> Option<(usize, usize)> {
        let (row, _) = self.cursor();
        let (wrap_row, x) = if self.wrap_active() { self.cursor_wrapped_position() } else { (0, self.cursor_display_col()) };
        let rows = self.rows();
        let viewport = row_viewport::settle(&rows, RowViewport { top: self.scroll_offset, clip: self.scroll_clip });
        match row_viewport::locate(&rows, viewport, row, wrap_row, self.view_height) {
            row_viewport::Placement::Inside(screen_row) => Some((screen_row, x)),
            _ => None,
        }
    }

    /// After a wheel move the cursor is brought into the viewport: the cursor position to move to, on the nearest
    /// allowed visible screen row (`scrolloff` rows from the edges), keeping its column as far as the row allows.
    pub fn cursor_pulled_into_view(&self) -> Option<(usize, usize)> {
        if self.view_height == 0 {
            return None;
        }
        let (row, col) = self.cursor();
        let wrapped = self.wrap_active();
        let (wrap_row, x) = if wrapped { self.cursor_wrapped_position() } else { (0, self.cursor_display_col()) };
        let margin = self.scrolloff.min(self.view_height / 2);
        let (target_row, target_wrap_row) = {
            let rows = self.rows();
            let viewport = row_viewport::settle(&rows, RowViewport { top: self.scroll_offset, clip: self.scroll_clip });
            row_viewport::pull_cursor_into_view(&rows, viewport, (row, wrap_row), self.view_height, false, margin)
        };
        if (target_row, target_wrap_row) == (row, wrap_row) {
            return None;
        }
        if let Some(target) = self.live_rows().and_then(|live| live.target(target_row, target_wrap_row)) {
            // The cursor keeps its screen column as far as the row's text allows.
            let col = target.col_at(self.preferred_visual_x.unwrap_or(x));
            return Some((target.line, col.min(self.buffer.line_len(target.line))));
        }
        let target_col = if wrapped {
            let preferred_x = self.preferred_visual_x.unwrap_or(x);
            self.col_at_visual_pos(target_row, target_wrap_row, preferred_x, self.wrap_content_width())
        } else {
            col.min(self.buffer.line_len(target_row))
        };
        Some((target_row, target_col))
    }

    /// The `(logical line, display column)` under screen cell `(visual_y, visual_x)` of the text area.
    pub fn visual_to_logical_coords(&self, visual_y: usize, visual_x: usize) -> (usize, usize) {
        let rows = self.rows();
        let viewport = row_viewport::settle(&rows, RowViewport { top: self.scroll_offset, clip: self.scroll_clip });
        let Some((row, wrap_row)) = row_viewport::row_at(&rows, viewport, visual_y) else {
            if self.buffer.line_count() == 0 {
                return (0, 0);
            }
            let last_row = self.last_visible_row();
            return (last_row, self.buffer.line_len(last_row));
        };
        if let Some(target) = self.live_rows().and_then(|live| live.target(row, wrap_row)) {
            return (target.line, target.col_at(visual_x).min(self.buffer.line_len(target.line)));
        }
        if !self.wrap_active() {
            return (row, visual_x + self.h_scroll_offset);
        }
        (row, self.col_at_visual_pos(row, wrap_row, visual_x, self.wrap_content_width()))
    }

    /// Draw the pane's scrollbar through the shared row-viewport implementation.
    pub fn render_scrollbar(&self, f: &mut ratatui::Frame, theme: &crate::config::Theme, panel: Rect, rows: Rect) {
        let geometry = self.rows();
        let viewport = row_viewport::settle(&geometry, RowViewport { top: self.scroll_offset, clip: self.scroll_clip });
        row_viewport::render_scrollbar(f, theme, panel, rows, &geometry, viewport, rows.height as usize);
    }

    /// Center the cursor line on screen (zz command)
    pub fn center_cursor(&mut self) {
        let (cursor_row, _) = self.cursor();
        let half_height = self.view_height / 2;
        let row = self.visible_row_at_offset(cursor_row, -(half_height as isize));
        self.set_scroll_row(row);
    }

    /// Scroll so cursor line is at top of screen (zt command)
    pub fn scroll_cursor_to_top(&mut self) {
        let (cursor_row, _) = self.cursor();
        self.set_scroll_row(cursor_row);
    }

    /// Scroll so cursor line is at bottom of screen (zb command)
    pub fn scroll_cursor_to_bottom(&mut self) {
        let (cursor_row, _) = self.cursor();
        let row = self.visible_row_at_offset(cursor_row, -(self.view_height.saturating_sub(1) as isize));
        self.set_scroll_row(row);
    }
}
