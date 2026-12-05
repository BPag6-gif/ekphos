//! Big headings through the Kitty text sizing protocol (OSC 66, <https://sw.kovidgoyal.net/kitty/text-sizing-protocol/>);
//! the idea of using it for markdown headings is inspired by mdfried, the code is written from the spec.
//!
//! A big heading line is a block of `s` rows (the protocol's integer scale `s`). Fractional scales `n/d`
//! shrink the font inside the block, and every tier is about 1.5x the one below it, so levels read as clearly
//! different sizes (3 -> 2.25 -> 1.5 -> 1):
//!
//! | level | scale (`s` x `n/d`) | rows | metadata          | text per chunk | cells per narrow char |
//! |-------|---------------------|------|-------------------|----------------|-----------------------|
//! | H1    | 3.00x               | 3    | `s=3`             | whole run      | 3                     |
//! | H2    | 2.25x               | 3    | `s=3:n=3:d=4:w=3` | 4 chars        | 2.25                  |
//! | H3    | 1.50x               | 2    | `s=2:n=3:d=4:w=3` | 4 chars        | 1.5                   |
//! | H4    | 1.00x               | 1    | not big: normal-size bold text in the heading accent colour           |||
//! | H5/H6 | 1.00x               | 1    | not big: the ordinary heading rendering                               |||
//!
//! Every fractional chunk also carries `v=2` (centred vertically in its block). A chunk of `u` narrow columns
//! gets `w = ceil(u * n / d)` (the protocol multiplies `w` by `s` to get the cells), so the terminal never has
//! to guess a width; wide characters (CJK, emoji) and every non-ASCII character of H1 get a chunk of their own
//! with an explicit `w`.
//!
//! How it sits in the ratatui buffer: the escape string is the symbol of the FIRST cell of the line's block,
//! that cell has `CellDiffOption::ForcedWidth(cells)` (ratatui would otherwise measure the escape string),
//! and every other cell of the block is `CellDiffOption::Skip` so ratatui never overwrites the multicell glyph.
//! The string starts by erasing the block (ECH on every row) so no stale glyph can survive underneath.
//!
//! A heading only goes big when it can be drawn whole (see [`BigHeadingPlan`]); a partly scrolled heading is
//! drawn at normal size by the ordinary renderer, because a multicell glyph cannot be half drawn.
use std::num::NonZeroU16;

use ratatui::buffer::{Buffer, CellDiffOption};
use ratatui::style::Style;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Fewer text cells than this and the heading stays at normal size.
const MIN_TEXT_CELLS: usize = 8;
/// Longest run of plain text sent in one escape (the protocol allows 4096 bytes per code).
const MAX_RUN_CHARS: usize = 256;

/// Size of one heading level: `scale` is the protocol's `s` (rows and columns per character cell of the
/// block), `fraction` the `n/d` shrinking the font inside it (None = the full `s`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Tier {
    pub(super) scale: u8,
    pub(super) fraction: Option<(u8, u8)>,
}

impl Tier {
    /// Rows one line of this tier occupies.
    pub(super) fn rows(self) -> u16 {
        u16::from(self.scale)
    }

    /// Cells covered by `width` columns of the protocol's `w` (it is multiplied by `s`).
    fn span(self, width: u16) -> u16 {
        width * self.rows()
    }
}

/// The tier of heading level `level` (1..=6); None for the levels that stay at normal size (H4-H6).
pub(super) fn tier_for_level(level: u8) -> Option<Tier> {
    match level {
        1 => Some(Tier { scale: 3, fraction: None }),
        2 => Some(Tier { scale: 3, fraction: Some((3, 4)) }),
        3 => Some(Tier { scale: 2, fraction: Some((3, 4)) }),
        _ => None,
    }
}

/// One OSC 66 code: its text, the explicit width (0 = let the terminal measure) and the cells it covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Chunk {
    pub(super) text: String,
    pub(super) width: u16,
    pub(super) cells: u16,
}

impl Chunk {
    fn new(text: String, width: u16, cells: u16) -> Self {
        Self { text, width, cells }
    }

    /// The escape code for this chunk.
    fn escape(&self, tier: Tier) -> String {
        let mut meta = format!("s={}", tier.scale);
        if let Some((numerator, denominator)) = tier.fraction {
            meta.push_str(&format!(":n={numerator}:d={denominator}"));
        }
        if self.width > 0 {
            meta.push_str(&format!(":w={}", self.width));
        }
        if tier.fraction.is_some() {
            meta.push_str(":v=2");
        }
        format!("\x1b]66;{meta};{}\x1b\\", self.text)
    }
}

/// Drop control characters: the text goes inside an escape code, so an ESC or BEL in a note must not be able
/// to end it and start another.
fn sanitize(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_control()).collect()
}

/// Split `text` (no control characters) into OSC 66 chunks for `tier`.
pub(super) fn chunks(text: &str, tier: Tier) -> Vec<Chunk> {
    let mut out: Vec<Chunk> = Vec::new();
    // Narrow columns packed into `run` so far (fractional tiers cap a run at `d` columns).
    let mut run = String::new();
    let mut run_units = 0usize;
    let mut run_graphemes = 0usize;
    let flush = |run: &mut String, units: &mut usize, graphemes: &mut usize, out: &mut Vec<Chunk>| {
        if run.is_empty() {
            return;
        }
        let text = std::mem::take(run);
        out.push(match tier.fraction {
            Some((numerator, denominator)) => {
                let width = (*units * numerator as usize).div_ceil(denominator as usize).max(1) as u16;
                Chunk::new(text, width, tier.span(width))
            }
            // Plain ASCII at full scale: the terminal measures it, `s` cells per character.
            None => Chunk::new(text, 0, tier.span(*graphemes as u16)),
        });
        *units = 0;
        *graphemes = 0;
    };
    for grapheme in sanitize(text).graphemes(true) {
        let units = grapheme.width();
        let ascii = grapheme.is_ascii();
        if units == 0 {
            // A lone zero-width cluster rides along with the text before it.
            run.push_str(grapheme);
            continue;
        }
        let own_chunk = units >= 2 || (tier.fraction.is_none() && !ascii);
        if own_chunk {
            flush(&mut run, &mut run_units, &mut run_graphemes, &mut out);
            let width = match tier.fraction {
                Some((numerator, denominator)) => (units * numerator as usize).div_ceil(denominator as usize).max(1) as u16,
                None => units as u16,
            };
            out.push(Chunk::new(grapheme.to_string(), width, tier.span(width)));
            continue;
        }
        let full = match tier.fraction {
            Some((_, denominator)) => run_units + units > denominator as usize,
            None => run_graphemes >= MAX_RUN_CHARS,
        };
        if full {
            flush(&mut run, &mut run_units, &mut run_graphemes, &mut out);
        }
        run.push_str(grapheme);
        run_units += units;
        run_graphemes += 1;
    }
    flush(&mut run, &mut run_units, &mut run_graphemes, &mut out);
    out
}

/// Cells (columns) `text` covers at `tier`.
pub(super) fn cells(text: &str, tier: Tier) -> usize {
    chunks(text, tier).iter().map(|chunk| chunk.cells as usize).sum()
}

/// Word-wrap `text` into lines of at most `avail` cells at `tier`, at most `max_lines` of them (the rest is
/// cut). Words wider than a line are broken at grapheme boundaries.
pub(super) fn wrap(text: &str, tier: Tier, avail: usize, max_lines: usize) -> Vec<String> {
    let text = sanitize(text);
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    'words: for word in text.split_whitespace() {
        let mut word = word.to_string();
        loop {
            let candidate = if current.is_empty() { word.clone() } else { format!("{current} {word}") };
            if cells(&candidate, tier) <= avail {
                current = candidate;
                break;
            }
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
                if lines.len() >= max_lines {
                    break 'words;
                }
                continue;
            }
            // The word alone is too wide: take what fits (at least one grapheme) and carry on with the rest.
            let mut taken = String::new();
            let mut rest = String::new();
            for grapheme in word.graphemes(true) {
                if rest.is_empty() {
                    let attempt = format!("{taken}{grapheme}");
                    if taken.is_empty() || cells(&attempt, tier) <= avail {
                        taken = attempt;
                        continue;
                    }
                }
                rest.push_str(grapheme);
            }
            lines.push(taken);
            if lines.len() >= max_lines {
                break 'words;
            }
            if rest.is_empty() {
                break;
            }
            word = rest;
        }
    }
    if !current.is_empty() && lines.len() < max_lines {
        lines.push(current);
    }
    lines
}

/// What the heading line is made of: its level and the text after the `#` marks.
/// Mirrors what the ordinary renderer strips (`trim_start_matches` of the marker).
pub(super) fn parse_heading(line: &str) -> Option<(u8, &str)> {
    const MARKERS: [(&str, u8); 6] = [("###### ", 6), ("##### ", 5), ("#### ", 4), ("### ", 3), ("## ", 2), ("# ", 1)];
    MARKERS.iter().find(|(marker, _)| line.starts_with(marker)).map(|(marker, level)| (*level, line.trim_start_matches(marker)))
}

/// Columns before the heading text: the cursor marker, plus the fold marker (only H1-H3 go big).
pub(super) fn prefix_cols(_level: u8) -> u16 {
    4
}

/// A heading laid out as big lines for one pane width.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BigHeadingPlan {
    pub(super) level: u8,
    pub(super) tier: Tier,
    pub(super) prefix_cols: u16,
    pub(super) lines: Vec<String>,
}

impl BigHeadingPlan {
    /// Rows the heading takes.
    pub(super) fn height(&self) -> u16 {
        self.lines.len() as u16 * self.tier.rows()
    }
}

/// Lay `line` (a normalized source line) out as a big heading in a pane `width` columns wide and at most
/// `max_rows` tall. None when it is not a heading, has no text, or does not fit big (too narrow / too short).
/// Layout heights and the renderer both call this, so they cannot disagree.
pub(super) fn plan(line: &str, width: u16, max_rows: u16) -> Option<BigHeadingPlan> {
    let (level, text) = parse_heading(line)?;
    let prefix = prefix_cols(level);
    let avail = (width as usize).checked_sub(1 + prefix as usize)?;
    let tier = tier_for_level(level)?;
    let max_lines = (max_rows / tier.rows()) as usize;
    if avail < MIN_TEXT_CELLS || max_lines == 0 {
        return None;
    }
    let lines = wrap(&crate::core::annotations::visible_text(text), tier, avail, max_lines);
    if lines.is_empty() {
        return None;
    }
    Some(BigHeadingPlan { level, tier, prefix_cols: prefix, lines })
}

/// The symbol of the first cell of a big line: erase every row of the block, then the OSC 66 chunks.
pub(super) fn line_symbol(text: &str, tier: Tier) -> (String, u16) {
    let chunks = chunks(text, tier);
    let total: u16 = chunks.iter().map(|chunk| chunk.cells).sum();
    let mut symbol = String::new();
    if total > 0 {
        for _ in 1..tier.rows() {
            symbol.push_str(&format!("\x1b[{total}X\x1b[B"));
        }
        symbol.push_str(&format!("\x1b[{total}X"));
        for _ in 1..tier.rows() {
            symbol.push_str("\x1b[A");
        }
    }
    for chunk in &chunks {
        symbol.push_str(&chunk.escape(tier));
    }
    (symbol, total)
}

/// Draw one big line whose block starts at `(x, y)`: first cell = the escape string, the rest of the block
/// `Skip`. Returns the block's width in cells (0 if nothing was drawn). The caller has checked that the tier's rows
/// fit below `y` and that the block fits the buffer width.
pub(super) fn draw_line(buffer: &mut Buffer, x: u16, y: u16, text: &str, tier: Tier, style: Style) -> u16 {
    let (symbol, total) = line_symbol(text, tier);
    let Some(width) = NonZeroU16::new(total) else { return 0 };
    let area = buffer.area;
    if x.saturating_add(total) > area.right() || y.saturating_add(tier.rows()) > area.bottom() {
        return 0;
    }
    for row in 0..tier.rows() {
        for column in 0..total {
            let Some(cell) = buffer.cell_mut((x + column, y + row)) else { continue };
            if row == 0 && column == 0 {
                cell.set_symbol(&symbol);
                cell.set_style(style);
                cell.set_diff_option(CellDiffOption::ForcedWidth(width));
            } else {
                cell.set_symbol(" ");
                cell.set_style(style);
                cell.set_diff_option(CellDiffOption::Skip);
            }
        }
    }
    total
}

/// Rows of the block whose first cell carries `symbol` (the `s` of its first OSC 66 code).
fn symbol_rows(symbol: &str) -> u16 {
    let digits: String = symbol.split_once("\x1b]66;s=").map_or("", |(_, rest)| rest).chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(1)
}

/// After the whole frame is drawn: a popup or dialog that cleared part of a big line's block leaves a cell
/// that is no longer `Skip`; ratatui would then write text into the middle of a multicell glyph. Blank such a
/// line's first cell instead (writing a plain cell on a multicell's top-left erases the whole glyph). Big
/// lines are found by their `ForcedWidth` first cell, so nothing has to be recorded while drawing.
pub(crate) fn retire_overdrawn(buffer: &mut Buffer) {
    let area = buffer.area;
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let CellDiffOption::ForcedWidth(width) = buffer[(x, y)].diff_option else { continue };
            let total = width.get();
            let rows = symbol_rows(buffer[(x, y)].symbol());
            let intact = (0..rows).all(|row| (0..total).all(|column| (row == 0 && column == 0) || buffer.cell((x + column, y + row)).is_some_and(|cell| cell.diff_option == CellDiffOption::Skip)));
            if !intact {
                buffer[(x, y)].set_symbol(" ").set_diff_option(CellDiffOption::None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;

    fn tier(level: u8) -> Tier {
        tier_for_level(level).unwrap()
    }

    fn scale(tier: Tier) -> f32 {
        f32::from(tier.scale) * tier.fraction.map_or(1.0, |(n, d)| f32::from(n) / f32::from(d))
    }

    #[test]
    fn the_tier_table_has_clear_size_steps_and_only_h1_to_h3_go_big() {
        let scales: Vec<f32> = (1..=3).map(|level| scale(tier(level))).collect();
        assert_eq!(scales, vec![3.0, 2.25, 1.5]);
        assert!(scales.windows(2).all(|pair| pair[0] - pair[1] >= 0.5), "steps of at least half a row: {scales:?}");
        assert_eq!((1..=3).map(|level| tier(level).rows()).collect::<Vec<_>>(), vec![3, 3, 2]);
        for level in 4..=6u8 {
            assert_eq!(tier_for_level(level), None, "H{level} stays at normal size");
        }
        for level in 1..=3u8 {
            let tier = tier(level);
            assert!((1..=7).contains(&tier.scale), "protocol limit: s is 1..=7");
            if let Some((n, d)) = tier.fraction {
                assert!(n < d && d <= 15, "protocol limits: n < d, both at most 15");
                assert!(u16::from(tier.scale) * u16::from(n) <= u16::from(tier.scale) * u16::from(d));
            }
        }
    }

    #[test]
    fn h1_is_full_scale_ascii_runs_without_an_explicit_width() {
        let out = chunks("Hello world", tier(1));
        assert_eq!(out, vec![Chunk::new("Hello world".into(), 0, 33)]);
        assert_eq!(out[0].escape(tier(1)), "\x1b]66;s=3;Hello world\x1b\\");
    }

    #[test]
    fn fractional_tiers_chunk_by_denominator_with_ceil_widths_and_vertical_centering() {
        // H2: 2.25x in a 3-row block, 4 chars per chunk, w = ceil(4 * 3/4) = 3 (9 cells).
        let out = chunks("abcdefghij", tier(2));
        assert_eq!(out, vec![Chunk::new("abcd".into(), 3, 9), Chunk::new("efgh".into(), 3, 9), Chunk::new("ij".into(), 2, 6)]);
        assert_eq!(out[0].escape(tier(2)), "\x1b]66;s=3:n=3:d=4:w=3:v=2;abcd\x1b\\");
        // H3: 1.5x in a 2-row block.
        let h3 = chunks("abcde", tier(3));
        assert_eq!(h3, vec![Chunk::new("abcd".into(), 3, 6), Chunk::new("e".into(), 1, 2)]);
        assert_eq!(h3[0].escape(tier(3)), "\x1b]66;s=2:n=3:d=4:w=3:v=2;abcd\x1b\\");
    }

    #[test]
    fn wide_characters_get_their_own_chunk_with_an_explicit_width() {
        let h1 = chunks("ab漢cd", tier(1));
        assert_eq!(h1, vec![Chunk::new("ab".into(), 0, 6), Chunk::new("漢".into(), 2, 6), Chunk::new("cd".into(), 0, 6)]);
        let h3 = chunks("ab漢cd", tier(3));
        assert_eq!(h3, vec![Chunk::new("ab".into(), 2, 4), Chunk::new("漢".into(), 2, 4), Chunk::new("cd".into(), 2, 4)]);
        assert!(h3.iter().all(|chunk| chunk.width > 0), "fractional chunks always carry w");
        let h2 = chunks("漢", tier(2));
        assert_eq!(h2, vec![Chunk::new("漢".into(), 2, 6)]);
        // Non-ASCII narrow characters are explicit at full scale too (no reliance on the terminal's tables).
        let accented = chunks("café", tier(1));
        assert_eq!(accented.last().unwrap(), &Chunk::new("é".into(), 1, 3));
    }

    #[test]
    fn control_characters_cannot_break_out_of_the_escape_code() {
        let out = chunks("a\x1b]0;evil\x07b\x1b\\c", tier(1));
        let joined: String = out.iter().map(|chunk| chunk.text.as_str()).collect();
        assert_eq!(joined, "a]0;evilb\\c");
        let (symbol, _) = line_symbol("x\x07y", tier(1));
        assert_eq!(symbol.matches('\x07').count(), 0);
        assert_eq!(symbol.matches("\x1b]66;").count(), 1);
    }

    #[test]
    fn line_symbol_erases_every_row_of_the_block_then_carries_every_chunk() {
        let (symbol, total) = line_symbol("abcdefghij", tier(2));
        assert_eq!(total, 24);
        assert_eq!(symbol, "\x1b[24X\x1b[B\x1b[24X\x1b[B\x1b[24X\x1b[A\x1b[A\x1b]66;s=3:n=3:d=4:w=3:v=2;abcd\x1b\\\x1b]66;s=3:n=3:d=4:w=3:v=2;efgh\x1b\\\x1b]66;s=3:n=3:d=4:w=2:v=2;ij\x1b\\");
        let (two_rows, total) = line_symbol("abcd", tier(3));
        assert_eq!(total, 6);
        assert!(two_rows.starts_with("\x1b[6X\x1b[B\x1b[6X\x1b[A\x1b]66;s=2:"), "{two_rows:?}");
        assert_eq!(symbol_rows(&symbol), 3);
        assert_eq!(symbol_rows(&two_rows), 2);
    }

    #[test]
    fn headings_are_recognised_like_the_ordinary_renderer_does() {
        assert_eq!(parse_heading("# One"), Some((1, "One")));
        assert_eq!(parse_heading("###### Six"), Some((6, "Six")));
        assert_eq!(parse_heading("#NoSpace"), None);
        assert_eq!(parse_heading("plain"), None);
        assert_eq!(parse_heading("####### seven"), None, "seven marks are not a heading");
    }

    #[test]
    fn wrapping_fills_lines_by_cells_and_breaks_overlong_words() {
        // H1: 3 cells per character, 30 cells = 10 characters.
        assert_eq!(wrap("aaaa bbbb cccc", tier(1), 30, 10), vec!["aaaa bbbb", "cccc"]);
        assert_eq!(wrap("abcdefghijklmnop", tier(1), 30, 10), vec!["abcdefghij", "klmnop"]);
        // Never more lines than allowed.
        assert_eq!(wrap("a b c d e f", tier(1), 3, 3).len(), 3);
        // A character wider than the line still makes progress.
        assert_eq!(wrap("漢漢", tier(1), 6, 10), vec!["漢", "漢"]);
        for line in wrap("The quick brown fox jumps over the lazy dog", tier(3), 25, 10) {
            assert!(cells(&line, tier(3)) <= 25, "{line}");
        }
    }

    #[test]
    fn plan_needs_a_heading_with_text_and_room() {
        let plan = plan("# Title", 40, 10).unwrap();
        assert_eq!((plan.level, plan.height(), plan.prefix_cols), (1, 3, 4));
        assert_eq!(super::plan("## Title", 40, 10).unwrap().height(), 3);
        assert_eq!(super::plan("### Title", 40, 10).unwrap().height(), 2);
        for small in ["#### Title", "##### Title", "###### Title"] {
            assert_eq!(super::plan(small, 40, 10), None, "{small} stays at normal size");
        }
        assert_eq!(super::plan("plain", 40, 10), None);
        assert_eq!(super::plan("# ", 40, 10), None);
        assert_eq!(super::plan("# Title", 12, 10), None, "too narrow for big text");
        assert_eq!(super::plan("# Title", 40, 1), None, "three rows do not fit");
        assert_eq!(super::plan("# Title", 40, 2), None, "H1 needs 3 rows");
        assert_eq!(super::plan("### Title", 40, 2).unwrap().height(), 2, "H3 needs only 2");
        let tall = super::plan("# one two three four five six seven eight nine ten", 24, 100).unwrap();
        assert!(tall.lines.len() > 1);
        assert_eq!(tall.height() as usize, tall.lines.len() * 3);
        assert_eq!(super::plan("# one two three four five six seven eight nine ten", 24, 7).unwrap().height(), 6, "capped to the pane, whole blocks only");
    }

    #[test]
    fn draw_line_puts_the_escape_in_the_first_cell_and_skips_the_rest_of_the_block() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 30, 6));
        let style = Style::default().fg(ratatui::style::Color::Red);
        let total = draw_line(&mut buffer, 4, 1, "Hi", tier(1), style);
        assert_eq!(total, 6);
        let first = &buffer[(4, 1)];
        assert!(first.symbol().contains("\x1b]66;s=3;Hi\x1b\\"), "{:?}", first.symbol());
        assert_eq!(first.fg, ratatui::style::Color::Red);
        assert_eq!(first.diff_option, CellDiffOption::ForcedWidth(NonZeroU16::new(6).unwrap()));
        for row in 1..=3u16 {
            for column in 4..10u16 {
                if (row, column) != (1, 4) {
                    assert_eq!(buffer[(column, row)].diff_option, CellDiffOption::Skip, "({column},{row})");
                }
            }
        }
        assert_eq!(buffer[(10, 1)].diff_option, CellDiffOption::None);
        assert_eq!(buffer[(4, 4)].diff_option, CellDiffOption::None, "the fourth row is not part of a 3-row block");
        // A 2-row tier covers exactly two rows.
        let mut buffer = Buffer::empty(Rect::new(0, 0, 30, 4));
        assert_eq!(draw_line(&mut buffer, 0, 0, "Hi", tier(3), style), 4);
        assert_eq!(buffer[(2, 1)].diff_option, CellDiffOption::Skip);
        assert_eq!(buffer[(0, 2)].diff_option, CellDiffOption::None);
    }

    #[test]
    fn draw_line_refuses_blocks_that_leave_the_buffer() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 10, 3));
        assert_eq!(draw_line(&mut buffer, 8, 0, "Hi", tier(1), Style::default()), 0, "too wide");
        assert_eq!(draw_line(&mut buffer, 0, 1, "Hi", tier(1), Style::default()), 0, "the third row is outside");
        assert_eq!(draw_line(&mut buffer, 0, 2, "Hi", tier(3), Style::default()), 0, "the second row is outside");
        assert_eq!(buffer[(8, 0)].diff_option, CellDiffOption::None);
    }

    #[test]
    fn an_overdrawn_block_is_blanked_so_no_text_lands_inside_the_glyph() {
        for (level, rows) in [(1u8, 3u16), (3, 2)] {
            let mut buffer = Buffer::empty(Rect::new(0, 0, 30, 4));
            draw_line(&mut buffer, 0, 0, "Hi", tier(level), Style::default());
            retire_overdrawn(&mut buffer);
            assert!(buffer[(0, 0)].symbol().contains("\x1b]66"), "an intact block stays");
            // Overdraw a cell in the LAST row of the block: even that must retire it.
            buffer[(2, rows - 1)].reset();
            retire_overdrawn(&mut buffer);
            assert_eq!(buffer[(0, 0)].symbol(), " ", "level {level}");
            assert_eq!(buffer[(0, 0)].diff_option, CellDiffOption::None);
        }
    }
}
