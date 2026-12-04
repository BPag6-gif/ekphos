//! The design editor state machine: tools driven by pointer events in canvas cells, the scratch layer
//! previewed during a gesture, undo/redo and the selection. Tool behaviour follows asciiflow's
//! `draw/*.ts` (MIT; see the module docs of [`crate::design`]).

use std::collections::HashSet;

use super::glyphs::{self, connect, connectable, connects, disconnect};
use super::snap::snap;
use super::{clamp, Dir, Grid, Layer, Pos};

/// Undo depth (asciiflow keeps 50; text grids are small, so keep more).
const MAX_UNDO: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select,
    Box,
    Line,
    Arrow,
    Freeform,
    Text,
    Erase,
}

impl Tool {
    /// Tool-strip order; the strip numbers them 1–7.
    pub const ALL: [Tool; 7] = [Tool::Select, Tool::Box, Tool::Line, Tool::Arrow, Tool::Freeform, Tool::Text, Tool::Erase];

    pub const fn label(self) -> &'static str {
        match self {
            Tool::Select => "Select",
            Tool::Box => "Box",
            Tool::Line => "Line",
            Tool::Arrow => "Arrow",
            Tool::Freeform => "Draw",
            Tool::Text => "Text",
            Tool::Erase => "Erase",
        }
    }

    /// The letter shortcut (the digit is the position in [`Tool::ALL`], 1-based).
    pub const fn key(self) -> char {
        match self {
            Tool::Select => 's',
            Tool::Box => 'b',
            Tool::Line => 'l',
            Tool::Arrow => 'a',
            Tool::Freeform => 'd',
            Tool::Text => 't',
            Tool::Erase => 'e',
        }
    }

    pub fn from_key(c: char) -> Option<Tool> {
        if let Some(digit) = c.to_digit(10) {
            return (1..=Tool::ALL.len() as u32).contains(&digit).then(|| Tool::ALL[digit as usize - 1]);
        }
        Tool::ALL.into_iter().find(|tool| tool.key() == c)
    }
}

/// An inclusive rectangle of cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl CellRect {
    pub fn from_corners(a: Pos, b: Pos) -> Self {
        Self { left: a.0.min(b.0), top: a.1.min(b.1), right: a.0.max(b.0), bottom: a.1.max(b.1) }
    }

    pub fn contains(&self, (x, y): Pos) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }

    fn shifted(self, (dx, dy): Pos) -> Self {
        Self { left: self.left + dx, top: self.top + dy, right: self.right + dx, bottom: self.bottom + dy }
    }
}

#[derive(Debug, Clone)]
enum Drag {
    /// Box / Line / Arrow / Erase: the shape between the press and the pointer. `horizontal_first` is latched
    /// from the first movement away from the press (the line's first leg follows the drag direction).
    Shape {
        start: Pos,
        end: Pos,
        horizontal_first: Option<bool>,
        flip: bool,
    },
    Freeform {
        last: Pos,
    },
    /// Rubber-band selection.
    Band {
        start: Pos,
    },
    /// Dragging the selected cells.
    Move {
        grab: Pos,
        rect: CellRect,
        cells: Vec<(Pos, char)>,
        delta: Pos,
    },
}

/// Where typed text goes, and the column Enter returns to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextCursor {
    pub pos: Pos,
    pub line_start: i32,
}

#[derive(Debug, Clone)]
pub struct DesignEditor {
    grid: Grid,
    scratch: Layer,
    pub tool: Tool,
    /// Pure-ASCII mode (`+-|>`); the grid always stores Unicode box drawing.
    pub ascii: bool,
    /// The freeform tool's character.
    pub brush: char,
    drag: Option<Drag>,
    selection: Option<CellRect>,
    text: Option<TextCursor>,
    undo: Vec<Layer>,
    redo: Vec<Layer>,
    revision: u64,
}

impl Default for DesignEditor {
    fn default() -> Self {
        Self { grid: Grid::default(), scratch: Layer::default(), tool: Tool::Box, ascii: false, brush: 'x', drag: None, selection: None, text: None, undo: Vec::new(), redo: Vec::new(), revision: 0 }
    }
}

impl DesignEditor {
    /// Load a drawing. ASCII drawings are read back into box drawing so the connection logic works on them.
    pub fn from_text(text: &str, ascii: bool) -> Self {
        let grid = if ascii { unicode_from_ascii(&Grid::from_text(text)) } else { Grid::from_text(text) };
        Self { grid, ascii, ..Self::default() }
    }

    /// The drawing as stored in the file (committed cells only; in the current character set).
    pub fn to_text(&self) -> String {
        self.grid.to_text(self.ascii)
    }

    pub fn grid(&self) -> &Grid {
        &self.grid
    }

    /// Increments on every committed change (drawing, undo, redo); autosave compares it.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn selection(&self) -> Option<CellRect> {
        self.selection
    }

    pub fn text_cursor(&self) -> Option<TextCursor> {
        self.text
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// What a cell shows: the scratch preview over the committed grid, in the current character set.
    pub fn display_cell(&self, pos: Pos) -> char {
        let c = self.scratch.get(pos).unwrap_or_else(|| self.grid.get(pos));
        if self.ascii {
            glyphs::to_ascii(c)
        } else {
            c
        }
    }

    pub fn set_tool(&mut self, tool: Tool) {
        self.finish_text();
        self.cancel_drag();
        if tool != Tool::Select {
            self.selection = None;
        }
        self.tool = tool;
    }

    pub fn toggle_ascii(&mut self) {
        self.ascii = !self.ascii;
        self.revision += 1;
    }

    pub fn clear_selection(&mut self) {
        self.selection = None;
    }

    /// Abandon an in-progress gesture (its preview disappears; nothing is committed).
    pub fn cancel_drag(&mut self) {
        if self.drag.take().is_some() {
            self.scratch.clear();
        }
    }

    // ── pointer ─────────────────────────────────────────────────────────────────────────────────────

    /// Mouse press at `pos`. `flip` (shift) inverts the line orientation as in asciiflow.
    pub fn pointer_down(&mut self, pos: Pos, flip: bool) {
        let pos = clamp(pos);
        self.finish_text();
        self.cancel_drag();
        match self.tool {
            Tool::Select => {
                if let Some(rect) = self.selection.filter(|rect| rect.contains(pos)) {
                    let cells = (rect.top..=rect.bottom).flat_map(|y| (rect.left..=rect.right).map(move |x| (x, y))).map(|p| (p, self.grid.get(p))).filter(|(_, c)| *c != ' ').collect();
                    self.drag = Some(Drag::Move { grab: pos, rect, cells, delta: (0, 0) });
                } else {
                    self.selection = None;
                    self.drag = Some(Drag::Band { start: pos });
                }
            }
            Tool::Box | Tool::Line | Tool::Arrow | Tool::Erase => {
                self.drag = Some(Drag::Shape { start: pos, end: pos, horizontal_first: None, flip });
                self.redraw_shape();
            }
            Tool::Freeform => {
                self.scratch.set(pos, self.brush);
                self.drag = Some(Drag::Freeform { last: pos });
            }
            Tool::Text => {
                self.text = Some(TextCursor { pos, line_start: pos.0 });
            }
        }
    }

    pub fn pointer_drag(&mut self, pos: Pos, flip: bool) {
        let pos = clamp(pos);
        match &mut self.drag {
            Some(Drag::Shape { start, end, horizontal_first, flip: drag_flip }) => {
                *end = pos;
                *drag_flip = flip;
                if horizontal_first.is_none() && pos != *start {
                    *horizontal_first = Some((pos.0 - start.0).abs() >= (pos.1 - start.1).abs());
                }
                self.redraw_shape();
            }
            Some(Drag::Freeform { last }) => {
                let from = *last;
                *last = pos;
                for cell in cells_between(from, pos) {
                    self.scratch.set(cell, self.brush);
                }
            }
            Some(Drag::Band { start }) => {
                self.selection = Some(CellRect::from_corners(*start, pos));
            }
            Some(Drag::Move { grab, delta, .. }) => {
                *delta = (pos.0 - grab.0, pos.1 - grab.1);
                self.redraw_move();
            }
            None => {}
        }
    }

    pub fn pointer_up(&mut self, pos: Pos, flip: bool) {
        self.pointer_drag(pos, flip);
        match self.drag.take() {
            Some(Drag::Shape { start, end, .. }) => {
                // A plain click with the line tools draws nothing (asciiflow would leave a stray cell).
                if start == end && matches!(self.tool, Tool::Line | Tool::Arrow) {
                    self.scratch.clear();
                } else {
                    self.commit();
                }
            }
            Some(Drag::Freeform { .. }) => self.commit(),
            Some(Drag::Band { start }) => {
                let pos = clamp(pos);
                self.selection = (start != pos).then(|| CellRect::from_corners(start, pos));
            }
            Some(Drag::Move { rect, delta, .. }) => {
                self.commit();
                self.selection = Some(rect.shifted(delta));
            }
            None => {}
        }
    }

    // ── keyboard text ───────────────────────────────────────────────────────────────────────────────

    /// Type `c` at the text cursor. Returns false when no text cursor is placed.
    pub fn type_char(&mut self, c: char) -> bool {
        let Some(cursor) = self.text.as_mut() else { return false };
        self.scratch.set(cursor.pos, c);
        cursor.pos = clamp((cursor.pos.0 + 1, cursor.pos.1));
        true
    }

    /// Enter: the next line, back at the column typing started in.
    pub fn text_newline(&mut self) -> bool {
        let Some(cursor) = self.text.as_mut() else { return false };
        cursor.pos = clamp((cursor.line_start, cursor.pos.1 + 1));
        true
    }

    /// Backspace writes a space to the left (so it also clears committed text underneath).
    pub fn text_backspace(&mut self) -> bool {
        let Some(cursor) = self.text.as_mut() else { return false };
        cursor.pos = clamp((cursor.pos.0 - 1, cursor.pos.1));
        self.scratch.set(cursor.pos, ' ');
        true
    }

    pub fn text_move(&mut self, dir: Dir) -> bool {
        let Some(cursor) = self.text.as_mut() else { return false };
        cursor.pos = clamp(dir.step(cursor.pos));
        if matches!(dir, Dir::Up | Dir::Down) {
            cursor.line_start = cursor.pos.0.min(cursor.line_start);
        }
        true
    }

    /// Commit typed text and drop the text cursor.
    pub fn finish_text(&mut self) {
        if self.text.take().is_some() {
            self.commit();
        }
    }

    // ── selection ───────────────────────────────────────────────────────────────────────────────────

    /// Erase the selected cells (disconnecting what touched them). Returns false without a selection.
    pub fn delete_selection(&mut self) -> bool {
        let Some(rect) = self.selection.take() else { return false };
        self.cancel_drag();
        self.erase_rect(rect);
        self.commit();
        true
    }

    /// The selected cells as text (rows right-trimmed), if anything is selected.
    pub fn selection_text(&self) -> Option<String> {
        let rect = self.selection?;
        let rows: Vec<String> = (rect.top..=rect.bottom).map(|y| (rect.left..=rect.right).map(|x| self.display_cell((x, y))).collect::<String>().trim_end().to_string()).collect();
        Some(rows.join("\n"))
    }

    /// What "copy" puts on the clipboard: the selection, else the whole drawing.
    pub fn copy_text(&self) -> String {
        self.selection_text().unwrap_or_else(|| self.to_text())
    }

    // ── history ─────────────────────────────────────────────────────────────────────────────────────

    pub fn undo(&mut self) -> bool {
        self.finish_text();
        self.cancel_drag();
        let Some(layer) = self.undo.pop() else { return false };
        let inverse = self.grid.apply(&layer);
        self.redo.push(inverse);
        self.selection = None;
        self.revision += 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        self.finish_text();
        self.cancel_drag();
        let Some(layer) = self.redo.pop() else { return false };
        let inverse = self.grid.apply(&layer);
        self.undo.push(inverse);
        self.selection = None;
        self.revision += 1;
        true
    }

    fn commit(&mut self) {
        if self.scratch.is_empty() {
            return;
        }
        let scratch = std::mem::take(&mut self.scratch);
        let undo = self.grid.apply(&scratch);
        if undo.is_empty() {
            return;
        }
        self.undo.push(undo);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.revision += 1;
    }

    // ── shape previews ──────────────────────────────────────────────────────────────────────────────

    fn redraw_shape(&mut self) {
        let Some(Drag::Shape { start, end, horizontal_first, flip }) = self.drag.clone() else { return };
        self.scratch.clear();
        match self.tool {
            Tool::Box => self.draw_box(start, end),
            Tool::Line | Tool::Arrow => self.draw_line(start, end, horizontal_first.unwrap_or(true) != flip, self.tool == Tool::Arrow),
            Tool::Erase => self.erase_rect(CellRect::from_corners(start, end)),
            _ => {}
        }
    }

    fn draw_box(&mut self, start: Pos, end: Pos) {
        let rect = CellRect::from_corners(start, end);
        let mut layer = Layer::default();
        if rect.left != rect.right {
            for x in rect.left..=rect.right {
                layer.set((x, rect.top), glyphs::H);
                layer.set((x, rect.bottom), glyphs::H);
            }
        }
        if rect.top != rect.bottom {
            for y in rect.top..=rect.bottom {
                layer.set((rect.left, y), glyphs::V);
                layer.set((rect.right, y), glyphs::V);
            }
        }
        if rect.left != rect.right && rect.top != rect.bottom {
            layer.set((rect.left, rect.top), glyphs::TL);
            layer.set((rect.right, rect.top), glyphs::TR);
            layer.set((rect.right, rect.bottom), glyphs::BR);
            layer.set((rect.left, rect.bottom), glyphs::BL);
        }
        let corrections = snap(&layer, &self.grid, &HashSet::new());
        layer.set_from(&corrections);
        self.scratch = layer;
    }

    fn draw_line(&mut self, start: Pos, end: Pos, horizontal_first: bool, arrow: bool) {
        let mut layer = elbow_line(start, end, horizontal_first);
        if arrow {
            let head = if end.0 == start.0 {
                if end.1 < start.1 {
                    glyphs::ARROW_UP
                } else {
                    glyphs::ARROW_DOWN
                }
            } else if end.1 == start.1 {
                if end.0 < start.0 {
                    glyphs::ARROW_LEFT
                } else {
                    glyphs::ARROW_RIGHT
                }
            } else if horizontal_first {
                if end.1 < start.1 {
                    glyphs::ARROW_UP
                } else {
                    glyphs::ARROW_DOWN
                }
            } else if end.0 > start.0 {
                glyphs::ARROW_RIGHT
            } else {
                glyphs::ARROW_LEFT
            };
            layer.set(end, head);
        }
        // Endpoints join whatever already points into them, then shed strokes nothing meets.
        let ends: &[Pos] = if arrow { &[start] } else { &[start, end] };
        for &position in ends {
            let own = layer.get(position).unwrap_or(' ');
            let incoming: Vec<Dir> = Dir::ALL
                .into_iter()
                .filter(|direction| {
                    let neighbour = direction.step(position);
                    let value = layer.get(neighbour).unwrap_or_else(|| self.grid.get(neighbour));
                    connects(value, direction.opposite()) && connectable(own, *direction)
                })
                .collect();
            let mut value = incoming.iter().fold(own, |value, direction| connect(value, *direction));
            for direction in Dir::ALL.into_iter().filter(|direction| !incoming.contains(direction)) {
                value = disconnect(value, direction);
            }
            layer.set(position, value);
        }
        let corrections = snap(&layer, &self.grid, &HashSet::new());
        layer.set_from(&corrections);
        self.scratch = layer;
    }

    /// Scratch-erase `rect` and disconnect the box drawing that touched it.
    fn erase_rect(&mut self, rect: CellRect) {
        let mut layer = Layer::default();
        for y in rect.top..=rect.bottom {
            for x in rect.left..=rect.right {
                layer.set((x, y), ' ');
            }
        }
        let corrections = snap(&layer, &self.grid, &HashSet::new());
        layer.set_from(&corrections);
        self.scratch = layer;
    }

    fn redraw_move(&mut self) {
        let Some(Drag::Move { cells, delta, .. }) = &self.drag else { return };
        let mut layer = Layer::default();
        for (pos, _) in cells {
            layer.set(*pos, ' ');
        }
        let mut protect = HashSet::new();
        for (pos, c) in cells {
            let target = (pos.0 + delta.0, pos.1 + delta.1);
            if clamp(target) == target {
                layer.set(target, *c);
                protect.insert(target);
            }
        }
        let corrections = snap(&layer, &self.grid, &protect);
        layer.set_from(&corrections);
        self.scratch = layer;
    }
}

/// Straight line, or an elbow with one corner: the first leg runs horizontally when `horizontal_first`.
fn elbow_line(start: Pos, end: Pos, horizontal_first: bool) -> Layer {
    if start.0 == end.0 || start.1 == end.1 {
        return straight_line(start, end);
    }
    let corner = if horizontal_first { (end.0, start.1) } else { (start.0, end.1) };
    let mut layer = straight_line(start, corner);
    layer.set_from(&straight_line(corner, end));
    let right = start.0 < end.0;
    let down = start.1 < end.1;
    let glyph = if horizontal_first {
        match (right, down) {
            (true, true) => glyphs::TR,
            (true, false) => glyphs::BR,
            (false, true) => glyphs::TL,
            (false, false) => glyphs::BL,
        }
    } else {
        match (down, right) {
            (true, true) => glyphs::BL,
            (true, false) => glyphs::BR,
            (false, true) => glyphs::TL,
            (false, false) => glyphs::TR,
        }
    };
    layer.set(corner, glyph);
    layer
}

fn straight_line(start: Pos, end: Pos) -> Layer {
    let mut layer = Layer::default();
    if start.0 == end.0 {
        for y in start.1.min(end.1)..=start.1.max(end.1) {
            layer.set((start.0, y), glyphs::V);
        }
    }
    if start.1 == end.1 {
        for x in start.0.min(end.0)..=start.0.max(end.0) {
            layer.set((x, start.1), glyphs::H);
        }
    }
    layer
}

/// Every cell on the segment `from..=to` (Bresenham), so a fast freeform drag leaves no gaps.
fn cells_between(from: Pos, to: Pos) -> Vec<Pos> {
    let (mut x, mut y) = from;
    let dx = (to.0 - x).abs();
    let dy = -(to.1 - y).abs();
    let sx = if x < to.0 { 1 } else { -1 };
    let sy = if y < to.1 { 1 } else { -1 };
    let mut error = dx + dy;
    let mut cells = Vec::new();
    loop {
        cells.push((x, y));
        if (x, y) == to {
            return cells;
        }
        let doubled = 2 * error;
        if doubled >= dy {
            error += dy;
            x += sx;
        }
        if doubled <= dx {
            error += dx;
            y += sy;
        }
    }
}

/// Read an ASCII drawing back into box drawing: `-`/`|` become lines, a `+` becomes the junction its line
/// neighbours imply, and `<>^v` become arrow heads when a line runs into them. Saving in ASCII mode maps
/// every one of these back to the same character, so the round trip is lossless.
fn unicode_from_ascii(ascii: &Grid) -> Grid {
    let mut grid = ascii.clone();
    let rows = ascii.row_count() as i32;
    let width = ascii.width() as i32;
    let horizontal = |c: char| matches!(c, '-' | '+');
    let vertical = |c: char| matches!(c, '|' | '+');
    for y in 0..rows {
        for x in 0..width {
            let c = ascii.get((x, y));
            let converted = match c {
                '-' => glyphs::H,
                '|' => glyphs::V,
                '+' => {
                    let mut mask = 0;
                    if vertical(ascii.get((x, y - 1))) || matches!(ascii.get((x, y - 1)), 'v') {
                        mask |= Dir::Up.bit();
                    }
                    if vertical(ascii.get((x, y + 1))) || matches!(ascii.get((x, y + 1)), '^') {
                        mask |= Dir::Down.bit();
                    }
                    if horizontal(ascii.get((x - 1, y))) || matches!(ascii.get((x - 1, y)), '>') {
                        mask |= Dir::Left.bit();
                    }
                    if horizontal(ascii.get((x + 1, y))) || matches!(ascii.get((x + 1, y)), '<') {
                        mask |= Dir::Right.bit();
                    }
                    glyphs::glyph_for(mask).unwrap_or('+')
                }
                '>' if horizontal(ascii.get((x - 1, y))) => glyphs::ARROW_RIGHT,
                '<' if horizontal(ascii.get((x + 1, y))) => glyphs::ARROW_LEFT,
                '^' if vertical(ascii.get((x, y + 1))) => glyphs::ARROW_UP,
                'v' if vertical(ascii.get((x, y - 1))) => glyphs::ARROW_DOWN,
                _ => continue,
            };
            grid.set((x, y), converted);
        }
    }
    grid
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drag(editor: &mut DesignEditor, path: &[Pos]) {
        editor.pointer_down(path[0], false);
        for &pos in &path[1..path.len() - 1] {
            editor.pointer_drag(pos, false);
        }
        editor.pointer_up(*path.last().unwrap(), false);
    }

    fn with_tool(tool: Tool) -> DesignEditor {
        let mut editor = DesignEditor::default();
        editor.set_tool(tool);
        editor
    }

    #[test]
    fn box_tool_draws_a_box() {
        let mut editor = with_tool(Tool::Box);
        drag(&mut editor, &[(1, 1), (3, 2), (5, 3)]);
        assert_eq!(editor.to_text(), "\n ┌───┐\n │   │\n └───┘");
        assert!(editor.can_undo());
    }

    #[test]
    fn line_orientation_follows_the_first_drag_direction() {
        let mut horizontal = with_tool(Tool::Line);
        drag(&mut horizontal, &[(0, 0), (1, 0), (4, 2)]);
        assert_eq!(horizontal.to_text(), "────┐\n    │\n    │");
        let mut vertical = with_tool(Tool::Line);
        drag(&mut vertical, &[(0, 0), (0, 1), (4, 2)]);
        assert_eq!(vertical.to_text(), "│\n│\n└────");
    }

    #[test]
    fn arrow_tool_ends_in_a_head_pointing_along_the_last_leg() {
        let mut editor = with_tool(Tool::Arrow);
        drag(&mut editor, &[(0, 0), (1, 0), (4, 0)]);
        assert_eq!(editor.to_text(), "────▶");
        let mut elbow = with_tool(Tool::Arrow);
        drag(&mut elbow, &[(0, 0), (1, 0), (3, 2)]);
        assert_eq!(elbow.to_text(), "───┐\n   │\n   ▼");
    }

    #[test]
    fn a_line_from_a_box_side_merges_into_a_junction() {
        let mut editor = with_tool(Tool::Box);
        drag(&mut editor, &[(0, 0), (4, 2)]);
        editor.set_tool(Tool::Line);
        drag(&mut editor, &[(4, 1), (5, 1), (8, 1)]);
        assert_eq!(editor.to_text(), "┌───┐\n│   ├────\n└───┘");
        // A line crossing the other way through a box edge makes a cross where it meets it.
        editor.set_tool(Tool::Line);
        drag(&mut editor, &[(2, 0), (2, 1), (2, 4)]);
        assert_eq!(editor.to_text(), "┌─┬─┐\n│ │ ├────\n└─┼─┘\n  │\n  │");
    }

    #[test]
    fn touching_boxes_share_their_wall_junctions() {
        let mut editor = with_tool(Tool::Box);
        drag(&mut editor, &[(0, 0), (4, 2)]);
        drag(&mut editor, &[(4, 0), (8, 2)]);
        assert_eq!(editor.to_text(), "┌───┬───┐\n│   │   │\n└───┴───┘");
    }

    #[test]
    fn text_tool_types_and_newlines_return_to_the_start_column() {
        let mut editor = with_tool(Tool::Text);
        editor.pointer_down((2, 1), false);
        editor.pointer_up((2, 1), false);
        for c in "hi".chars() {
            assert!(editor.type_char(c));
        }
        editor.text_newline();
        editor.type_char('x');
        editor.text_backspace();
        editor.type_char('y');
        assert_eq!(editor.display_cell((2, 2)), 'y');
        assert_eq!(editor.to_text(), "", "uncommitted until the text is finished");
        editor.finish_text();
        assert_eq!(editor.to_text(), "\n  hi\n  y");
    }

    #[test]
    fn erase_clears_a_rectangle_and_disconnects_neighbours() {
        let mut editor = DesignEditor::from_text("┌─┬─┐\n│ │ │\n└─┴─┘", false);
        editor.set_tool(Tool::Erase);
        drag(&mut editor, &[(3, 0), (4, 2)]);
        assert_eq!(editor.to_text(), "┌─┐\n│ │\n└─┘");
    }

    #[test]
    fn freeform_draws_the_brush_without_gaps() {
        let mut editor = with_tool(Tool::Freeform);
        editor.brush = '*';
        drag(&mut editor, &[(0, 0), (3, 0)]);
        assert_eq!(editor.to_text(), "****");
    }

    #[test]
    fn undo_and_redo_walk_the_history() {
        let mut editor = with_tool(Tool::Box);
        drag(&mut editor, &[(0, 0), (2, 2)]);
        drag(&mut editor, &[(4, 0), (6, 2)]);
        let both = editor.to_text();
        assert!(editor.undo());
        assert_eq!(editor.to_text(), "┌─┐\n│ │\n└─┘");
        assert!(editor.undo());
        assert_eq!(editor.to_text(), "");
        assert!(!editor.undo());
        assert!(editor.redo());
        assert!(editor.redo());
        assert_eq!(editor.to_text(), both);
        assert!(!editor.redo());
    }

    #[test]
    fn select_move_copy_and_delete() {
        let mut editor = DesignEditor::from_text("ab\ncd", false);
        editor.set_tool(Tool::Select);
        drag(&mut editor, &[(0, 0), (1, 1)]);
        assert_eq!(editor.selection_text().as_deref(), Some("ab\ncd"));
        drag(&mut editor, &[(0, 0), (2, 1)]);
        assert_eq!(editor.to_text(), "\n  ab\n  cd");
        assert_eq!(editor.selection(), Some(CellRect { left: 2, top: 1, right: 3, bottom: 2 }));
        assert!(editor.delete_selection());
        assert_eq!(editor.to_text(), "");
        assert_eq!(editor.copy_text(), "");
    }

    #[test]
    fn ascii_mode_round_trips_and_keeps_connections() {
        let source = "+--+  a-b\n|  |->x\n+--+";
        let mut editor = DesignEditor::from_text(source, true);
        assert_eq!(editor.to_text(), source);
        editor.ascii = false;
        assert_eq!(editor.to_text(), "┌──┐  a─b\n│  │─▶x\n└──┘");
        editor.ascii = true;
        editor.set_tool(Tool::Line);
        drag(&mut editor, &[(1, 0), (1, 1), (1, 4)]);
        assert_eq!(editor.to_text(), "++-+  a-b\n|| |->x\n++-+\n |\n |");
    }
}
