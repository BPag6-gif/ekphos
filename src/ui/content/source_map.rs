//! Click mapping of the live editor: for every rendered row of a block, where each drawn character comes from
//! in the source line (`crate::editor::RowMap`), so a click at screen x puts the cursor on the source
//! character under the pointer even though the row hides markup (`**`, `[`, `](url)`, `# `, `> `, list
//! markers, task boxes), draws decorations (bullets, bars, checkboxes) or shows big headings.
//!
//! How it is built, once per cached block model (never per frame): the item is drawn into a scratch buffer by
//! the very renderer the live view uses, so wrapping, wide characters, bullets and bars are exactly what is
//! on screen; the rows' cells are then aligned, left to right, with the item's visible source characters
//! ([`inline_chars`]: what the inline parser keeps, each with its source column). Cells that match the next
//! visible character become runs of the map; every other cell is a decoration and gets no run, so a click
//! on it resolves to the nearest character. Big headings are not drawn into cells, so their runs come from
//! the OSC 66 chunks of the plan instead (`big_maps`).
use super::*;
use crate::app::{DocumentLinkRange, TableMetadata};
use crate::core::markdown::CalloutKind;
use crate::editor::{RowMap, Run};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::Terminal;
use unicode_segmentation::UnicodeSegmentation;

/// What mapping the items of one block needs besides the item.
pub(super) struct MapContext<'a> {
    pub(super) app: &'a App,
    pub(super) theme: &'a Theme,
    pub(super) document: &'a DocumentSnapshot,
    pub(super) items: &'a [ContentItem],
    pub(super) tables: &'a [TableMetadata],
    pub(super) link_ranges: &'a [DocumentLinkRange],
    pub(super) inline_math: &'a [Vec<InlineMathRenderState>],
    pub(super) heights: &'a [u16],
    pub(super) text_heights: &'a [u16],
    /// Width of the block's drawing rect.
    pub(super) width: u16,
    pub(super) big_headings: bool,
}

/// Rows of an item taller than this are not mapped (a runaway scratch buffer helps nobody).
const MAX_SCRATCH_ROWS: u16 = 400;

/// The map of every rendered row of item `index` (empty when the item has no mapping: its rows then point at
/// the start of the item's source line).
pub(super) fn item_row_maps(cx: &MapContext<'_>, index: usize) -> Vec<RowMap> {
    let Some(item) = cx.items.get(index) else { return Vec::new() };
    let validator = |target: &str| cx.app.wiki_link_exists(target);
    let source_line = item.source_line();
    match item {
        ContentItem::TextLine { range, callout, .. } => {
            let raw = cx.document.slice(*range);
            let line = normalize_whitespace(raw);
            let (line_end, base) = line_geometry(cx.document, source_line, *range);
            let cols = Cols::new(raw, base);
            let math = &cx.inline_math[index];
            let chars = text_line_chars(cx, &line, *callout, math, &cols);
            if cx.big_headings && callout.is_none() && math.is_empty() && cx.link_ranges.get(index).is_none_or(|range| range.image_count == 0) {
                let rows = cx.heights[index];
                if let Some(plan) = big_heading::plan(&line, cx.width, rows).filter(|plan| plan.height() == rows) {
                    return big_maps(&plan, &chars, line_end);
                }
            }
            if let Some(map) = fast_prefix(&line, *callout, math, cx.text_heights[index]).and_then(|prefix| single_row_map(&chars, prefix, line_end)) {
                return vec![map];
            }
            let rect = scratch_rect(cx, cx.text_heights[index]);
            let rows = scratch(rect, |f| {
                let _ = render_content_line(f, raw, RenderContext::new(cx.theme, rect, false, 0, false), Some(validator), None, math, *callout);
            });
            align_rows(&rows, &chars, line_end)
        }
        ContentItem::TaskItem { text, checked, indent, .. } => {
            let raw = cx.document.slice(*text);
            let expanded = expand_tabs(raw);
            let (line_end, base) = line_geometry(cx.document, source_line, *text);
            let cols = Cols::new(raw, base);
            let math = &cx.inline_math[index];
            let mut chars = Vec::new();
            inline_chars(&expanded, 0, &cols, cx.theme, math, &mut chars);
            let rect = scratch_rect(cx, cx.text_heights[index]);
            let state = TaskItemRenderState { checked: *checked, indent: *indent as usize, has_next_sibling: super::layout::task_has_next_sibling(cx.items, index, *indent) };
            let rows = scratch(rect, |f| {
                let _ = render_task_item(f, raw, state, RenderContext::new(cx.theme, rect, false, 0, false), Some(validator), math);
            });
            align_rows(&rows, &chars, line_end)
        }
        ContentItem::Callout { range, .. } => {
            let raw = cx.document.slice(*range);
            let line = normalize_whitespace(raw);
            let Some(callout) = crate::core::markdown::callout(&line) else { return Vec::new() };
            let (line_end, base) = line_geometry(cx.document, source_line, *range);
            let cols = Cols::new(raw, base);
            let mut chars = Vec::new();
            if !callout.title.is_empty() {
                inline_chars(callout.title, char_index(&line, offset_in(&line, callout.title)), &cols, cx.theme, &[], &mut chars);
            }
            let rect = scratch_rect(cx, cx.text_heights[index]);
            let rows = scratch(rect, |f| render_callout_header(f, raw, false, RenderContext::new(cx.theme, rect, false, 0, false)));
            align_rows(&rows, &chars, line_end)
        }
        ContentItem::CodeLine { range, .. } => {
            let raw = cx.document.slice(*range);
            let (line_end, base) = line_geometry(cx.document, source_line, *range);
            let cols = Cols::new(raw, base);
            let expanded = expand_tabs(raw);
            let chars: Vec<(char, u32)> = expanded.chars().enumerate().map(|(position, ch)| (ch, cols.at(position))).collect();
            if cx.heights[index] == 1 {
                if let Some(map) = single_row_map(&chars, CODE_PREFIX, line_end) {
                    return vec![map];
                }
            }
            let rect = scratch_rect(cx, cx.heights[index]);
            let rows = scratch(rect, |f| render_code_line(f, cx.theme, raw, None, rect, false));
            align_rows(&rows, &chars, line_end)
        }
        ContentItem::TableRow { cells, is_separator: false, is_header, table, .. } => {
            let Some(metadata) = cx.tables.get(*table as usize) else { return Vec::new() };
            table_maps(cx, index, cells, *is_header, metadata)
        }
        _ => Vec::new(),
    }
}

/// Columns before the text of a code line (`  │ `).
const CODE_PREFIX: u16 = 4;

/// Set by tests to compare the fast path with the scratch render.
#[cfg(test)]
pub(super) static NO_FAST_PATH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Most lines are one plain row behind a prefix whose width is known (2 columns, or 2 + indent + `• ` for a
/// bullet): their map is just the characters laid out from there, with no scratch render. `None` for
/// everything else (headings, quotes, callout lines, dividers, math, wrapped rows).
fn fast_prefix(line: &str, callout: Option<CalloutKind>, math: &[InlineMathRenderState], rows: u16) -> Option<u16> {
    #[cfg(test)]
    if NO_FAST_PATH.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    if callout.is_some() || !math.is_empty() || rows != 1 || big_heading::parse_heading(line).is_some() || crate::core::divider::parse_divider(line).is_some() {
        return None;
    }
    if let Some((indent, _)) = unordered_list_parts(line) {
        return u16::try_from(4 + indent.chars().count()).ok();
    }
    (!line.starts_with("> ")).then_some(2)
}

/// The map of a single row whose characters start at `prefix` and follow each other. `None` when a character
/// has no width of its own (combining marks, controls), which the scratch render handles.
fn single_row_map(chars: &[(char, u32)], prefix: u16, line_end: u32) -> Option<RowMap> {
    #[cfg(test)]
    if NO_FAST_PATH.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    let mut runs = Runs::default();
    let mut x = prefix;
    for &(ch, col) in chars {
        let width = u16::try_from(UnicodeWidthChar::width(ch).filter(|width| *width > 0)?).ok()?;
        runs.push(&Cell { ch, extra: 0, x, w: width, group: u32::from(width) }, col);
        x = x.checked_add(width)?;
    }
    Some(RowMap { runs: runs.runs.into(), end_col: line_end })
}

fn scratch_rect(cx: &MapContext<'_>, rows: u16) -> Rect {
    Rect { x: 0, y: 0, width: cx.width, height: rows.clamp(1, MAX_SCRATCH_ROWS) }
}

/// One drawn character cell: its first `char`, how many more chars (combining marks) ride in its symbol, and
/// where it is. `group` keeps cells of different widths (or big chunks) in different runs.
#[derive(Clone, Copy, Debug)]
struct Cell {
    ch: char,
    extra: u8,
    x: u16,
    w: u16,
    group: u32,
}

/// Draw with `draw` into a scratch buffer of `rect`'s size and return its rows as cells (trailing blanks cut).
fn scratch(rect: Rect, draw: impl FnOnce(&mut Frame)) -> Vec<Vec<Cell>> {
    let Ok(mut terminal) = Terminal::new(TestBackend::new(rect.width, rect.height));
    let Ok(done) = terminal.draw(draw);
    (0..done.buffer.area.height).map(|y| row_cells(done.buffer, y)).collect()
}

fn row_cells(buffer: &Buffer, y: u16) -> Vec<Cell> {
    let mut cells = Vec::new();
    let mut x = buffer.area.left();
    while x < buffer.area.right() {
        let symbol = buffer[(x, y)].symbol();
        if symbol.is_empty() {
            x += 1;
            continue;
        }
        let width = UnicodeWidthStr::width(symbol).max(1) as u16;
        let mut chars = symbol.chars();
        let ch = chars.next().unwrap_or(' ');
        cells.push(Cell { ch, extra: chars.count().min(255) as u8, x, w: width, group: u32::from(width) });
        x += width;
    }
    while cells.last().is_some_and(|cell| cell.ch == ' ') {
        cells.pop();
    }
    cells
}

/// Source column of every character of a (tab-expanded) text.
struct Cols {
    base: u32,
    tabs: Option<Vec<u32>>,
}

impl Cols {
    /// `raw` is the source text the characters come from, `base` its first column in its source line. Tabs
    /// are drawn as 4 spaces, all standing for the tab's column.
    fn new(raw: &str, base: u32) -> Self {
        let tabs = raw.contains('\t').then(|| {
            let mut cols = Vec::new();
            for (position, ch) in raw.chars().enumerate() {
                cols.extend(std::iter::repeat_n(base + position as u32, if ch == '\t' { 4 } else { 1 }));
            }
            cols
        });
        Self { base, tabs }
    }

    fn at(&self, position: usize) -> u32 {
        match &self.tabs {
            Some(cols) => cols.get(position).copied().unwrap_or_else(|| cols.last().map_or(self.base, |last| last + 1)),
            None => self.base + position as u32,
        }
    }
}

/// `(characters in source line `line`, column of `range`'s start)`.
fn line_geometry(document: &DocumentSnapshot, line: usize, range: DocumentRange) -> (u32, u32) {
    let Some(line_range) = document.line_range(line) else { return (0, 0) };
    let end = document.slice(line_range).chars().count() as u32;
    let base = document.body().get(line_range.start()..range.start()).map_or(0, |before| before.chars().count()) as u32;
    (end, base)
}

/// Byte offset of `part` (a sub-slice) within `whole`.
fn offset_in(whole: &str, part: &str) -> usize {
    let offset = (part.as_ptr() as usize).wrapping_sub(whole.as_ptr() as usize);
    debug_assert!(offset <= whole.len(), "{part:?} is not part of {whole:?}");
    offset.min(whole.len())
}

/// Character index of byte offset `byte` in `text`.
fn char_index(text: &str, byte: usize) -> usize {
    text.get(..byte).map_or(0, |before| before.chars().count())
}

/// The visible characters of `body` as the inline renderer draws them, each with its source column.
/// `start` is the character index of `body`'s first char in the text `cols` covers.
fn inline_chars(body: &str, start: usize, cols: &Cols, theme: &Theme, math: &[InlineMathRenderState], out: &mut Vec<(char, u32)>) {
    let (spans, origins) = parse_inline_with_origins::<fn(&str) -> bool>(body, theme, None, None, math);
    for (span, origin) in spans.iter().zip(origins) {
        let (offset, exact) = match origin {
            Origin::Exact(offset) => (offset, true),
            Origin::Whole(offset) => (offset, false),
        };
        let first = start + char_index(body, offset);
        let content = span.content.as_ref();
        if is_inline_math_placeholder(content) {
            // Drawn as blanks (the live view does not draw the math image).
            out.extend(content.chars().skip(1).map(|_| (' ', cols.at(first))));
            continue;
        }
        let content = content.strip_prefix(INLINE_MATH_TEXT_MARKER).unwrap_or(content);
        out.extend(content.chars().enumerate().map(|(position, ch)| (ch, cols.at(if exact { first + position } else { first }))));
    }
}

/// The visible characters of a text line, mirroring how `render_content_line` strips its markers.
fn text_line_chars(cx: &MapContext<'_>, line: &str, callout: Option<CalloutKind>, math: &[InlineMathRenderState], cols: &Cols) -> Vec<(char, u32)> {
    let mut out = Vec::new();
    let plain = |text: &str, out: &mut Vec<(char, u32)>| {
        let first = char_index(line, offset_in(line, text));
        out.extend(text.chars().enumerate().map(|(position, ch)| (ch, cols.at(first + position))));
    };
    let inline = |text: &str, out: &mut Vec<(char, u32)>| inline_chars(text, char_index(line, offset_in(line, text)), cols, cx.theme, math, out);
    if callout.is_some() {
        let body = crate::core::markdown::quote_body(line).unwrap_or(line);
        if crate::core::markdown::callout(body).is_some() {
            return out;
        }
        if let Some(quoted) = crate::core::markdown::quote_body(body) {
            inline(quoted, &mut out);
        } else if let Some(heading) = crate::core::markdown::heading(body) {
            plain(heading.text, &mut out);
        } else if let Some((_, item)) = unordered_list_parts(body) {
            inline(item, &mut out);
        } else {
            inline(body, &mut out);
        }
    } else if let Some((_, text)) = big_heading::parse_heading(line) {
        plain(text, &mut out);
    } else if crate::core::divider::parse_divider(line).is_some() {
    } else if let Some((_, body)) = unordered_list_parts(line) {
        inline(body, &mut out);
    } else if line.starts_with("> ") {
        inline(line.trim_start_matches("> "), &mut out);
    } else {
        inline(line, &mut out);
    }
    out
}

fn same(drawn: char, source: char) -> bool {
    drawn == source || (drawn.is_alphabetic() && source.is_alphabetic() && drawn.to_uppercase().eq(source.to_uppercase()))
}

/// Runs of one row, merged while characters continue each other.
#[derive(Default)]
struct Runs {
    runs: Vec<Run>,
    last_group: u32,
}

impl Runs {
    fn push(&mut self, cell: &Cell, col: u32) {
        if let Some(last) = self.runs.last_mut() {
            let continues = self.last_group == cell.group && u32::from(last.x) + u32::from(last.cells) == u32::from(cell.x) && last.col + u32::from(last.chars) == col && last.chars < u16::MAX && last.cells <= u16::MAX - cell.w;
            if continues {
                last.cells += cell.w;
                last.chars += 1;
                return;
            }
        }
        self.runs.push(Run { x: cell.x, cells: cell.w, chars: 1, col });
        self.last_group = cell.group;
    }
}

/// Align one row's `cells` with the visible characters `chars` from `*next` on, recording a run for every
/// cell that is one of them. Whatever precedes the content (cursor marker, bullet, bar, checkbox, padding)
/// matches nothing and is skipped; whitespace the wrapper dropped at a line break is skipped in `chars`.
fn align_segment(cells: &[Cell], chars: &[(char, u32)], next: &mut usize, runs: &mut Runs) {
    if *next > 0 {
        while chars.get(*next).is_some_and(|(ch, _)| ch.is_whitespace()) {
            *next += 1;
        }
    }
    let ahead = |start: usize, from: usize| {
        let length = 3.min(cells.len() - start).min(chars.len() - from);
        length > 0 && (0..length).all(|offset| same(cells[start + offset].ch, chars[from + offset].0))
    };
    if *next >= chars.len() {
        return;
    }
    let Some(first) = (0..cells.len()).find(|&start| ahead(start, *next)) else { return };
    let mut at = first;
    while at < cells.len() {
        let cell = cells[at];
        let Some(&(ch, col)) = chars.get(*next) else { break };
        if same(cell.ch, ch) {
            runs.push(&cell, col);
            *next = (*next + 1 + usize::from(cell.extra)).min(chars.len());
            at += 1;
        } else if ch.is_whitespace() && !cell.ch.is_whitespace() {
            *next += 1;
        } else if let Some(resync) = (*next + 1..chars.len().min(*next + 24)).find(|&candidate| same(cell.ch, chars[candidate].0) && cells.get(at + 1).is_none_or(|following| chars.get(candidate + 1).is_none_or(|(after, _)| same(following.ch, *after)))) {
            *next = resync;
        } else {
            at += 1;
        }
    }
}

/// The end column of a row after its content was consumed up to `next`: the next unmatched visible
/// character, or the end of the source line once only whitespace is left.
fn row_end(chars: &[(char, u32)], next: usize, line_end: u32) -> u32 {
    match chars.get(next..).and_then(|rest| rest.iter().find(|(ch, _)| !ch.is_whitespace())) {
        Some(_) => chars[next].1,
        None => line_end,
    }
}

fn align_rows(rows: &[Vec<Cell>], chars: &[(char, u32)], line_end: u32) -> Vec<RowMap> {
    let mut next = 0;
    rows.iter()
        .map(|cells| {
            let mut runs = Runs::default();
            align_segment(cells, chars, &mut next, &mut runs);
            RowMap { runs: runs.runs.into(), end_col: row_end(chars, next, line_end) }
        })
        .collect()
}

/// Big heading rows: both rows of a big line map the same runs. Each chunk of the plan is one group; inside
/// it characters spread over the chunk's cells in proportion to their width (`2 * n/d` cells per narrow
/// character), which is how the terminal scales them.
fn big_maps(plan: &big_heading::BigHeadingPlan, chars: &[(char, u32)], line_end: u32) -> Vec<RowMap> {
    let mut next = 0;
    let mut maps = Vec::new();
    for text in &plan.lines {
        let mut cells: Vec<Cell> = Vec::new();
        let mut x = plan.prefix_cols;
        for (chunk_index, chunk) in big_heading::chunks(text, plan.tier).iter().enumerate() {
            let graphemes: Vec<(&str, usize)> = chunk.text.graphemes(true).map(|grapheme| (grapheme, UnicodeWidthStr::width(grapheme))).collect();
            let units: usize = graphemes.iter().map(|(_, width)| *width).sum::<usize>().max(1);
            let mut before = 0usize;
            for (grapheme, width) in graphemes {
                let mut grapheme_chars = grapheme.chars();
                let ch = grapheme_chars.next().unwrap_or(' ');
                let extra = grapheme_chars.count().min(255) as u8;
                if width == 0 {
                    if let Some(previous) = cells.last_mut() {
                        previous.extra = previous.extra.saturating_add(1 + extra);
                    }
                    continue;
                }
                let start = x + (before * usize::from(chunk.cells) / units) as u16;
                let end = x + ((before + width) * usize::from(chunk.cells) / units) as u16;
                cells.push(Cell { ch, extra, x: start, w: (end - start).max(1), group: 1000 + chunk_index as u32 });
                before += width;
            }
            x += chunk.cells;
        }
        let mut runs = Runs::default();
        align_segment(&cells, chars, &mut next, &mut runs);
        let map = RowMap { runs: runs.runs.into(), end_col: row_end(chars, next, line_end) };
        maps.push(map.clone());
        maps.push(map);
    }
    maps
}

/// A table row: every cell is aligned on its own (its text wraps inside its column), in the x range the
/// renderer gives the column (`│`, then `width + 2` cells of padding and text).
fn table_maps(cx: &MapContext<'_>, index: usize, cells: &[DocumentRange], is_header: bool, metadata: &TableMetadata) -> Vec<RowMap> {
    let (line_end, _) = line_geometry(cx.document, cx.items[index].source_line(), cells.first().copied().unwrap_or(DocumentRange::new(0, 0)));
    let natural: Vec<usize> = metadata.column_widths.iter().map(|width| usize::from(*width)).collect();
    let widths = cap_column_widths(&natural, usize::from(cx.width).saturating_sub(3 + 3 * natural.len()));
    let rect = scratch_rect(cx, cx.heights[index]);
    let rows = scratch(rect, |f| render_table_row(f, cx.document, cells, (false, is_header), &metadata.column_widths, &metadata.alignments, RenderContext::new(cx.theme, rect, false, 0, false)));
    let mut per_row: Vec<Runs> = rows.iter().map(|_| Runs::default()).collect();
    let mut x = 3usize;
    for (cell_index, range) in cells.iter().enumerate() {
        let width = widths.get(cell_index).copied().unwrap_or(0);
        let (region_start, region_end) = (x, x + width + 2);
        x = region_end + 1;
        let raw = cx.document.slice(*range);
        let expanded = expand_tabs(raw);
        let (_, base) = line_geometry(cx.document, cx.items[index].source_line(), *range);
        let cols = Cols::new(raw, base);
        let mut chars = Vec::new();
        for logical in split_cell_by_br(&expanded) {
            inline_chars(logical, char_index(&expanded, offset_in(&expanded, logical)), &cols, cx.theme, &[], &mut chars);
        }
        let mut next = 0;
        for (row, runs) in rows.iter().zip(&mut per_row) {
            let inside: Vec<Cell> = row.iter().copied().filter(|cell| usize::from(cell.x) >= region_start && usize::from(cell.x) < region_end).collect();
            align_segment(&inside, &chars, &mut next, runs);
        }
    }
    per_row.into_iter().map(|runs| RowMap { runs: runs.runs.into(), end_col: line_end }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visible(text: &str) -> Vec<(char, u32)> {
        let mut out = Vec::new();
        inline_chars(text, 0, &Cols::new(text, 0), &Theme::default(), &[], &mut out);
        out
    }

    fn cells(text: &str, x: u16) -> Vec<Cell> {
        text.chars().enumerate().map(|(position, ch)| Cell { ch, extra: 0, x: x + position as u16, w: 1, group: 1 }).collect()
    }

    #[test]
    fn origins_say_where_each_span_comes_from() {
        let text = "a **b** [l](u) `c` [[w|al]] ~~s~~ end";
        let (spans, origins) = parse_inline_with_origins::<fn(&str) -> bool>(text, &Theme::default(), None, None, &[]);
        assert_eq!(spans.len(), origins.len());
        for (span, origin) in spans.iter().zip(&origins) {
            match origin {
                Origin::Exact(offset) => assert!(text[*offset..].starts_with(span.content.as_ref()), "{span:?} at {offset}"),
                Origin::Whole(_) => {}
            }
        }
        let plain: String = spans.iter().map(|span| span.content.as_ref()).collect();
        let reference: String = parse_inline_formatting::<fn(&str) -> bool>(text, &Theme::default(), None, None).iter().map(|span| span.content.as_ref()).collect();
        assert_eq!(plain, reference, "the origins variant draws the same text");
        assert_eq!(plain, "a b l c al s end");
    }

    #[test]
    fn visible_chars_carry_their_source_columns() {
        // `**b**` hides 4 columns, a link hides its brackets and destination.
        let chars = visible("a **b** [lk](u) z");
        let columns: Vec<(char, u32)> = chars.iter().filter(|(ch, _)| !ch.is_whitespace()).copied().collect();
        assert_eq!(columns, vec![('a', 0), ('b', 4), ('l', 9), ('k', 10), ('z', 16)]);
        // A destination shown for an empty label stands for the link's start.
        assert!(visible("[](http://x)").iter().all(|(_, col)| *col == 0));
    }

    #[test]
    fn alignment_skips_decorations_and_dropped_whitespace() {
        let chars = visible("one two three");
        let mut next = 0;
        let mut runs = Runs::default();
        align_segment(&cells("  • one two", 0), &chars, &mut next, &mut runs);
        assert_eq!(runs.runs, vec![Run { x: 4, cells: 7, chars: 7, col: 0 }]);
        // The wrapper dropped the space at the break; the continuation row is indented.
        let mut runs = Runs::default();
        align_segment(&cells("    three", 0), &chars, &mut next, &mut runs);
        assert_eq!(runs.runs, vec![Run { x: 4, cells: 5, chars: 5, col: 8 }]);
        assert_eq!(row_end(&chars, next, 13), 13);
    }

    #[test]
    fn a_decoration_equal_to_the_first_character_does_not_fool_the_start() {
        let chars = visible("• real");
        let mut next = 0;
        let mut runs = Runs::default();
        align_segment(&cells("  • • real", 0), &chars, &mut next, &mut runs);
        assert_eq!(runs.runs, vec![Run { x: 4, cells: 6, chars: 6, col: 0 }], "the second bullet is the text, the first is the marker");
    }

    #[test]
    fn wide_characters_make_runs_of_their_own_width() {
        let chars = visible("a宽宽b");
        let row = vec![Cell { ch: 'a', extra: 0, x: 2, w: 1, group: 1 }, Cell { ch: '宽', extra: 0, x: 3, w: 2, group: 2 }, Cell { ch: '宽', extra: 0, x: 5, w: 2, group: 2 }, Cell { ch: 'b', extra: 0, x: 7, w: 1, group: 1 }];
        let mut next = 0;
        let mut runs = Runs::default();
        align_segment(&row, &chars, &mut next, &mut runs);
        assert_eq!(runs.runs, vec![Run { x: 2, cells: 1, chars: 1, col: 0 }, Run { x: 3, cells: 4, chars: 2, col: 1 }, Run { x: 7, cells: 1, chars: 1, col: 3 }]);
    }
}
