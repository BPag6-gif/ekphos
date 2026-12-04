//! Big headings through the Kitty text sizing protocol (OSC 66, <https://sw.kovidgoyal.net/kitty/text-sizing-protocol/>);
//! the idea of using it for markdown headings is inspired by mdfried, the code is written from the spec.
//!
//! A big heading line is a block of 2 rows (`s=2`). The text is sent as a few OSC 66 chunks; chunks with an
//! explicit width `w` and a fractional scale `n/d` shrink the font inside the 2-row block, which gives one
//! size per heading level while every level takes the same two rows:
//!
//! | level | scale (`s=2` x `n/d`) | metadata          | text per chunk | cells per narrow char |
//! |-------|-----------------------|-------------------|----------------|-----------------------|
//! | H1    | 2.00x                 | `s=2`             | whole run      | 2                     |
//! | H2    | 1.75x                 | `s=2:n=7:d=8:w=7` | 8 chars        | 1.75                  |
//! | H3    | 1.50x                 | `s=2:n=3:d=4:w=3` | 4 chars        | 1.5                   |
//! | H4    | 1.25x                 | `s=2:n=5:d=8:w=5` | 8 chars        | 1.25                  |
//! | H5    | 1.14x                 | `s=2:n=4:d=7:w=4` | 7 chars        | 1.14                  |
//! | H6    | 1.00x                 | `s=2:n=1:d=2:w=1` | 2 chars        | 1                     |
//!
//! Every fractional chunk also carries `v=2` (centred vertically in its block). A chunk of `u` narrow columns
//! gets `w = ceil(u * n / d)`, so the terminal never has to guess a width; wide characters (CJK, emoji) and
//! every non-ASCII character of H1 get a chunk of their own with an explicit `w`.
//!
//! How it sits in the ratatui buffer: the escape string is the symbol of the FIRST cell of the line's block,
//! that cell has `CellDiffOption::ForcedWidth(cells)` (ratatui would otherwise measure the escape string),
//! and every other cell of the block is `CellDiffOption::Skip` so ratatui never overwrites the multicell glyph.
//! The string starts by erasing the block (ECH on both rows) so no stale glyph can survive underneath.
//!
//! A heading only goes big when it can be drawn whole (see [`BigHeadingPlan`]); a partly scrolled heading is
//! drawn at normal size by the ordinary renderer, because a multicell glyph cannot be half drawn.
use std::num::NonZeroU16;

use ratatui::buffer::{Buffer, CellDiffOption};
use ratatui::style::Style;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Rows a big line occupies.
pub(super) const BIG_ROWS: u16 = 2;
/// Fewer text cells than this and the heading stays at normal size.
const MIN_TEXT_CELLS: usize = 8;
/// Longest run of plain text sent in one escape (the protocol allows 4096 bytes per code).
const MAX_RUN_CHARS: usize = 256;

/// Size of one heading level: `fraction` is the `n/d` of the protocol (None = the full `s=2`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Tier {
    pub(super) fraction: Option<(u8, u8)>,
}

/// The tier of heading level `level` (1..=6).
pub(super) fn tier_for_level(level: u8) -> Tier {
    let fraction = match level {
        1 => None,
        2 => Some((7, 8)),
        3 => Some((3, 4)),
        4 => Some((5, 8)),
        5 => Some((4, 7)),
        _ => Some((1, 2)),
    };
    Tier { fraction }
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
        let mut meta = String::from("s=2");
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
                Chunk::new(text, width, width * 2)
            }
            // Plain ASCII at full scale: the terminal measures it, 2 cells per character.
            None => Chunk::new(text, 0, (*graphemes * 2) as u16),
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
            out.push(Chunk::new(grapheme.to_string(), width, width * 2));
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

/// Columns before the heading text: the cursor marker, plus the fold marker (H1-H3) or the `›` of H4.
pub(super) fn prefix_cols(level: u8) -> u16 {
    if level <= 4 {
        4
    } else {
        2
    }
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
        self.lines.len() as u16 * BIG_ROWS
    }
}

/// Lay `line` (a normalized source line) out as a big heading in a pane `width` columns wide and at most
/// `max_rows` tall. None when it is not a heading, has no text, or does not fit big (too narrow / too short).
/// Layout heights and the renderer both call this, so they cannot disagree.
pub(super) fn plan(line: &str, width: u16, max_rows: u16) -> Option<BigHeadingPlan> {
    let (level, text) = parse_heading(line)?;
    let prefix = prefix_cols(level);
    let avail = (width as usize).checked_sub(1 + prefix as usize)?;
    let max_lines = (max_rows / BIG_ROWS) as usize;
    if avail < MIN_TEXT_CELLS || max_lines == 0 {
        return None;
    }
    let tier = tier_for_level(level);
    let lines = wrap(text, tier, avail, max_lines);
    if lines.is_empty() {
        return None;
    }
    Some(BigHeadingPlan { level, tier, prefix_cols: prefix, lines })
}

/// The symbol of the first cell of a big line: erase both rows of the block, then the OSC 66 chunks.
pub(super) fn line_symbol(text: &str, tier: Tier) -> (String, u16) {
    let chunks = chunks(text, tier);
    let total: u16 = chunks.iter().map(|chunk| chunk.cells).sum();
    let mut symbol = String::new();
    if total > 0 {
        symbol.push_str(&format!("\x1b[{total}X\x1b[B\x1b[{total}X\x1b[A"));
    }
    for chunk in &chunks {
        symbol.push_str(&chunk.escape(tier));
    }
    (symbol, total)
}

/// Draw one big line whose block starts at `(x, y)`: first cell = the escape string, the rest of the block
/// `Skip`. Returns the block's width in cells (0 if nothing was drawn). The caller has checked that two rows
/// fit below `y` and that the block fits the buffer width.
pub(super) fn draw_line(buffer: &mut Buffer, x: u16, y: u16, text: &str, tier: Tier, style: Style) -> u16 {
    let (symbol, total) = line_symbol(text, tier);
    let Some(width) = NonZeroU16::new(total) else { return 0 };
    let area = buffer.area;
    if x.saturating_add(total) > area.right() || y.saturating_add(BIG_ROWS) > area.bottom() {
        return 0;
    }
    for row in 0..BIG_ROWS {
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
            let intact = (0..BIG_ROWS).all(|row| (0..total).all(|column| (row == 0 && column == 0) || buffer.cell((x + column, y + row)).is_some_and(|cell| cell.diff_option == CellDiffOption::Skip)));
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
        tier_for_level(level)
    }

    #[test]
    fn every_level_has_its_own_tier_getting_smaller_but_never_below_normal() {
        let scales: Vec<f32> = (1..=6).map(|level| tier(level).fraction.map_or(2.0, |(n, d)| 2.0 * f32::from(n) / f32::from(d))).collect();
        assert_eq!(scales[0], 2.0);
        assert!(scales.windows(2).all(|pair| pair[0] > pair[1]), "{scales:?}");
        assert!(scales.iter().all(|scale| *scale >= 1.0), "{scales:?}");
        for level in 1..=6u8 {
            if let Some((n, d)) = tier(level).fraction {
                assert!(n < d && d <= 15, "protocol limits: n < d, both at most 15");
            }
        }
    }

    #[test]
    fn h1_is_full_scale_ascii_runs_without_an_explicit_width() {
        let out = chunks("Hello world", tier(1));
        assert_eq!(out, vec![Chunk::new("Hello world".into(), 0, 22)]);
        assert_eq!(out[0].escape(tier(1)), "\x1b]66;s=2;Hello world\x1b\\");
    }

    #[test]
    fn fractional_tiers_chunk_by_denominator_with_ceil_widths_and_vertical_centering() {
        let out = chunks("abcdefghij", tier(2));
        assert_eq!(out, vec![Chunk::new("abcdefgh".into(), 7, 14), Chunk::new("ij".into(), 2, 4)]);
        assert_eq!(out[0].escape(tier(2)), "\x1b]66;s=2:n=7:d=8:w=7:v=2;abcdefgh\x1b\\");
        let h3 = chunks("abcde", tier(3));
        assert_eq!(h3, vec![Chunk::new("abcd".into(), 3, 6), Chunk::new("e".into(), 1, 2)]);
        let h6 = chunks("abc", tier(6));
        assert_eq!(h6, vec![Chunk::new("ab".into(), 1, 2), Chunk::new("c".into(), 1, 2)]);
    }

    #[test]
    fn wide_characters_get_their_own_chunk_with_an_explicit_width() {
        let h1 = chunks("ab漢cd", tier(1));
        assert_eq!(h1, vec![Chunk::new("ab".into(), 0, 4), Chunk::new("漢".into(), 2, 4), Chunk::new("cd".into(), 0, 4)]);
        let h3 = chunks("ab漢cd", tier(3));
        assert_eq!(h3, vec![Chunk::new("ab".into(), 2, 4), Chunk::new("漢".into(), 2, 4), Chunk::new("cd".into(), 2, 4)]);
        assert!(h3.iter().all(|chunk| chunk.width > 0), "fractional chunks always carry w");
        // Non-ASCII narrow characters are explicit at full scale too (no reliance on the terminal's tables).
        let accented = chunks("café", tier(1));
        assert_eq!(accented.last().unwrap(), &Chunk::new("é".into(), 1, 2));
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
    fn line_symbol_erases_the_block_then_carries_every_chunk() {
        let (symbol, total) = line_symbol("abcdefghij", tier(2));
        assert_eq!(total, 18);
        assert_eq!(symbol, "\x1b[18X\x1b[B\x1b[18X\x1b[A\x1b]66;s=2:n=7:d=8:w=7:v=2;abcdefgh\x1b\\\x1b]66;s=2:n=7:d=8:w=2:v=2;ij\x1b\\");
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
        // H1: 2 cells per character, 20 cells = 10 characters.
        assert_eq!(wrap("aaaa bbbb cccc", tier(1), 20, 10), vec!["aaaa bbbb", "cccc"]);
        assert_eq!(wrap("abcdefghijklmnop", tier(1), 20, 10), vec!["abcdefghij", "klmnop"]);
        // Never more lines than allowed.
        assert_eq!(wrap("a b c d e f", tier(1), 2, 3).len(), 3);
        // A character wider than the line still makes progress.
        assert_eq!(wrap("漢漢", tier(1), 4, 10), vec!["漢", "漢"]);
        for line in wrap("The quick brown fox jumps over the lazy dog", tier(3), 25, 10) {
            assert!(cells(&line, tier(3)) <= 25, "{line}");
        }
    }

    #[test]
    fn plan_needs_a_heading_with_text_and_room() {
        let plan = plan("# Title", 40, 10).unwrap();
        assert_eq!((plan.level, plan.height(), plan.prefix_cols), (1, 2, 4));
        assert_eq!(super::plan("plain", 40, 10), None);
        assert_eq!(super::plan("# ", 40, 10), None);
        assert_eq!(super::plan("# Title", 12, 10), None, "too narrow for big text");
        assert_eq!(super::plan("# Title", 40, 1), None, "two rows do not fit");
        let tall = super::plan("# one two three four five six seven eight nine ten", 24, 100).unwrap();
        assert!(tall.lines.len() > 1);
        assert_eq!(tall.height() as usize, tall.lines.len() * 2);
        assert_eq!(super::plan("# one two three four five six seven eight nine ten", 24, 4).unwrap().height(), 4, "capped to the pane");
        assert_eq!(super::plan("##### Five", 40, 10).unwrap().prefix_cols, 2);
    }

    #[test]
    fn draw_line_puts_the_escape_in_the_first_cell_and_skips_the_rest_of_the_block() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 30, 4));
        let style = Style::default().fg(ratatui::style::Color::Red);
        let total = draw_line(&mut buffer, 4, 1, "Hi", tier(1), style);
        assert_eq!(total, 4);
        let first = &buffer[(4, 1)];
        assert!(first.symbol().contains("\x1b]66;s=2;Hi\x1b\\"), "{:?}", first.symbol());
        assert_eq!(first.fg, ratatui::style::Color::Red);
        assert_eq!(first.diff_option, CellDiffOption::ForcedWidth(NonZeroU16::new(4).unwrap()));
        for row in 1..=2u16 {
            for column in 4..8u16 {
                if (row, column) != (1, 4) {
                    assert_eq!(buffer[(column, row)].diff_option, CellDiffOption::Skip, "({column},{row})");
                }
            }
        }
        assert_eq!(buffer[(8, 1)].diff_option, CellDiffOption::None);
        assert_eq!(buffer[(4, 3)].diff_option, CellDiffOption::None);
    }

    #[test]
    fn draw_line_refuses_blocks_that_leave_the_buffer() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 10, 2));
        assert_eq!(draw_line(&mut buffer, 8, 0, "Hi", tier(1), Style::default()), 0, "too wide");
        assert_eq!(draw_line(&mut buffer, 0, 1, "Hi", tier(1), Style::default()), 0, "second row is outside");
        assert_eq!(buffer[(8, 0)].diff_option, CellDiffOption::None);
    }

    #[test]
    fn an_overdrawn_block_is_blanked_so_no_text_lands_inside_the_glyph() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 30, 4));
        draw_line(&mut buffer, 0, 0, "Hi", tier(1), Style::default());
        retire_overdrawn(&mut buffer);
        assert!(buffer[(0, 0)].symbol().contains("\x1b]66"), "an intact block stays");
        buffer[(2, 1)].reset();
        retire_overdrawn(&mut buffer);
        assert_eq!(buffer[(0, 0)].symbol(), " ");
        assert_eq!(buffer[(0, 0)].diff_option, CellDiffOption::None);
    }
}
