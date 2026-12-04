//! Row highlighting while editing: a tint behind the line holding the cursor and a subtler one behind the
//! line under the mouse pointer.
//!
//! Both are painted as a background patch over the cells the line renderers already drew, so syntax foregrounds,
//! modifiers and selection backgrounds are never rebuilt: only cells still showing the editor's base background
//! (or the terminal default) take the tint, which is why a selection (its own background) wins over both. The
//! active line wins over the hover line. A soft-wrapped line is tinted on every one of its screen rows, across
//! the pane's full inner width, but never over the line-number gutter.
use super::*;

/// The tints for the cursor line and the hovered line, and the base background they replace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineHighlight {
    pub active: Color,
    pub hover: Color,
    /// Background the editor text sits on (the panel surface, or the theme background when there is none).
    pub base: Color,
}

impl Editor {
    pub fn set_line_highlight(&mut self, highlight: Option<LineHighlight>) {
        self.line_highlight = highlight;
    }

    /// Record the terminal row the mouse pointer is on inside the editor (`None` when it is elsewhere).
    /// Returns whether it changed, so the caller only redraws for a different row.
    pub fn set_hover_row(&mut self, row: Option<u16>) -> bool {
        std::mem::replace(&mut self.hover_row, row) != row
    }

    pub fn hover_row(&self) -> Option<u16> {
        self.hover_row
    }

    /// Tint screen rows `top..bottom` (the rows of one source line) if that line is the cursor's or the hovered one.
    pub(super) fn tint_line_rows(&self, buf: &mut RatatuiBuffer, area: Rect, top: i32, bottom: i32, is_cursor_line: bool) {
        let Some(highlight) = self.line_highlight else { return };
        if is_cursor_line {
            tint_rows(buf, area, top, bottom, highlight.active, highlight.base, self.tint_skip_left());
        } else if self.hover_row.is_some_and(|row| (top..bottom).contains(&i32::from(row))) {
            tint_rows(buf, area, top, bottom, highlight.hover, highlight.base, self.tint_skip_left());
        }
    }

    /// Tint screen rows `top..bottom` as the hovered line when the pointer is on one of them (the live editor
    /// uses this for rendered blocks, which are not drawn by the source line renderers).
    pub fn tint_hovered_rows(&self, buf: &mut RatatuiBuffer, area: Rect, top: i32, bottom: i32) {
        self.tint_line_rows(buf, area, top, bottom, false);
    }

    /// Columns left of the text a line tint skips: the gutter and its padding (none without line numbers).
    fn tint_skip_left(&self) -> u16 {
        match self.line_number_gutter_width() {
            0 => 0,
            gutter => self.left_padding + gutter,
        }
    }
}

fn tint_rows(buf: &mut RatatuiBuffer, area: Rect, top: i32, bottom: i32, color: Color, base: Color, skip_left: u16) {
    let first = top.max(i32::from(area.y));
    let last = bottom.min(i32::from(area.y) + i32::from(area.height));
    let left = area.x.saturating_add(skip_left);
    for y in first..last {
        for x in left..area.x.saturating_add(area.width) {
            if let Some(cell) = buf.cell_mut((x, y as u16)) {
                if cell.bg == Color::Reset || cell.bg == base {
                    cell.bg = color;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: Color = Color::Rgb(20, 20, 30);
    const ACTIVE: Color = Color::Rgb(40, 40, 60);
    const HOVER: Color = Color::Rgb(28, 28, 40);
    const SELECTION: Color = Color::Rgb(90, 20, 20);
    const WIDTH: u16 = 30;

    fn editor(lines: &[&str]) -> Editor {
        let mut editor = Editor::new(lines.iter().map(|line| (*line).to_string()).collect());
        editor.set_line_number_mode(LineNumberMode::None);
        editor.set_padding(0, 0);
        editor.set_text_style(Style::default().fg(Color::White).bg(BASE));
        editor.set_selection_style(Style::default().fg(Color::White).bg(SELECTION));
        editor.set_line_highlight(Some(LineHighlight { active: ACTIVE, hover: HOVER, base: BASE }));
        editor
    }

    fn draw(editor: &Editor, height: u16) -> RatatuiBuffer {
        let area = Rect::new(0, 0, WIDTH, height);
        let mut buf = RatatuiBuffer::empty(area);
        buf.set_style(area, Style::default().bg(BASE));
        editor.render(area, &mut buf);
        buf
    }

    /// The background of every cell of screen row `y`.
    fn row_bgs(buf: &RatatuiBuffer, y: u16) -> Vec<Color> {
        (0..WIDTH).map(|x| buf[(x, y)].bg).collect()
    }

    fn uniform(buf: &RatatuiBuffer, y: u16, color: Color) -> bool {
        row_bgs(buf, y).iter().all(|bg| *bg == color)
    }

    #[test]
    fn the_cursor_line_is_tinted_across_the_full_width_including_past_the_text() {
        let mut ed = editor(&["first", "second line", "third"]);
        ed.set_cursor(1, 3);
        let buf = draw(&ed, 5);
        assert!(uniform(&buf, 1, ACTIVE), "{:?}", row_bgs(&buf, 1));
        assert!(uniform(&buf, 0, BASE) && uniform(&buf, 2, BASE));
    }

    #[test]
    fn the_hovered_line_gets_the_subtler_tint_and_none_means_no_hover() {
        let mut ed = editor(&["first", "second", "third"]);
        ed.set_cursor(0, 0);
        assert!(ed.set_hover_row(Some(2)));
        let buf = draw(&ed, 5);
        assert!(uniform(&buf, 2, HOVER), "{:?}", row_bgs(&buf, 2));
        assert!(uniform(&buf, 1, BASE) && uniform(&buf, 0, ACTIVE));
        assert!(!ed.set_hover_row(Some(2)), "the same row is not a change");
        assert!(ed.set_hover_row(None));
        assert!(uniform(&draw(&ed, 5), 2, BASE));
    }

    #[test]
    fn the_active_line_wins_over_hover_on_the_same_row() {
        let mut ed = editor(&["first", "second"]);
        ed.set_cursor(1, 0);
        ed.set_hover_row(Some(1));
        assert!(uniform(&draw(&ed, 4), 1, ACTIVE));
    }

    #[test]
    fn selection_background_and_syntax_foreground_survive_both_tints() {
        let mut ed = editor(&["hello world", "other"]);
        ed.set_cursor(0, 0);
        ed.start_selection();
        ed.set_cursor(0, 6);
        let plain_fg = draw(&editor(&["hello world", "other"]), 3)[(8, 0)].fg;
        let buf = draw(&ed, 3);
        assert_eq!(buf[(1, 0)].bg, SELECTION, "selected cells keep the selection background");
        assert_eq!(buf[(1, 0)].fg, Color::White);
        assert_eq!(buf[(8, 0)].bg, ACTIVE, "unselected cells of the line are tinted");
        assert_eq!(buf[(8, 0)].fg, plain_fg, "foregrounds are untouched");
        ed.set_hover_row(Some(1));
        let buf = draw(&ed, 3);
        assert_eq!(buf[(1, 1)].bg, HOVER);
        assert_eq!(buf[(1, 0)].bg, SELECTION);
    }

    #[test]
    fn a_wrapped_line_is_tinted_on_every_row_and_its_neighbours_are_not() {
        let long = "word ".repeat(14);
        let mut ed = editor(&["short", &long, "tail"]);
        ed.set_cursor(1, 2);
        let buf = draw(&ed, 8);
        let rows: Vec<u16> = (0..8).filter(|y| uniform(&buf, *y, ACTIVE)).collect();
        assert!(rows.len() >= 3, "70 chars wrap onto several rows of {WIDTH}: {rows:?}");
        assert_eq!(rows, (rows[0]..rows[0] + rows.len() as u16).collect::<Vec<_>>(), "contiguous rows");
        assert_eq!(rows[0], 1);
        // Hovering any row of the wrapped line tints all of them.
        ed.set_cursor(0, 0);
        ed.set_hover_row(Some(2));
        let buf = draw(&ed, 8);
        let hovered: Vec<u16> = (0..8).filter(|y| uniform(&buf, *y, HOVER)).collect();
        assert_eq!(hovered, rows);
    }

    #[test]
    fn without_wrapping_the_same_rules_apply() {
        let mut ed = editor(&["first", "second"]);
        ed.set_line_wrap(false);
        ed.set_cursor(0, 0);
        ed.set_hover_row(Some(1));
        let buf = draw(&ed, 3);
        assert!(uniform(&buf, 0, ACTIVE) && uniform(&buf, 1, HOVER) && uniform(&buf, 2, BASE));
    }

    #[test]
    fn the_line_number_gutter_keeps_its_own_background() {
        let mut ed = editor(&["first", "second"]);
        ed.set_line_number_mode(LineNumberMode::Absolute);
        ed.set_cursor(0, 0);
        let buf = draw(&ed, 3);
        let gutter = ed.tint_skip_left();
        assert!(gutter > 0);
        assert!((0..gutter).all(|x| buf[(x, 0)].bg == BASE), "gutter untouched");
        assert!((gutter..WIDTH).all(|x| buf[(x, 0)].bg == ACTIVE));
    }

    #[test]
    fn no_highlight_configured_leaves_the_buffer_alone() {
        let mut ed = editor(&["first"]);
        ed.set_line_highlight(None);
        ed.set_hover_row(Some(0));
        assert!(uniform(&draw(&ed, 2), 0, BASE));
    }
}
