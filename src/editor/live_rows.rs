//! Row geometry of the live (WYSIWYG) editor, handed to the editor by the UI every frame it changes.
//!
//! Units stay logical lines so the viewport `(top line, clip)` means the same with live mode on or off. A
//! rendered block's whole rendered height sits on its first line and its other lines take no rows (exactly
//! like folded lines); the lines of the block holding the cursor keep their wrapped source height. The shared
//! `crate::ui::row_viewport` code then scrolls, clamps and hit-tests the live view with no special cases.

/// Where a rendered screen row points in the source: clicking it (or the wheel pulling the cursor onto it)
/// puts the cursor at `(line, col)`. `exact_x` is set when the row shows its source text unchanged from `col`
/// onwards starting at that x, so a click lands on the exact column. Stored per block, `line` is relative to
/// the block's first line and `exact_x` to the block's drawing rect; [`LiveRows::target`] resolves both to
/// a buffer line and an x relative to the editor's text column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveRowTarget {
    pub line: usize,
    pub col: usize,
    pub exact_x: Option<usize>,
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
    /// Added to a block-relative `exact_x` to make it relative to the editor's text column.
    exact_x_offset: isize,
}

impl LiveRows {
    /// `heights[line]` = screen rows of that line; `targets` = the rendered blocks in document order;
    /// `exact_x_offset` = block rect x minus the editor text column x.
    pub fn new(heights: Vec<u32>, targets: Vec<LiveBlockTargets>, exact_x_offset: isize) -> Self {
        let mut prefix = Vec::with_capacity(heights.len() + 1);
        prefix.push(0);
        let mut total = 0usize;
        for height in &heights {
            total += *height as usize;
            prefix.push(total);
        }
        debug_assert!(targets.windows(2).all(|pair| pair[0].start < pair[1].start));
        Self { heights, prefix, targets, exact_x_offset }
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

    /// The source position behind rendered row `row` of unit `line`, or `None` when `line` is not the first
    /// line of a rendered block (it is source text).
    pub fn target(&self, line: usize, row: usize) -> Option<LiveRowTarget> {
        let index = self.targets.binary_search_by_key(&line, |block| block.start).ok()?;
        let block = &self.targets[index];
        let target = block.rows.get(row).or(block.rows.last())?;
        let exact_x = target.exact_x.and_then(|x| usize::try_from(x as isize + self.exact_x_offset).ok());
        Some(LiveRowTarget { line: block.start + target.line, col: target.col, exact_x })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_resolve_rendered_rows_and_ignore_source_lines() {
        let target = |line, exact_x| LiveRowTarget { line, col: 0, exact_x };
        let block = |start| LiveBlockTargets { start, rows: vec![target(0, Some(2)), target(1, None), target(2, Some(1))].into() };
        let rows = LiveRows::new(vec![3, 0, 0, 1, 2, 3, 0, 0], vec![block(0), block(5)], -2);
        assert_eq!(rows.rows_before(3), 3);
        assert_eq!(rows.rows_before(5), 6);
        assert_eq!(rows.target(0, 0), Some(target(0, Some(0))));
        assert_eq!(rows.target(5, 1), Some(target(6, None)), "lines are relative to the block start");
        assert_eq!(rows.target(5, 9), Some(target(7, None)), "rows past the end map to the last row; an x left of the text column is dropped");
        assert_eq!(rows.target(3, 0), None, "line 3 is source text");
    }
}
