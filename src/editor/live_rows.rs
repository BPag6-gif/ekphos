//! Row geometry of the live (WYSIWYG) editor, handed to the editor by the UI every frame it changes.
//!
//! Units stay logical lines so the viewport `(top line, clip)` means the same with live mode on or off. A
//! rendered block's whole rendered height sits on its first line and its other lines take no rows (exactly
//! like folded lines); the lines of the block holding the cursor keep their wrapped source height. The shared
//! `crate::ui::row_viewport` code then scrolls, clamps and hit-tests the live view with no special cases.

/// One stretch of a rendered row whose characters are source characters: `chars` consecutive source columns
/// starting at `col`, drawn across `cells` display cells starting at `x` (block-relative), every character
/// the same width (1 cell for ASCII, 2 for wide characters, the scale factor for a big heading).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub x: u16,
    pub cells: u16,
    pub chars: u16,
    pub col: u32,
}

/// Rendered x -> source column of one row: the runs left to right, plus where a click past the last run
/// lands (`end_col`). Hidden markup (`**`, `[`, `](url)`, `# `, list markers...) has no run, so a click on a
/// rendered character resolves to the source character under it and clicks on decorations resolve to the
/// nearest visible character after them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowMap {
    pub runs: Box<[Run]>,
    pub end_col: u32,
}

impl RowMap {
    /// The source column under block-relative `x`, or `None` for a row without runs.
    pub fn col_at(&self, x: usize) -> Option<usize> {
        let first = self.runs.first()?;
        let index = self.runs.partition_point(|run| usize::from(run.x) <= x);
        let Some(run) = index.checked_sub(1).map(|index| &self.runs[index]) else { return Some(first.col as usize) };
        let offset = x - usize::from(run.x);
        if offset < usize::from(run.cells) {
            return Some(run.col as usize + offset * usize::from(run.chars) / usize::from(run.cells.max(1)));
        }
        // Past this run, in a gap (decoration, padding, dropped whitespace) or beyond the row: whichever of
        // the run's end and the next run's start is nearer, or the end of the row after the last run.
        let Some(next) = self.runs.get(index) else { return Some(self.end_col as usize) };
        let run_end = usize::from(run.x) + usize::from(run.cells);
        let to_previous = x + 1 - run_end;
        let to_next = usize::from(next.x) - x;
        Some(if to_previous < to_next { run.col as usize + usize::from(run.chars) } else { next.col as usize })
    }
}

/// Where a rendered screen row points in the source: clicking it (or the wheel pulling the cursor onto it)
/// puts the cursor at `(line, col)`, refined by `map` when the row shows source characters. Stored per block,
/// `line` is relative to the block's first line and the map's x to the block's drawing rect;
/// [`LiveRows::target`] resolves both to a buffer line and the editor's text column.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveRowTarget {
    pub line: usize,
    pub col: usize,
    pub map: RowMap,
}

impl LiveRowTarget {
    pub fn new(line: usize, col: usize) -> Self {
        Self { line, col, map: RowMap::default() }
    }
}

/// A rendered row resolved against the editor's geometry (see [`LiveRows::target`]).
#[derive(Clone, Copy, Debug)]
pub struct ResolvedRow<'a> {
    /// Buffer line the row points at.
    pub line: usize,
    /// Source column of the row's start.
    pub col: usize,
    row: &'a LiveRowTarget,
    /// Block x minus the editor's text column.
    x_offset: isize,
}

impl ResolvedRow<'_> {
    /// The source column under `x`, a display column counted from the editor's text column.
    pub fn col_at(&self, x: usize) -> usize {
        let block_x = usize::try_from(x as isize - self.x_offset).unwrap_or(0);
        self.row.map.col_at(block_x).unwrap_or(self.col)
    }
}

/// The rendered rows of one block that is shown rendered (not as source).
#[derive(Clone, Debug, Default)]
pub struct LiveBlockTargets {
    /// First source line of the block (the unit that carries its rendered height).
    pub start: usize,
    /// One entry per rendered row (shared with the UI's cached block model).
    pub rows: std::sync::Arc<[LiveRowTarget]>,
}

#[derive(Clone, Debug, Default)]
pub struct LiveRows {
    heights: Vec<u32>,
    /// `prefix[line]` = rows of lines `0..line`; one entry longer than `heights`.
    prefix: Vec<usize>,
    /// Rendered blocks sorted by `start`.
    targets: Vec<LiveBlockTargets>,
    /// Block rect x minus the editor's text column x (block-relative x + offset = text-column-relative x).
    x_offset: isize,
}

impl LiveRows {
    /// `heights[line]` = screen rows of that line; `targets` = the rendered blocks in document order;
    /// `x_offset` = block rect x minus the editor text column x.
    pub fn new(heights: Vec<u32>, targets: Vec<LiveBlockTargets>, x_offset: isize) -> Self {
        let mut prefix = Vec::with_capacity(heights.len() + 1);
        prefix.push(0);
        let mut total = 0usize;
        for height in &heights {
            total += *height as usize;
            prefix.push(total);
        }
        debug_assert!(targets.windows(2).all(|pair| pair[0].start < pair[1].start));
        Self { heights, prefix, targets, x_offset }
    }

    pub fn line_count(&self) -> usize {
        self.heights.len()
    }

    pub fn height(&self, line: usize) -> usize {
        self.heights.get(line).map_or(1, |height| *height as usize)
    }

    /// Rows of lines `0..line` (folds not subtracted).
    pub fn rows_before(&self, line: usize) -> usize {
        self.prefix.get(line).copied().unwrap_or_else(|| self.prefix.last().copied().unwrap_or(0))
    }

    /// The first and last source column of source line `line` that a rendered row draws as characters, or `None`
    /// when `line` is source text (not in a rendered block) or draws none.
    pub fn line_extent(&self, line: usize) -> Option<(usize, usize)> {
        let block = &self.targets[..self.targets.partition_point(|block| block.start <= line)].last()?;
        let relative = line - block.start;
        let mut rows = block.rows.iter().filter(|row| row.line == relative);
        let first = rows.clone().find_map(|row| row.map.runs.first())?;
        let last = rows.rfind(|row| !row.map.runs.is_empty()).and_then(|row| row.map.runs.last())?;
        Some((first.col as usize, (last.col + u32::from(last.chars).saturating_sub(1)) as usize))
    }

    /// The source position behind rendered row `row` of unit `line`, or `None` when `line` is not the first
    /// line of a rendered block (it is source text).
    pub fn target(&self, line: usize, row: usize) -> Option<ResolvedRow<'_>> {
        let index = self.targets.binary_search_by_key(&line, |block| block.start).ok()?;
        let block = &self.targets[index];
        let target = block.rows.get(row).or(block.rows.last())?;
        Some(ResolvedRow { line: block.start + target.line, col: target.col, row: target, x_offset: self.x_offset })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(x: u16, cells: u16, chars: u16, col: u32) -> Run {
        Run { x, cells, chars, col }
    }

    fn mapped(line: usize, col: usize, runs: Vec<Run>, end_col: u32) -> LiveRowTarget {
        LiveRowTarget { line, col, map: RowMap { runs: runs.into(), end_col } }
    }

    #[test]
    fn targets_resolve_rendered_rows_and_ignore_source_lines() {
        let block = |start| LiveBlockTargets { start, rows: vec![mapped(0, 0, vec![run(2, 3, 3, 4)], 9), LiveRowTarget::new(1, 0), LiveRowTarget::new(2, 5)].into() };
        let rows = LiveRows::new(vec![3, 0, 0, 1, 2, 3, 0, 0], vec![block(0), block(5)], -2);
        assert_eq!(rows.rows_before(3), 3);
        assert_eq!(rows.rows_before(5), 6);
        let first = rows.target(0, 0).unwrap();
        assert_eq!((first.line, first.col), (0, 0));
        assert_eq!(first.col_at(0), 4, "block x 2 is text x 0: the run's first character");
        assert_eq!(first.col_at(2), 6, "block x 4 is the run's third character");
        let plain = rows.target(5, 1).unwrap();
        assert_eq!((plain.line, plain.col, plain.col_at(7)), (6, 0, 0), "lines are relative to the block start; a row without runs keeps its start");
        let last = rows.target(5, 9).unwrap();
        assert_eq!((last.line, last.col), (7, 5), "rows past the end map to the last row");
        assert!(rows.target(3, 0).is_none(), "line 3 is source text");
    }

    #[test]
    fn a_map_resolves_x_to_the_source_character_under_it() {
        // "  - " decoration (x 0..4), "foo" at source cols 6.. (x 4..7), a dropped gap, "宽a" at cols 12.. (x 9..12).
        let map = RowMap { runs: vec![run(4, 3, 3, 6), run(9, 2, 1, 12), run(11, 1, 1, 13)].into(), end_col: 20 };
        assert_eq!(map.col_at(0), Some(6), "decoration before the first run: the first character");
        assert_eq!(map.col_at(4), Some(6));
        assert_eq!(map.col_at(6), Some(8));
        assert_eq!(map.col_at(7), Some(9), "gap between runs: closer to the end of the first");
        assert_eq!(map.col_at(8), Some(12), "gap between runs: closer to the start of the next");
        assert_eq!(map.col_at(9), Some(12));
        assert_eq!(map.col_at(10), Some(12), "second cell of a wide character");
        assert_eq!(map.col_at(11), Some(13));
        assert_eq!(map.col_at(12), Some(20), "past the end of the row");
        assert_eq!(map.col_at(99), Some(20));
        assert_eq!(RowMap::default().col_at(3), None);
    }

    #[test]
    fn fractional_scales_floor_to_the_character() {
        // 8 characters over 14 cells (a 1.75x heading chunk).
        let map = RowMap { runs: vec![run(4, 14, 8, 2)].into(), end_col: 10 };
        assert_eq!((map.col_at(4), map.col_at(5), map.col_at(6), map.col_at(17)), (Some(2), Some(2), Some(3), Some(9)));
    }
}
