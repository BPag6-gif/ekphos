//! The one row-granular scroll implementation shared by the rendered note and the editor.
//!
//! A viewport is `(top unit, rows clipped off that unit)`. A *unit* is whatever the pane lays out in
//! vertical order (a content item, a logical editor line) and it occupies one or more screen rows. The
//! pane only describes its row geometry through [`RowGeometry`]; wheel stepping, clamping, pulling the
//! cursor into view, keyboard follow and the scrollbar all live here and nowhere else.
use ratatui::{layout::Rect, Frame};

use super::scroll::{render_vertical_scrollbar, WHEEL_STEP};
use crate::config::Theme;

/// How many screen rows each unit of a pane occupies, in document order.
pub trait RowGeometry {
    fn unit_count(&self) -> usize;
    /// Screen rows of `unit`; 0 for a unit that is folded away or not shown.
    fn unit_height(&self, unit: usize) -> usize;
    /// The unit after `unit` (panes with folds override this to jump over hidden runs).
    fn next_unit(&self, unit: usize) -> Option<usize> {
        let next = unit + 1;
        (next < self.unit_count()).then_some(next)
    }
    fn prev_unit(&self, unit: usize) -> Option<usize> {
        unit.checked_sub(1)
    }
    /// Height the scrollbar counts for `unit` (panes may estimate it more cheaply than `unit_height`).
    fn bar_height(&self, unit: usize) -> usize {
        self.unit_height(unit)
    }
    /// `(scrollbar rows in the whole document, scrollbar rows above `unit`)`; one pass for panes that must sum.
    fn bar_extent(&self, unit: usize) -> (usize, usize) {
        let unit = unit.min(self.unit_count());
        (0..self.unit_count()).fold((0, 0), |(total, before), index| {
            let height = self.bar_height(index);
            (total + height, if index < unit { before + height } else { before })
        })
    }
}

/// A geometry given by closures, for panes whose heights are computed on the fly.
pub struct FnGeometry<'a> {
    pub count: usize,
    pub height: &'a dyn Fn(usize) -> usize,
    pub bar_height: &'a dyn Fn(usize) -> usize,
}

impl RowGeometry for FnGeometry<'_> {
    fn unit_count(&self) -> usize {
        self.count
    }
    fn unit_height(&self, unit: usize) -> usize {
        (self.height)(unit)
    }
    fn bar_height(&self, unit: usize) -> usize {
        (self.bar_height)(unit)
    }
}

/// The first visible screen row: `clip` rows of unit `top` are scrolled off above the pane.
/// Ordering is document order, so `a > b` means `a` is further down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct RowViewport {
    pub top: usize,
    pub clip: usize,
}

impl RowViewport {
    pub fn at(top: usize) -> Self {
        Self { top, clip: 0 }
    }
}

/// Wheel notches waiting for the next frame. One notch is `WHEEL_STEP` screen rows; the frame applies the
/// accumulated total once, so a burst of events costs one move however many arrive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WheelQueue {
    delta: i32,
    pending: bool,
}

impl WheelQueue {
    pub fn push(&mut self, down: bool) {
        let step = WHEEL_STEP as i32;
        self.delta = self.delta.saturating_add(if down { step } else { -step });
        self.pending = true;
    }

    /// Queue a move of `rows` screen rows (down positive): the fine step a held drag scrolls by, one row per tick.
    pub fn push_rows(&mut self, rows: i32) {
        self.delta = self.delta.saturating_add(rows);
        self.pending = true;
    }

    pub fn is_pending(&self) -> bool {
        self.pending
    }

    /// The rows to move since the last call (down positive), or `None` when no wheel event arrived.
    pub fn take(&mut self) -> Option<i32> {
        if !self.pending {
            return None;
        }
        self.pending = false;
        Some(std::mem::take(&mut self.delta))
    }
}

/// Normalise so that `clip` is smaller than the height of `top` (zero-height units are passed over).
pub fn settle<G: RowGeometry + ?Sized>(geometry: &G, mut viewport: RowViewport) -> RowViewport {
    let count = geometry.unit_count();
    if count == 0 {
        return RowViewport::default();
    }
    viewport.top = viewport.top.min(count - 1);
    while let Some(next) = geometry.next_unit(viewport.top) {
        let height = geometry.unit_height(viewport.top);
        if viewport.clip < height {
            break;
        }
        viewport.clip -= height;
        viewport.top = next;
    }
    viewport.clip = viewport.clip.min(geometry.unit_height(viewport.top).saturating_sub(1));
    viewport
}

/// Move by `delta` screen rows (down positive), stopping at the first row of the document. No end clamp.
pub fn scroll_by<G: RowGeometry + ?Sized>(geometry: &G, viewport: RowViewport, delta: isize) -> RowViewport {
    let mut viewport = settle(geometry, viewport);
    if delta >= 0 {
        viewport.clip = viewport.clip.saturating_add(delta as usize);
        return settle(geometry, viewport);
    }
    let mut up = delta.unsigned_abs();
    loop {
        if viewport.clip >= up {
            viewport.clip -= up;
            break;
        }
        up -= viewport.clip;
        match geometry.prev_unit(viewport.top) {
            Some(previous) => {
                viewport.top = previous;
                viewport.clip = geometry.unit_height(previous);
            }
            None => {
                viewport.clip = 0;
                break;
            }
        }
    }
    settle(geometry, viewport)
}

/// The furthest viewport: the last document row sits on the bottom screen row (or row 0 if all fits).
pub fn last_page<G: RowGeometry + ?Sized>(geometry: &G, view_height: usize) -> RowViewport {
    let view_height = view_height.max(1);
    let count = geometry.unit_count();
    if count == 0 {
        return RowViewport::default();
    }
    let mut page = RowViewport::default();
    let mut tail = 0usize;
    let mut unit = Some(count - 1);
    while let Some(index) = unit {
        unit = geometry.prev_unit(index);
        let height = geometry.unit_height(index);
        if height == 0 {
            continue;
        }
        if tail + height >= view_height {
            return RowViewport { top: index, clip: tail + height - view_height };
        }
        tail += height;
        page = RowViewport::at(index);
    }
    page
}

/// Apply the wheel total accumulated since the last frame: move `delta` rows, never past [`last_page`].
pub fn apply_wheel<G: RowGeometry + ?Sized>(geometry: &G, viewport: RowViewport, delta: i32, view_height: usize) -> RowViewport {
    #[cfg(test)]
    tests::WHEEL_CALLS.with(|calls| calls.set(calls.get() + 1));
    scroll_by(geometry, viewport, delta as isize).min(last_page(geometry, view_height))
}

/// What is on screen for a viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extent {
    /// Screen rows occupied (at most the view height).
    pub used: usize,
    /// The document's last row is on screen.
    pub reaches_end: bool,
    /// Units shown in full (a clipped top unit or a cut-off bottom unit is not one).
    pub first_full: Option<usize>,
    pub last_full: Option<usize>,
}

pub fn extent<G: RowGeometry + ?Sized>(geometry: &G, viewport: RowViewport, view_height: usize) -> Extent {
    let viewport = settle(geometry, viewport);
    let mut extent = Extent { used: 0, reaches_end: true, first_full: None, last_full: None };
    if geometry.unit_count() == 0 {
        return extent;
    }
    let mut unit = Some(viewport.top);
    let mut first = true;
    while let Some(index) = unit {
        unit = geometry.next_unit(index);
        let full_height = geometry.unit_height(index);
        if full_height == 0 {
            first = false;
            continue;
        }
        if extent.used >= view_height {
            extent.reaches_end = false;
            break;
        }
        let clipped = first && viewport.clip > 0;
        let height = if first { full_height.saturating_sub(viewport.clip) } else { full_height };
        first = false;
        if extent.used + height > view_height {
            extent.used = view_height;
            extent.reaches_end = false;
            break;
        }
        extent.used += height;
        if !clipped {
            extent.first_full.get_or_insert(index);
            extent.last_full = Some(index);
        }
    }
    extent
}

/// Where a cursor row lies relative to a viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    Above,
    /// Screen row inside the viewport (0 = top row).
    Inside(usize),
    Below,
}

/// Locate row `row` of `unit`. Bounded by the view height: walks only the units that can be on screen.
pub fn locate<G: RowGeometry + ?Sized>(geometry: &G, viewport: RowViewport, unit: usize, row: usize, view_height: usize) -> Placement {
    let viewport = settle(geometry, viewport);
    if unit < viewport.top || (unit == viewport.top && row < viewport.clip) {
        return Placement::Above;
    }
    let mut y = -(viewport.clip as isize);
    let mut current = viewport.top;
    loop {
        let height = geometry.unit_height(current);
        if current == unit {
            let screen = y + row.min(height.saturating_sub(1)) as isize;
            return if screen < 0 {
                Placement::Above
            } else if screen as usize >= view_height {
                Placement::Below
            } else {
                Placement::Inside(screen as usize)
            };
        }
        y += height as isize;
        if y >= view_height as isize {
            return Placement::Below;
        }
        match geometry.next_unit(current) {
            Some(next) if next <= unit => current = next,
            _ => return Placement::Below,
        }
    }
}

/// The `(unit, row within unit)` shown on screen row `screen_row`.
pub fn row_at<G: RowGeometry + ?Sized>(geometry: &G, viewport: RowViewport, screen_row: usize) -> Option<(usize, usize)> {
    let viewport = settle(geometry, viewport);
    if geometry.unit_count() == 0 {
        return None;
    }
    let target = screen_row as isize;
    let mut y = -(viewport.clip as isize);
    let mut unit = viewport.top;
    loop {
        let height = geometry.unit_height(unit) as isize;
        if target < y + height {
            return Some((unit, (target - y) as usize));
        }
        y += height;
        unit = geometry.next_unit(unit)?;
    }
}

fn at_document_start<G: RowGeometry + ?Sized>(geometry: &G, viewport: RowViewport) -> bool {
    if viewport.clip > 0 {
        return false;
    }
    let mut unit = viewport.top;
    while let Some(previous) = geometry.prev_unit(unit) {
        if geometry.unit_height(previous) > 0 {
            return false;
        }
        unit = previous;
    }
    true
}

/// What the cursor is: a single screen row (an editor cursor) or a span of rows that should be seen whole
/// (a content item).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorRows {
    pub unit: usize,
    pub first_row: usize,
    pub last_row: usize,
}

impl CursorRows {
    pub fn row(unit: usize, row: usize) -> Self {
        Self { unit, first_row: row, last_row: row }
    }
}

/// The screen rows the cursor may occupy after a wheel move: `margin` rows (scrolloff) away from the pane
/// edges, except where the viewport is at the document's start or end.
fn cursor_bounds<G: RowGeometry + ?Sized>(geometry: &G, viewport: RowViewport, view_height: usize, margin: usize) -> (usize, usize) {
    let used = extent(geometry, viewport, view_height);
    let margin = margin.min(view_height.saturating_sub(1) / 2);
    let low = if at_document_start(geometry, viewport) { 0 } else { margin };
    let last = view_height.min(used.used.max(1)) - 1;
    let high = if used.reaches_end { last } else { last.saturating_sub(margin) };
    (low, high.max(low))
}

/// After a wheel move the viewport stays where it is and the cursor is brought inside it.
///
/// `whole_units`: the cursor is a whole unit (content item) and moves to the nearest unit shown in full;
/// otherwise it is a single row (editor) and moves to the nearest allowed screen row, `margin` rows from the
/// edges. Returns the cursor `(unit, row)` to use.
pub fn pull_cursor_into_view<G: RowGeometry + ?Sized>(geometry: &G, viewport: RowViewport, cursor: (usize, usize), view_height: usize, whole_units: bool, margin: usize) -> (usize, usize) {
    let viewport = settle(geometry, viewport);
    if whole_units {
        let shown = extent(geometry, viewport, view_height);
        let first = shown.first_full.unwrap_or(viewport.top);
        let last = shown.last_full.unwrap_or(first);
        return (cursor.0.clamp(first, last.max(first)), 0);
    }
    let (low, high) = cursor_bounds(geometry, viewport, view_height, margin);
    let screen = match locate(geometry, viewport, cursor.0, cursor.1, view_height) {
        Placement::Above => low,
        Placement::Below => high,
        Placement::Inside(row) => row.clamp(low, high),
    };
    row_at(geometry, viewport, screen).unwrap_or(cursor)
}

/// Keyboard cursor moves scroll the minimum that keeps the cursor on screen (`margin` rows from the edges),
/// never past [`last_page`].
pub fn follow_cursor<G: RowGeometry + ?Sized>(geometry: &G, viewport: RowViewport, cursor: CursorRows, view_height: usize, margin: usize) -> RowViewport {
    let view_height = view_height.max(1);
    let viewport = settle(geometry, viewport);
    let margin = margin.min(view_height.saturating_sub(1) / 2);
    let low = if at_document_start(geometry, viewport) { 0 } else { margin };
    let reaches_end = extent(geometry, viewport, view_height).reaches_end;
    let high = if reaches_end { view_height - 1 } else { view_height - 1 - margin };
    let needs_up = match locate(geometry, viewport, cursor.unit, cursor.first_row, view_height) {
        Placement::Above => true,
        Placement::Inside(row) => row < low,
        Placement::Below => false,
    };
    if needs_up {
        return scroll_by(geometry, RowViewport { top: cursor.unit, clip: cursor.first_row }, -(margin as isize));
    }
    let needs_down = match locate(geometry, viewport, cursor.unit, cursor.last_row, view_height) {
        Placement::Above => false,
        Placement::Inside(row) => row > high,
        Placement::Below => true,
    };
    if needs_down {
        let aligned = scroll_by(geometry, RowViewport { top: cursor.unit, clip: cursor.last_row }, -((view_height - 1 - margin) as isize));
        return aligned.min(last_page(geometry, view_height)).max(viewport);
    }
    viewport
}

/// `(total rows, rows above the viewport)` for the scrollbar.
pub fn scrollbar_metrics<G: RowGeometry + ?Sized>(geometry: &G, viewport: RowViewport, view_height: usize) -> (usize, usize) {
    let viewport = settle(geometry, viewport);
    let (total, before) = geometry.bar_extent(viewport.top);
    let mut top = before + viewport.clip.min(geometry.bar_height(viewport.top));
    if extent(geometry, viewport, view_height).reaches_end {
        // The document's last row is on screen: the thumb sits at the bottom whatever the estimates said.
        top = top.max(total.saturating_sub(view_height));
    }
    (total, top)
}

/// The vertical scrollbar of a pane, in the right-hand column of `panel` across `rows`.
pub fn render_scrollbar<G: RowGeometry + ?Sized>(f: &mut Frame, theme: &Theme, panel: Rect, rows: Rect, geometry: &G, viewport: RowViewport, view_height: usize) {
    let (total, top) = scrollbar_metrics(geometry, viewport, view_height);
    render_vertical_scrollbar(f, theme, panel, rows, total, top, view_height);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        /// Counts calls of [`apply_wheel`], to prove both panes scroll through it.
        pub(crate) static WHEEL_CALLS: Cell<usize> = const { Cell::new(0) };
    }

    pub(crate) fn wheel_calls() -> usize {
        WHEEL_CALLS.with(Cell::get)
    }

    struct Heights(Vec<usize>);

    impl RowGeometry for Heights {
        fn unit_count(&self) -> usize {
            self.0.len()
        }
        fn unit_height(&self, unit: usize) -> usize {
            self.0[unit]
        }
    }

    fn vp(top: usize, clip: usize) -> RowViewport {
        RowViewport { top, clip }
    }

    #[test]
    fn wheel_step_is_whole_screen_rows_and_crosses_units() {
        let g = Heights(vec![5, 1, 3, 20]);
        assert_eq!(scroll_by(&g, vp(0, 0), 1), vp(0, 1));
        assert_eq!(scroll_by(&g, vp(0, 0), 5), vp(1, 0));
        assert_eq!(scroll_by(&g, vp(0, 0), 7), vp(2, 1));
        assert_eq!(scroll_by(&g, vp(2, 1), -2), vp(1, 0));
        assert_eq!(scroll_by(&g, vp(2, 1), -3), vp(0, 4));
        assert_eq!(scroll_by(&g, vp(0, 3), -10), vp(0, 0), "stops at row 0");
        let mut queue = WheelQueue::default();
        assert_eq!(queue.take(), None);
        queue.push(true);
        queue.push(true);
        queue.push(false);
        assert_eq!(queue.take(), Some(WHEEL_STEP as i32));
        assert_eq!(queue.take(), None);
    }

    #[test]
    fn wheel_clamps_at_the_last_row_and_at_row_zero() {
        let g = Heights(vec![5, 1, 3, 20]);
        // 29 rows, 10 visible: the last page starts at row 19 = unit 3, clip 10.
        assert_eq!(last_page(&g, 10), vp(3, 10));
        assert_eq!(apply_wheel(&g, vp(0, 0), 1000, 10), vp(3, 10));
        assert_eq!(apply_wheel(&g, vp(3, 10), 1, 10), vp(3, 10));
        assert_eq!(apply_wheel(&g, vp(3, 10), -1, 10), vp(3, 9));
        assert_eq!(apply_wheel(&g, vp(3, 10), -1000, 10), vp(0, 0));
        // Everything fits: nothing to scroll.
        assert_eq!(apply_wheel(&Heights(vec![2, 2]), vp(0, 0), 5, 10), vp(0, 0));
    }

    #[test]
    fn folded_units_take_no_rows() {
        let g = Heights(vec![2, 0, 0, 3, 0]);
        assert_eq!(scroll_by(&g, vp(0, 0), 2), vp(3, 0));
        assert_eq!(scroll_by(&g, vp(3, 0), -1), vp(0, 1));
        assert_eq!(last_page(&g, 4), vp(0, 1));
    }

    #[test]
    fn cursor_is_pulled_to_the_nearest_visible_row_with_scrolloff() {
        let g = Heights(vec![4; 20]);
        let view = vp(5, 2); // rows 22.. of the document
        // Cursor far above: lands on the first allowed screen row (0 + margin 1).
        assert_eq!(pull_cursor_into_view(&g, view, (0, 0), 10, false, 1), (5, 3));
        // Cursor far below: lands on the last allowed row (view 10, margin 1 -> screen row 8).
        let below = pull_cursor_into_view(&g, view, (19, 0), 10, false, 1);
        assert_eq!(locate(&g, view, below.0, below.1, 10), Placement::Inside(8));
        // Inside: untouched.
        assert_eq!(pull_cursor_into_view(&g, view, (6, 1), 10, false, 1), (6, 1));
        // At the document start there is no margin to keep above the cursor.
        assert_eq!(pull_cursor_into_view(&g, vp(0, 0), (0, 0), 10, false, 3), (0, 0));
        // At the end the cursor may sit on the very last row.
        let end = last_page(&g, 10);
        assert_eq!(pull_cursor_into_view(&g, end, (19, 3), 10, false, 3), (19, 3));
        // Whole-unit cursors move to the nearest unit shown in full.
        assert_eq!(pull_cursor_into_view(&g, view, (0, 0), 10, true, 0), (6, 0));
        assert_eq!(pull_cursor_into_view(&g, view, (19, 0), 10, true, 0), (7, 0));
    }

    #[test]
    fn keyboard_follow_scrolls_the_minimum() {
        let g = Heights(vec![3; 30]);
        let cursor = |unit, row| CursorRows::row(unit, row);
        // Visible, outside the margin: no scroll.
        assert_eq!(follow_cursor(&g, vp(2, 0), cursor(4, 1), 10, 2), vp(2, 0));
        // One row too far down: scroll exactly one row.
        let at_edge = locate(&g, vp(2, 0), 5, 0, 10);
        assert_eq!(at_edge, Placement::Inside(9));
        assert_eq!(follow_cursor(&g, vp(2, 0), cursor(5, 0), 10, 0), vp(2, 0));
        assert_eq!(follow_cursor(&g, vp(2, 0), cursor(5, 1), 10, 0), vp(2, 1));
        // Scrolloff 2 keeps two rows below the cursor.
        assert_eq!(follow_cursor(&g, vp(2, 0), cursor(4, 2), 10, 2), vp(2, 1), "row 8 is inside the margin: scroll 1");
        // Above the viewport: the cursor row lands `margin` rows from the top.
        assert_eq!(follow_cursor(&g, vp(10, 0), cursor(9, 2), 10, 1), vp(9, 1));
        // Far jump below: aligned so the cursor sits on the bottom (margin 0).
        assert_eq!(locate(&g, follow_cursor(&g, vp(0, 0), cursor(25, 0), 10, 0), 25, 0, 10), Placement::Inside(9));
        // Near the end the viewport never passes the last page.
        assert_eq!(follow_cursor(&g, vp(0, 0), cursor(29, 2), 10, 3), last_page(&g, 10));
        // A whole-unit cursor (taller than one row) is shown in full.
        let tall = CursorRows { unit: 8, first_row: 0, last_row: 2 };
        let scrolled = follow_cursor(&g, vp(0, 0), tall, 10, 0);
        assert_eq!(locate(&g, scrolled, 8, 2, 10), Placement::Inside(9));
    }

    #[test]
    fn scrollbar_counts_rows_and_pins_the_thumb_at_the_end() {
        let g = Heights(vec![5, 1, 3, 20]);
        assert_eq!(scrollbar_metrics(&g, vp(0, 0), 10), (29, 0));
        assert_eq!(scrollbar_metrics(&g, vp(1, 0), 10), (29, 5));
        assert_eq!(scrollbar_metrics(&g, vp(3, 4), 10), (29, 13));
        assert_eq!(scrollbar_metrics(&g, last_page(&g, 10), 10), (29, 19));
    }

    #[test]
    fn extent_reports_what_is_fully_shown() {
        let g = Heights(vec![4, 4, 4, 4]);
        let shown = extent(&g, vp(0, 1), 8);
        assert_eq!((shown.used, shown.first_full, shown.last_full, shown.reaches_end), (8, Some(1), Some(1), false));
        let end = extent(&g, vp(2, 0), 8);
        assert_eq!((end.used, end.last_full, end.reaches_end), (8, Some(3), true));
        assert_eq!(row_at(&g, vp(0, 1), 3), Some((1, 0)));
    }
}
