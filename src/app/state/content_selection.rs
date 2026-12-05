//! Selecting text in the read-only note.
//!
//! The note is drawn from rendered items, but a selection lives in the *source*: an anchor and a head, each a
//! `(source line, character column)` found by `crate::ui::content::view_source_position` (the same mapping the
//! live editor uses for clicks). Copying slices the Markdown source between them, so what lands on the clipboard
//! is the Markdown that produced the selected text, hidden markup included; painting asks the item renderers
//! which cells fall inside the range (`ui::content::selection_paint`).
//!
//! A press on rendered text starts a [`ContentDrag`]. If the pointer never leaves its cell, releasing is a click
//! and the press's action (follow a link, toggle a task, fold a heading) runs then; if it moves, the press becomes
//! a selection that follows the pointer, scrolls the note while the pointer is held at an edge (through the shared
//! `row_viewport` wheel queue) and is copied when the button is released.
use super::*;
use crate::ui::regions::{content_item_at, ContentHit};

/// `(source line, character column)`.
pub type SourcePos = (usize, usize);

/// Pointer within this many rows of the top or bottom edge of the note scrolls it while a selection is dragged.
const EDGE_ROWS: u16 = 2;
/// Presses closer together than this, on the same cell, count as a double or triple click.
const MULTI_CLICK: std::time::Duration = std::time::Duration::from_millis(400);

/// A selection in the source of the active document, as a terminal makes one: `anchor` and `head` are the
/// characters under the pointer when the drag began and where it is now, and both are part of the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentSelection {
    pub anchor: SourcePos,
    pub head: SourcePos,
    /// `document_generation` the positions belong to; a changed document drops the selection.
    pub generation: u64,
    /// Exactly the characters from `anchor` to `head` (a double or triple click), without extending to the
    /// ends of lines (see [`App::content_selection_range`]).
    pub exact: bool,
}

impl ContentSelection {
    /// The characters from the earlier to the later of the two ends, as `(start, last)` (`last` included).
    pub fn ordered(&self) -> (SourcePos, SourcePos) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }
}

/// A left press on the note that may turn into a selection.
#[derive(Clone, Debug)]
pub struct ContentDrag {
    /// What a click without movement does, run on release.
    pub pending: Option<ContentHit>,
    pub origin: (u16, u16),
    pub pointer: (u16, u16),
    pub anchor: Option<SourcePos>,
    /// The press made a selection: the pointer left the cell it pressed on, or it was a double or triple click.
    pub moved: bool,
    /// The pointer left the cell it pressed on: the selection's head follows it (and scrolls the note at the edges).
    pub dragging: bool,
}

/// The slice of `line` between character columns `from` and `to`.
fn char_slice(line: &str, from: usize, to: usize) -> &str {
    let mut indices = line.char_indices().map(|(index, _)| index).chain(std::iter::once(line.len()));
    let start = indices.clone().nth(from).unwrap_or(line.len());
    let end = indices.nth(to).unwrap_or(line.len());
    &line[start.min(end)..end]
}

/// Character class for double-click word selection: 0 word, 1 space, 2 anything else.
fn char_class(character: char) -> u8 {
    if character.is_alphanumeric() || character == '_' {
        0
    } else if character.is_whitespace() {
        1
    } else {
        2
    }
}

/// The run of same-class characters around column `col` of `line`, as `(start, end)` columns.
fn word_bounds(line: &str, col: usize) -> (usize, usize) {
    let characters: Vec<char> = line.chars().collect();
    if characters.is_empty() {
        return (0, 0);
    }
    let col = col.min(characters.len() - 1);
    let class = char_class(characters[col]);
    let start = (0..col).rev().take_while(|&index| char_class(characters[index]) == class).last().unwrap_or(col);
    let end = (col + 1..characters.len()).take_while(|&index| char_class(characters[index]) == class).last().map_or(col + 1, |last| last + 1);
    (start, end)
}

impl App {
    pub(crate) fn live_content_selection(&self) -> Option<ContentSelection> {
        self.document.content_selection.filter(|selection| selection.generation == self.document.document_generation)
    }

    /// The first and last source column the rendered line `line` shows a character of.
    fn content_line_extent(&self, line: usize) -> Option<(usize, usize)> {
        let index = self.document.content_items.iter().position(|item| !matches!(item, ContentItem::TagBadges) && item.source_line() == line)?;
        crate::ui::view_line_extent(self, index, self.state.content_area.width)
    }

    /// The selected source span of the note, `(start, end)` with `end` exclusive; `None` without a selection.
    ///
    /// Both characters under the pointer are included. A selection that starts at or before the first rendered
    /// character of its line starts at the beginning of the source line (so its `# `, `- `, `> `, `1. `, `- [ ] `
    /// is copied), and one that reaches the last rendered character of its line takes the rest of the line
    /// (closing `**`, the `](url)` of a link, ...), so whole lines copy as clean Markdown.
    pub fn content_selection_range(&self) -> Option<(SourcePos, SourcePos)> {
        let selection = self.live_content_selection()?;
        let document = self.document.active_document.as_ref()?;
        let line_len = |line: usize| document.line(line).map_or(0, |text| text.chars().count());
        let (mut start, last) = selection.ordered();
        let mut end = (last.0, (last.1 + 1).min(line_len(last.0)));
        if !selection.exact {
            if self.content_line_extent(start.0).is_some_and(|(first, _)| start.1 <= first) {
                start.1 = 0;
            }
            if self.content_line_extent(last.0).is_some_and(|(_, shown_last)| last.1 >= shown_last) {
                end.1 = line_len(last.0);
            }
        }
        (start != end).then_some((start, end))
    }

    /// Whether anything is selected (cheap: no rendering, unlike [`Self::content_selection_range`]).
    pub fn content_has_selection(&self) -> bool {
        let Some(selection) = self.live_content_selection() else { return false };
        selection.anchor != selection.head || self.document.active_document.as_ref().is_some_and(|document| document.line(selection.anchor.0).is_some_and(|text| text.chars().count() > selection.anchor.1))
    }

    pub fn clear_content_selection(&mut self) {
        self.document.content_selection = None;
        self.document.content_drag = None;
    }

    /// Whether a selection drag is in progress (the continuous scroll tick runs while it is).
    pub fn content_drag_active(&self) -> bool {
        self.document.content_drag.as_ref().is_some_and(|drag| drag.dragging)
    }

    /// Whether any pane has a held-button selection drag that the continuous scroll tick should serve.
    pub fn selection_drag_active(&self) -> bool {
        match self.editor.mode {
            Mode::Edit => self.editor.mouse_button_held && (self.editor.has_selection() || (self.state.config.editor.mode == EditingMode::Helix && self.editor.helix_primary().is_some_and(|selection| selection.anchor != selection.head))),
            Mode::Normal => self.content_drag_active(),
        }
    }

    /// The Markdown source of the selection.
    pub fn content_selection_text(&self) -> Option<String> {
        let ((start_line, start_col), (end_line, end_col)) = self.content_selection_range()?;
        let document = self.document.active_document.as_ref()?;
        let mut text = String::new();
        for line in start_line..=end_line {
            let source = document.line(line).unwrap_or("");
            let from = if line == start_line { start_col } else { 0 };
            let to = if line == end_line { end_col } else { usize::MAX };
            if line > start_line {
                text.push('\n');
            }
            text.push_str(char_slice(source, from, to));
        }
        Some(text)
    }

    /// Put the selection's Markdown on the system clipboard. Returns whether anything was copied.
    pub fn copy_content_selection(&mut self) -> bool {
        let Some(text) = self.content_selection_text().filter(|text| !text.is_empty()) else { return false };
        if let Err(error) = self.clipboard().set_text(&text) {
            self.show_error_toast(format!("Couldn't copy the selection: {error}"));
            return false;
        }
        true
    }

    /// The source position under screen cell `(column, row)` of the note. A pointer above the first visible
    /// item resolves to its start and one below the last to its end, so dragging past the text selects up to it.
    pub fn content_pos_at(&self, column: u16, row: u16) -> Option<SourcePos> {
        let rects = &self.state.content_item_rects;
        let (_, first) = rects.first()?;
        let (_, last) = rects.last()?;
        let (row, column) = if row < first.y {
            (first.y, 0)
        } else if row >= last.bottom() {
            (last.bottom() - 1, u16::MAX)
        } else {
            (row, column)
        };
        let (item, rect, clip) = content_item_at(self, row)?;
        let x = if column == u16::MAX { usize::from(rect.width) } else { usize::from(column.saturating_sub(rect.x)) };
        crate::ui::view_source_position(self, item, rect.width, usize::from(row - rect.y + clip), x)
    }

    /// A left press at `(column, row)` on the note. `hit` is what the press would click; its action is held back
    /// until the button is released without the pointer having moved.
    pub fn begin_content_drag(&mut self, column: u16, row: u16, hit: Option<ContentHit>) {
        let now = std::time::Instant::now();
        let clicks = match self.document.last_content_click {
            Some((when, cell, count)) if cell == (column, row) && now.duration_since(when) < MULTI_CLICK => count % 3 + 1,
            _ => 1,
        };
        self.document.last_content_click = Some((now, (column, row), clicks));
        self.document.content_selection = None;
        let pos = self.content_pos_at(column, row);
        let mut drag = ContentDrag { pending: hit, origin: (column, row), pointer: (column, row), anchor: pos, moved: false, dragging: false };
        if let (true, Some((line, col))) = (clicks > 1, pos) {
            let text = self.document.active_document.as_ref().and_then(|document| document.line(line)).unwrap_or("");
            let (start, end) = if clicks == 2 { word_bounds(text, col) } else { (0, text.chars().count()) };
            drag.anchor = Some((line, start));
            drag.pending = None;
            drag.moved = true;
            self.document.content_selection = Some(ContentSelection { anchor: (line, start), head: (line, end.saturating_sub(1).max(start)), generation: self.document.document_generation, exact: true });
        }
        self.document.content_drag = Some(drag);
    }

    /// The pointer moved with the button held: extend the selection to it.
    pub fn drag_content(&mut self, column: u16, row: u16) {
        let Some(drag) = self.document.content_drag.as_mut() else { return };
        drag.pointer = (column, row);
        if !drag.moved && (column, row) == drag.origin {
            return;
        }
        drag.moved = true;
        drag.dragging = true;
        drag.pending = None;
        self.follow_content_pointer();
        let direction = self.content_scroll_direction(row);
        self.scroll_content_drag(direction);
    }

    /// Move the selection's head to the cell under the pointer, against the geometry of the frame on screen.
    /// Runs on every drag event and again after every frame, so a note scrolling under a held pointer keeps
    /// extending the selection.
    pub fn follow_content_pointer(&mut self) {
        let Some(drag) = self.document.content_drag.as_ref().filter(|drag| drag.dragging) else { return };
        let (pointer, anchor) = (drag.pointer, drag.anchor);
        let Some(head) = self.content_pos_at(pointer.0, pointer.1) else { return };
        let anchor = self.document.content_selection.map_or(anchor.unwrap_or(head), |selection| selection.anchor);
        self.document.content_selection = Some(ContentSelection { anchor, head, generation: self.document.document_generation, exact: false });
    }

    /// The button went up. Returns the press's click when the pointer never moved; otherwise copies the selection.
    pub fn finish_content_drag(&mut self) -> Option<ContentHit> {
        let drag = self.document.content_drag.take()?;
        if drag.moved {
            self.copy_content_selection();
            return None;
        }
        drag.pending
    }

    /// Scroll direction a held drag at screen row `row` asks for: -1 up, 1 down, 0 none.
    pub fn content_scroll_direction(&self, row: u16) -> i8 {
        let area = self.state.content_area;
        if area.height == 0 {
            return 0;
        }
        let edge = EDGE_ROWS.min(area.height);
        let at_top = self.document.content_scroll_offset <= 1 && self.document.content_scroll_rows.1 == 0;
        if row < area.y.saturating_add(edge) && !at_top {
            -1
        } else if row >= area.bottom().saturating_sub(edge) {
            1
        } else {
            0
        }
    }

    /// Scroll the note one screen row (`direction` -1 up, 1 down) through the shared row-viewport wheel queue;
    /// the next frame applies it, clamps it to the last page and re-targets the selection head.
    pub fn scroll_content_drag(&mut self, direction: i8) {
        if direction == 0 {
            return;
        }
        self.document.content_wheel.push_rows(i32::from(direction));
        self.document.content_viewport_pinned = true;
    }

    /// One tick of the held-drag scroll: scroll while the pointer sits at an edge.
    pub fn tick_content_drag_scroll(&mut self) {
        let Some(row) = self.document.content_drag.as_ref().filter(|drag| drag.dragging).map(|drag| drag.pointer.1) else { return };
        let direction = self.content_scroll_direction(row);
        self.scroll_content_drag(direction);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn char_slice_counts_characters_not_bytes() {
        assert_eq!(char_slice("a宽b**c", 1, 4), "宽b*");
        assert_eq!(char_slice("abc", 2, usize::MAX), "c");
        assert_eq!(char_slice("abc", 5, 9), "");
        assert_eq!(char_slice("abc", 2, 1), "");
    }

    #[test]
    fn the_ends_are_ordered_whichever_way_the_drag_went() {
        let forwards = ContentSelection { anchor: (3, 4), head: (5, 0), generation: 0, exact: false };
        let backwards = ContentSelection { anchor: (5, 0), head: (3, 4), generation: 0, exact: false };
        assert_eq!(forwards.ordered(), ((3, 4), (5, 0)));
        assert_eq!(backwards.ordered(), forwards.ordered());
    }

    #[test]
    fn double_click_selects_the_run_of_the_same_kind_of_character() {
        assert_eq!(word_bounds("say **bold_word**!", 7), (6, 15));
        assert_eq!(word_bounds("say **bold_word**!", 3), (3, 4));
        assert_eq!(word_bounds("say **bold_word**!", 4), (4, 6));
        assert_eq!(word_bounds("abc", 99), (0, 3));
        assert_eq!(word_bounds("", 0), (0, 0));
    }
}
