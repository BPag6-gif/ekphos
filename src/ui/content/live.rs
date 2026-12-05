//! Live (WYSIWYG) editing: in Edit mode with `editor.live_editor` on, every markdown block is drawn rendered
//! except the block(s) holding the cursor or a selection, which stay editable source.
//!
//! - Blocks come from [`segment_blocks`]; each rendered block is parsed on its own by the note view's parser
//!   (`parse_markdown_block`), measured by the shared [`ItemMetrics`] and drawn by the note view's item
//!   renderers — there is no second markdown renderer here, only the glue that places blocks.
//! - Block models (parse + heights) are cached by block text and pane size, so an edit re-measures only the
//!   edited block, and the block being typed in is source (it is never measured while it has the cursor).
//! - The editor scrolls through the shared row viewport: [`prepare_live_editor`] hands the editor a
//!   [`LiveRows`] geometry (rendered height on a block's first line, source height on the cursor block's
//!   lines) and every scroll, clamp, click and scrollbar computation runs through `row_viewport` on it.
//! - Unfinished constructs (an unclosed fence or `$$`) are "healed" (see `core::streaming_heal`): they only
//!   extend to the next blank line and are previewed as if closed, so they never swallow later blocks.
use super::*;
use crate::app::{parse_markdown_block, ParsedBlock};
use crate::core::markdown::DisplayMathDelimiter;
use crate::editor::{LiveBlockTargets, LiveRowTarget, LiveRows};
use crate::ui::editor::EditorLayout;
use crate::ui::row_viewport::RowGeometry;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Image-state keys of live blocks live in their own range so they never collide with the note view's
/// per-item keys (which are item indices).
const LIVE_IMAGE_KEY_BASE: usize = usize::MAX / 2;

/// How an unfinished block is closed for its preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Heal {
    None,
    /// An opening ``` with no closing fence.
    Fence,
    /// `$$` / `\[` with no closer.
    Math(DisplayMathDelimiter),
}

/// Source lines `start..end` that render as one unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LiveBlock {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) heal: Heal,
    pub(crate) frontmatter: bool,
}

fn is_table_line(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.len() >= 2 && trimmed.starts_with('|') && trimmed.ends_with('|')
}

fn is_details_start(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.starts_with("<details") && (trimmed.ends_with('>') || trimmed.contains("><"))
}

/// Split a document into live blocks, following the note view parser's rules (`parse_document`): a closed
/// code fence, display-math block, callout, `<details>` element or table is one block; every other line is
/// its own block. An unclosed fence or display-math opener is tentative: it runs to the next blank line and
/// is healed for its preview instead of claiming the rest of the document.
pub(crate) fn segment_blocks(lines: &[&str]) -> Vec<LiveBlock> {
    let count = lines.len();
    let mut blocks = Vec::with_capacity(count);
    let mut index = 0;
    if let Some(close) = crate::core::markdown::frontmatter_end_in_lines(lines.iter().copied()) {
        blocks.push(LiveBlock { start: 0, end: close + 1, heal: Heal::None, frontmatter: true });
        index = close + 1;
    }
    let tentative_end = |from: usize| (from..count).find(|&line| lines[line].trim().is_empty()).unwrap_or(count);
    while index < count {
        let line = lines[index];
        let (end, heal) = if line.starts_with("```") {
            match (index + 1..count).find(|&candidate| lines[candidate].starts_with("```")) {
                Some(close) => (close + 1, Heal::None),
                None => (tentative_end(index + 1), Heal::Fence),
            }
        } else if crate::core::markdown::display_math_body(line).is_some() {
            (index + 1, Heal::None)
        } else if let Some(opening) = crate::core::markdown::display_math_opening(line) {
            match crate::core::markdown::find_display_math_closing_line(opening.delimiter, (index + 1..count).map(|candidate| (candidate, lines[candidate]))) {
                Some(close) => (close + 1, Heal::None),
                None => (tentative_end(index + 1), Heal::Math(opening.delimiter)),
            }
        } else if crate::core::markdown::callout(line).is_some() {
            let body = lines[index + 1..].iter().take_while(|source| source.starts_with('>') && crate::core::markdown::callout(source).is_none()).count();
            (index + 1 + body, Heal::None)
        } else if is_details_start(line) {
            ((index + 1..count).find(|&candidate| lines[candidate].contains("</details>")).map_or(index + 1, |close| close + 1), Heal::None)
        } else if is_table_line(line) {
            (index + 1 + lines[index + 1..].iter().take_while(|source| is_table_line(source)).count(), Heal::None)
        } else {
            (index + 1, Heal::None)
        };
        blocks.push(LiveBlock { start: index, end: end.max(index + 1), heal, frontmatter: false });
        index = end.max(index + 1);
    }
    blocks
}

/// The text a block is previewed from: its source, with closers appended when it is unfinished.
pub(crate) fn preview_text(lines: &[&str], heal: Heal) -> String {
    let source = lines.join("\n");
    match heal {
        Heal::None => source,
        Heal::Fence => format!("{source}\n```"),
        Heal::Math(_) => crate::core::streaming_heal::heal_streaming_display_math(&source).into_owned(),
    }
}

/// One rendered block: parsed items, their render states and heights, and where each rendered row points.
struct BlockModel {
    document: DocumentSnapshot,
    parsed: ParsedBlock,
    inline_math: Vec<Vec<InlineMathRenderState>>,
    math: Vec<Option<MathBlockRenderState>>,
    diagrams: Vec<Option<DiagramBlockState>>,
    text_heights: Vec<u16>,
    heights: Vec<u16>,
    height: usize,
    /// Per rendered row: where it points in the block's source (see `LiveRowTarget`).
    rows: Arc<[LiveRowTarget]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ModelKey {
    text: u64,
    width: u16,
    max_height: u16,
    image_heights: (u16, u16),
    big_headings: bool,
    quote_indent: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LayoutKey {
    revision: u64,
    line_count: usize,
    raw: (usize, usize),
    width: u16,
    max_height: u16,
    image_heights: (u16, u16),
    big_headings: bool,
    quote_indent: usize,
    source_width: usize,
    wrap: bool,
    /// Rendered blocks start this many columns right of the text area so their text lines up with the
    /// source text after the line-number gutter (the note renderers lead with a 2-column marker).
    shift: u16,
}

/// Live-editor caches, kept on the editor session (reset whenever the editor's buffer is replaced).
#[derive(Default)]
pub struct LiveEditorState {
    segmented: Option<(u64, usize)>,
    blocks: Vec<LiveBlock>,
    /// Block index of every source line.
    line_block: Vec<u32>,
    /// Hash of each block's preview text.
    block_text: Vec<u64>,
    models: HashMap<ModelKey, Arc<BlockModel>>,
    layout: Option<LayoutKey>,
    /// `content.blockquote_indent` the models were measured with (part of every model's key).
    quote_indent: usize,
    /// Raw (source-shown) blocks, inclusive.
    raw_blocks: (usize, usize),
}

impl LiveEditorState {
    fn is_raw(&self, block: usize) -> bool {
        (self.raw_blocks.0..=self.raw_blocks.1).contains(&block)
    }

    fn model_key(&self, block: usize, width: u16, max_height: u16, image_heights: (u16, u16), big_headings: bool) -> ModelKey {
        ModelKey { text: self.block_text[block], width, max_height, image_heights, big_headings, quote_indent: self.quote_indent }
    }
}

fn hash_block(lines: &[&str], block: &LiveBlock) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let heal: u8 = match block.heal {
        Heal::None => 0,
        Heal::Fence => 1,
        Heal::Math(DisplayMathDelimiter::Dollar) => 2,
        Heal::Math(DisplayMathDelimiter::Bracket) => 3,
    };
    (block.frontmatter, heal).hash(&mut hasher);
    for line in &lines[block.start..block.end] {
        line.hash(&mut hasher);
    }
    hasher.finish()
}

/// Where the rendered text of a line item starts: the source column its body begins at, and (when the row
/// shows that body unchanged) the x of its first character within the block's rect.
fn item_text_origin(document: &DocumentSnapshot, item: &ContentItem, theme: &Theme, quote: (usize, u16)) -> (usize, Option<usize>) {
    let line = document.line(item.source_line()).unwrap_or("");
    match item {
        ContentItem::TextLine { heading_level, callout: None, .. } => {
            if *heading_level > 0 || line.starts_with('#') {
                let start = line.find(' ').map_or(line.len(), |space| space + 1);
                return (line[..start].chars().count(), None);
            }
            if let Some(quoted) = crate::core::markdown::quote_line(line) {
                // The body starts after the bars (drawn as wide as the `>` markers they replace, or not).
                let (indent, width) = quote;
                let bars = quote_bars_width(quoted.depth, indent, width);
                let plain = !line.contains(['\t', '\u{00A0}']) && parse_inline_formatting::<fn(&str) -> bool>(quoted.body, theme, None, None).iter().map(|span| span.content.as_ref()).collect::<String>() == quoted.body;
                return (line[..quoted.body_start].chars().count(), plain.then_some(2 + bars));
            }
            let start = crate::core::markdown::block_content_start(line);
            let body = &line[start..];
            let plain = !line.contains(['\t', '\u{00A0}']) && parse_inline_formatting::<fn(&str) -> bool>(body, theme, None, None).iter().map(|span| span.content.as_ref()).collect::<String>() == body;
            // Rendered as the 2-column marker, then (for a bullet) its indent and "• ", then the body.
            let body_x = match unordered_list_parts(line) {
                Some((indent, _)) => Some(2 + indent.chars().count() + 2),
                None => (start == 0).then_some(2),
            };
            (line[..start].chars().count(), body_x.filter(|_| plain))
        }
        ContentItem::TaskItem { text, .. } => {
            let line_start = document.line_range(item.source_line()).map_or(0, |range| range.start());
            let start = text.start().saturating_sub(line_start).min(line.len());
            (line.get(..start).map_or(0, |prefix| prefix.chars().count()), None)
        }
        _ => (0, None),
    }
}

fn build_model(app: &mut App, text: String, frontmatter_end: Option<usize>, block_lines: usize, width: u16, max_height: u16, big_headings: bool) -> BlockModel {
    let document = DocumentSnapshot::new(Arc::from(text));
    let parsed = parse_markdown_block(&document, frontmatter_end, &|target| app.wiki_link_exists(target));
    let count = parsed.items.len();
    let mut inline_math = vec![Vec::new(); count];
    let mut math = vec![None; count];
    let mut diagrams = vec![None; count];
    for (index, item) in parsed.items.iter().enumerate() {
        match item {
            ContentItem::TextLine { range, heading_level: 0, .. } | ContentItem::TaskItem { text: range, .. } => {
                for expression in crate::core::markdown::inline_math(document.slice(*range)) {
                    inline_math[index].push(InlineMathRenderState::Text(text_inline_math(app, ("", 0), expression.source)));
                }
            }
            ContentItem::MathBlock { range, marker, indent, .. } => {
                let latex = document.slice(*range).trim();
                let latex = crate::core::streaming_heal::heal_tex(latex);
                let offset = math_block_offset(document.slice(*marker), *indent);
                math[index] = Some(text_math_block(app, ("", 0), &latex, offset, Size::new(width, max_height)));
            }
            ContentItem::Diagram { range, .. } => diagrams[index] = Some(text_diagram_state(app, document.slice(*range), width)),
            _ => {}
        }
    }
    let theme = app.state.theme.clone();
    let metrics = ItemMetrics { theme: &theme, width, max_item_height: max_height.max(1), image_height: app.state.config.effective_image_height(), inline_image_height: app.state.config.effective_inline_image_height(), document: &document, tables: &parsed.tables, link_ranges: &parsed.link_ranges, big_headings, quote_indent: app.state.config.content.effective_blockquote_indent() };
    let text_heights: Vec<u16> = parsed.items.iter().enumerate().map(|(index, item)| metrics.text_height(index, item, &inline_math[index])).collect();
    let heights: Vec<u16> = parsed
        .items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let extras = ItemExtras { math: math[index].as_ref(), diagram: diagrams[index].as_ref(), highlight: None, details_open: true };
            metrics.item_height(index, item, text_heights[index], extras)
        })
        .collect();
    let mut rows = Vec::new();
    let last_line = block_lines.saturating_sub(1);
    for (item, height) in parsed.items.iter().zip(&heights) {
        let line = item.source_line().min(last_line);
        let (col, exact) = item_text_origin(&document, item, &theme, (metrics.quote_indent, width));
        for row in 0..*height {
            rows.push(LiveRowTarget { line, col, exact_x: if row == 0 && *height == 1 { exact } else { None } });
        }
    }
    if rows.is_empty() {
        // A blank line (an empty snapshot has no lines, so no items) or a block that draws nothing still
        // takes one row, so it keeps its place and can be clicked.
        rows.push(LiveRowTarget { line: 0, col: 0, exact_x: None });
    }
    let height = rows.len();
    let rows: Arc<[LiveRowTarget]> = rows.into();
    BlockModel { document, parsed, inline_math, math, diagrams, text_heights, heights, height, rows }
}

/// Whether Edit mode draws the live view: the `editor.live_editor` flag (read every frame) on a markdown note.
pub fn live_editor_active(app: &App) -> bool {
    // A design file's documentation pane is always live.
    (app.state.config.editor.live_editor && app.active_document_kind().is_none_or(|kind| kind.is_markdown())) || app.design_view_active()
}

/// Bring the live layout up to date for this frame and hand its row geometry to the editor. Returns whether
/// the layout changed (the caller then re-runs the editor's cursor follow on the new geometry). With the
/// live flag off it clears any live geometry and returns false.
pub fn prepare_live_editor(app: &mut App, layout: EditorLayout) -> bool {
    if !live_editor_active(app) {
        if app.editor.live_rows().is_some() {
            app.editor.set_live_rows(None);
        }
        return false;
    }
    let mut state = std::mem::take(&mut app.editor.live);
    let changed = update_live_layout(app, &mut state, layout);
    app.editor.live = state;
    changed
}

fn update_live_layout(app: &mut App, state: &mut LiveEditorState, layout: EditorLayout) -> bool {
    let gutter = app.editor.content_left_offset();
    let shift = gutter.saturating_sub(2);
    let width = u16::try_from(layout.inner_width).unwrap_or(u16::MAX).saturating_sub(shift);
    let max_height = u16::try_from(layout.inner_height).unwrap_or(u16::MAX).max(1);
    let image_heights = (app.state.config.effective_image_height(), app.state.config.effective_inline_image_height());
    let big_headings = app.big_headings_active();
    let quote_indent = app.state.config.content.effective_blockquote_indent();
    state.quote_indent = quote_indent;
    let revision = app.editor.revision();
    let line_count = app.editor.line_count();
    if state.segmented != Some((revision, line_count)) {
        let lines: Vec<&str> = (0..line_count).map(|row| app.editor.line(row).unwrap_or("")).collect();
        state.blocks = segment_blocks(&lines);
        state.line_block.clear();
        state.line_block.resize(line_count, 0);
        state.block_text.clear();
        for (index, block) in state.blocks.iter().enumerate() {
            state.line_block[block.start..block.end].fill(index as u32);
            state.block_text.push(hash_block(&lines, block));
        }
        state.segmented = Some((revision, line_count));
    }
    let (raw_low, raw_high) = app.editor.live_raw_span();
    let raw_blocks = match (state.line_block.get(raw_low), state.line_block.get(raw_high)) {
        // A design file's documentation pane shows every block rendered until you type in it.
        _ if app.design_view_active() && app.editor.mode != crate::app::Mode::Edit => (usize::MAX, usize::MAX),
        (Some(low), Some(high)) => (*low as usize, *high as usize),
        _ => (0, 0),
    };
    let key = LayoutKey { revision, line_count, raw: raw_blocks, width, max_height, image_heights, big_headings, quote_indent, source_width: layout.inner_width, wrap: app.editor.line_wrap_enabled(), shift };
    if state.layout == Some(key) && app.editor.live_rows().is_some() {
        return false;
    }
    state.raw_blocks = raw_blocks;
    // Measure the rendered blocks that are not cached yet (the raw ones are never measured).
    let missing: Vec<(usize, String)> = (0..state.blocks.len())
        .filter(|&index| !state.is_raw(index) && !state.models.contains_key(&state.model_key(index, width, max_height, image_heights, big_headings)))
        .map(|index| {
            let block = state.blocks[index];
            let lines: Vec<&str> = (block.start..block.end).map(|row| app.editor.line(row).unwrap_or("")).collect();
            (index, preview_text(&lines, block.heal))
        })
        .collect();
    for (index, text) in missing {
        let block = state.blocks[index];
        let frontmatter_end = block.frontmatter.then(|| block.end - block.start - 1);
        let model = build_model(app, text, frontmatter_end, block.end - block.start, width, max_height, big_headings);
        state.models.insert(state.model_key(index, width, max_height, image_heights, big_headings), Arc::new(model));
    }
    if state.models.len() > state.blocks.len() * 2 + 256 {
        let live: std::collections::HashSet<ModelKey> = (0..state.blocks.len()).map(|index| state.model_key(index, width, max_height, image_heights, big_headings)).collect();
        state.models.retain(|key, _| live.contains(key));
    }
    let mut heights = vec![0u32; line_count];
    let mut targets = Vec::new();
    for (index, block) in state.blocks.iter().enumerate() {
        if state.is_raw(index) {
            for (line, height) in heights.iter_mut().enumerate().take(block.end).skip(block.start) {
                *height = app.editor.source_line_height(line) as u32;
            }
            continue;
        }
        let Some(model) = state.models.get(&state.model_key(index, width, max_height, image_heights, big_headings)) else { continue };
        heights[block.start] = model.height as u32;
        targets.push(LiveBlockTargets { start: block.start, rows: Arc::clone(&model.rows) });
    }
    app.editor.set_live_rows(Some(LiveRows::new(heights, targets, shift as isize - gutter as isize)));
    state.layout = Some(key);
    true
}

/// A piece of the live view, top to bottom.
enum Piece {
    Source { first: usize, clip: usize, end: usize, y: u16, rows: u16 },
    Rendered { start: usize, model: Arc<BlockModel>, clip: usize, y: u16, rows: u16 },
}

/// What is on screen, walking the shared geometry from the viewport top (bounded by the view height).
fn plan(app: &App, view_height: usize) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let state = &app.editor.live;
    let Some((width, max_height, image_heights, big_headings)) = state.layout.map(|key| (key.width, key.max_height, key.image_heights, key.big_headings)) else { return pieces };
    let rows = app.editor.rows();
    let viewport = app.editor.viewport();
    let line_count = rows.unit_count();
    let mut y = -(viewport.clip as isize);
    let mut line = viewport.top;
    let view_height = view_height as isize;
    while y < view_height && line < line_count {
        let Some(&block_index) = state.line_block.get(line) else { break };
        let block_index = block_index as usize;
        let block = state.blocks[block_index];
        let clip = (-y).max(0) as usize;
        if state.is_raw(block_index) {
            let top = y.max(0);
            let mut bottom = y;
            let mut row = line;
            while row < block.end && bottom < view_height {
                bottom += rows.unit_height(row) as isize;
                row += 1;
            }
            let shown = bottom.min(view_height) - top;
            if shown > 0 {
                pieces.push(Piece::Source { first: line, clip, end: block.end, y: top as u16, rows: shown as u16 });
            }
            y = bottom;
            line = row;
            continue;
        }
        let height = if line == block.start { rows.unit_height(line) as isize } else { 0 };
        if height > 0 {
            if let Some(model) = state.models.get(&state.model_key(block_index, width, max_height, image_heights, big_headings)) {
                let top = y.max(0);
                let shown = (y + height).min(view_height) - top;
                if shown > 0 {
                    pieces.push(Piece::Rendered { start: block.start, model: Arc::clone(model), clip, y: top as u16, rows: shown as u16 });
                }
            }
        }
        y += height;
        line = block.end;
    }
    pieces
}

/// Draw the live editor's text area (frame and source/rendered blocks); the cursor, overflow markers and
/// scrollbar are drawn by `ui::editor` afterwards, as for the plain editor.
pub fn render_live_editor(f: &mut Frame, app: &mut App, layout: EditorLayout) {
    let inner = app.editor.render_frame(layout.area, f.buffer_mut());
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let view_height = layout.inner_height.min(usize::from(inner.height));
    let (shift, width) = app.editor.live.layout.map_or((0, 0), |key| (key.shift, key.width));
    let shift = shift.min(inner.width);
    let width = width.min(inner.width - shift);
    // Row highlighting belongs to editing; the design documentation pane shown without a cursor has none.
    let editing = app.editor.mode == crate::app::Mode::Edit;
    app.begin_image_frame();
    for piece in plan(app, view_height) {
        match piece {
            Piece::Source { first, clip, end, y, rows } => {
                let area = Rect { x: inner.x, y: inner.y + y, width: inner.width, height: rows };
                app.editor.render_source_rows(area, f.buffer_mut(), first, clip, end);
            }
            Piece::Rendered { start, model, clip, y, rows } => {
                let area = Rect { x: inner.x + shift, y: inner.y + y, width, height: rows };
                render_block(f, app, &model, start, area, clip);
                if editing {
                    if let Some((top, bottom)) = app.editor.hover_row().and_then(|hover| hovered_item_rows(&model.heights, clip, (area.y, rows), hover)) {
                        app.editor.tint_hovered_rows(f.buffer_mut(), inner, top, bottom);
                    }
                }
            }
        }
    }
    app.finish_image_frame();
}

/// The screen rows `top..bottom` of the rendered item under screen row `hover`, for a block drawn from screen row
/// `place.0` for `place.1` rows with its first `clip` rows scrolled off above (`heights` = rows per item). An item
/// is a source line, so a wrapped paragraph is tinted whole. `None` when the pointer is not on an item of the block.
fn hovered_item_rows(heights: &[u16], clip: usize, place: (u16, u16), hover: u16) -> Option<(i32, i32)> {
    let (area_y, rows) = place;
    let (shown_top, shown_bottom) = (i32::from(area_y), i32::from(area_y) + i32::from(rows));
    if !(shown_top..shown_bottom).contains(&i32::from(hover)) {
        return None;
    }
    let mut item_top = shown_top - clip as i32;
    for &height in heights {
        let item_bottom = item_top + i32::from(height);
        if (item_top..item_bottom).contains(&i32::from(hover)) {
            return Some((item_top, item_bottom));
        }
        item_top = item_bottom;
    }
    None
}

/// Draw rendered block `model` (source line `start`) into `area`, its first `clip` rows scrolled off above.
fn render_block(f: &mut Frame, app: &mut App, model: &BlockModel, start: usize, area: Rect, clip: usize) {
    let highlights = block_highlights(app, model);
    let theme = app.state.theme.clone();
    let mut offset = 0usize;
    let window_end = clip + usize::from(area.height);
    for (index, &height) in model.heights.iter().enumerate() {
        let height = usize::from(height);
        let item_top = offset;
        offset += height;
        if height == 0 || offset <= clip {
            continue;
        }
        if item_top >= window_end {
            break;
        }
        let draw = |f: &mut Frame, app: &mut App, rect: Rect, viewport: Rect, skipped: u16| draw_item(f, app, &theme, model, index, start, (rect, viewport, skipped), highlights.get(&index).cloned());
        if item_top < clip {
            let skip = (clip - item_top) as u16;
            let shown = (offset.min(window_end) - clip) as u16;
            render_clipped(f, app, Rect { x: area.x, y: area.y, width: area.width, height: shown }, height as u16, skip, |f, app, rect, viewport| draw(f, app, rect, viewport, skip));
        } else {
            let y = area.y + (item_top - clip) as u16;
            let shown = (offset.min(window_end) - item_top) as u16;
            let rect = Rect { x: area.x, y, width: area.width, height: shown };
            draw(f, app, rect, area, 0);
        }
    }
}

/// Draw an item whose first `skip` rows are scrolled off: render it whole offscreen, then copy the visible
/// rows into `target` (protocol images, which cannot be copied cell by cell, are redrawn shifted) — the same
/// technique as the note view's clipped top item.
fn render_clipped(f: &mut Frame, app: &mut App, target: Rect, height: u16, skip: u16, draw: impl FnOnce(&mut Frame, &mut App, Rect, Rect)) {
    let item_rect = Rect { x: target.x, y: 0, width: target.width, height: height.min(skip.saturating_add(target.height)) };
    let mut buffer = ratatui::buffer::Buffer::empty(item_rect);
    for x in item_rect.left()..item_rect.right() {
        if let Some(template) = f.buffer_mut().cell((x, target.y)).cloned() {
            for y in item_rect.top()..item_rect.bottom() {
                buffer[(x, y)] = template.clone();
            }
        }
    }
    std::mem::swap(f.buffer_mut(), &mut buffer);
    let previous_deferred = app.images.clip_deferred.replace(Vec::new());
    draw(f, app, item_rect, item_rect);
    std::mem::swap(f.buffer_mut(), &mut buffer);
    let deferred = std::mem::replace(&mut app.images.clip_deferred, previous_deferred).unwrap_or_default();
    for row in 0..target.height {
        for x in target.left()..target.right() {
            if let (Some(from), Some(to)) = (buffer.cell((x, skip + row)), f.buffer_mut().cell_mut((x, target.y + row))) {
                *to = from.clone();
            }
        }
    }
    for (key, placement) in deferred {
        if let Some(state) = app.images.image_states.get(&key) {
            let area = Rect { x: placement.x, y: target.y, width: placement.width, height: target.height };
            f.render_widget(SlicedImage::new(&state.image, SignedPosition::from((0, placement.y as i16 - skip as i16))), area);
        }
    }
}

/// Syntax highlighting of a rendered code block, by item index (only for blocks being drawn).
fn block_highlights(app: &mut App, model: &BlockModel) -> HashMap<usize, Vec<Span<'static>>> {
    let mut highlights = HashMap::new();
    let items = &model.parsed.items;
    let Some(ContentItem::CodeFence { language, .. }) = items.first() else { return highlights };
    let language = model.document.slice(*language).trim().to_owned();
    if language.is_empty() {
        return highlights;
    }
    let code: Vec<(usize, String)> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| match item {
            ContentItem::CodeLine { range, .. } => Some((index, expand_tabs(model.document.slice(*range)))),
            _ => None,
        })
        .collect();
    if code.is_empty() {
        return highlights;
    }
    app.ensure_highlighter();
    let Some(highlighter) = app.get_highlighter() else { return highlights };
    let content = code.iter().map(|(_, line)| line.as_str()).collect::<Vec<_>>().join("\n");
    let block = highlighter.highlight_block(&content, &language);
    for ((index, _), spans) in code.iter().zip(block) {
        highlights.insert(*index, spans);
    }
    highlights
}

/// Draw one item of a rendered block with the note view's renderer for its kind (never as the selected
/// item: in live mode the cursor is always in source text).
#[allow(clippy::too_many_arguments)]
fn draw_item(f: &mut Frame, app: &mut App, theme: &Theme, model: &BlockModel, index: usize, start: usize, placement: (Rect, Rect, u16), highlight: Option<Vec<Span<'static>>>) {
    // Where the item goes, the viewport it is clipped to, and how many of its rows are scrolled off above.
    let (rect, viewport, skipped) = placement;
    let document = &model.document;
    let items = &model.parsed.items;
    let key = LIVE_IMAGE_KEY_BASE.saturating_add(start.saturating_mul(1024)).saturating_add(index);
    let context = RenderContext::new(theme, rect, false, 0, false).with_quote_indent(app.state.config.content.effective_blockquote_indent());
    // Same selection numbering as the note view (`App::item_inline_image_selections_at`).
    let inline_images = |model: &BlockModel| -> Vec<(String, usize)> {
        let Some(range) = model.parsed.link_ranges.get(index) else { return Vec::new() };
        let links = model.parsed.links.get(range.start as usize..range.start as usize + range.len as usize).unwrap_or(&[]);
        let task_offset = usize::from(matches!(items[index], ContentItem::TaskItem { .. }) && !links.is_empty());
        links
            .iter()
            .enumerate()
            .filter_map(|(link_index, link)| match link {
                LinkInfo::Image { path, .. } => Some((path.clone(), link_index + task_offset)),
                _ => None,
            })
            .collect()
    };
    let thumbnails = |f: &mut Frame, app: &mut App, images: Vec<(String, usize)>| {
        if !images.is_empty() {
            let heights = (model.text_heights[index], app.state.config.effective_inline_image_height());
            draw_inline_thumbnails(f, app, InlineThumbnails { item_index: key, images: &images, selected: None, record_hits: false }, rect, viewport, heights);
        }
    };
    match &items[index] {
        ContentItem::TextLine { range, callout, .. } => {
            let validator = |target: &str| app.wiki_link_exists(target);
            let big = if app.big_headings_active() && model.inline_math[index].is_empty() && model.parsed.link_ranges.get(index).is_none_or(|range| range.image_count == 0) { BigMode::On { skipped, item_rows: model.heights[index] } } else { BigMode::Off };
            let _ = render_content_line(f, document.slice(*range), context.with_big(big), Some(validator), None, &model.inline_math[index], *callout);
            thumbnails(f, app, inline_images(model));
        }
        ContentItem::TaskItem { text, checked, indent, .. } => {
            let validator = |target: &str| app.wiki_link_exists(target);
            let task = TaskItemRenderState { checked: *checked, indent: *indent as usize, has_next_sibling: super::layout::task_has_next_sibling(items, index, *indent) };
            let _ = render_task_item(f, document.slice(*text), task, context, Some(validator), &model.inline_math[index]);
            thumbnails(f, app, inline_images(model));
        }
        ContentItem::Callout { range, .. } => render_callout_header(f, document.slice(*range), false, context),
        ContentItem::MathBlock { range, marker, indent, .. } => {
            let latex = document.slice(*range).trim();
            let state = model.math[index].clone().unwrap_or(MathBlockRenderState::Unsupported { height: 3 });
            render_math_block(f, app, MathBlockView { item_index: key, latex, state: &state, viewport, is_cursor: false, marker: document.slice(*marker), indent: *indent }, rect);
        }
        ContentItem::Image { path, .. } => {
            let skip_images = app.state.dialog != DialogState::None;
            if !skip_images {
                render_inline_image_with_cursor(f, app, key, document.slice(*path), rect, viewport, (false, false));
            }
        }
        ContentItem::Diagram { range, .. } => {
            let state = model.diagrams[index].clone().unwrap_or(DiagramBlockState::Unsupported);
            render_diagram_block(f, app, DiagramBlockView { item_index: key, source: document.slice(*range), state: &state, viewport, is_cursor: false, is_hovered: false }, rect);
        }
        ContentItem::CodeLine { range, .. } => render_code_line(f, theme, document.slice(*range), highlight, rect, false),
        ContentItem::CodeFence { language, .. } => render_code_fence(f, theme, document.slice(*language), rect, false),
        ContentItem::TableRow { cells, is_separator, is_header, table, .. } => {
            if let Some(metadata) = model.parsed.tables.get(*table as usize) {
                render_table_row(f, document, cells, (*is_separator, *is_header), &metadata.column_widths, &metadata.alignments, context);
            }
        }
        ContentItem::Details { summary, content_lines, .. } => render_details(f, document, *summary, content_lines, true, context),
        ContentItem::FrontmatterDelimiter { .. } => render_frontmatter_delimiter(f, theme, rect, false),
        ContentItem::FrontmatterLine { key, value, .. } => render_frontmatter_line(f, theme, document.slice(*key), document.slice(*value), rect, false),
        ContentItem::TagBadges => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks(text: &str) -> Vec<(usize, usize, Heal)> {
        let lines: Vec<&str> = text.lines().collect();
        segment_blocks(&lines).into_iter().map(|block| (block.start, block.end, block.heal)).collect()
    }

    #[test]
    fn closed_constructs_are_one_block_and_other_lines_are_their_own() {
        let text = "# Title\npara\n```rust\nfn a() {}\n```\n| a | b |\n|---|---|\n| 1 | 2 |\n$$\nx\n$$\n> [!note] Hi\n> body\nend";
        assert_eq!(blocks(text), vec![(0, 1, Heal::None), (1, 2, Heal::None), (2, 5, Heal::None), (5, 8, Heal::None), (8, 11, Heal::None), (11, 13, Heal::None), (13, 14, Heal::None)]);
    }

    #[test]
    fn unclosed_openers_stop_at_the_next_blank_line_and_are_healed() {
        let text = "intro\n```rust\nfn a()\n\n## Later\n$$\n\\frac{1}{2\n\ntail";
        assert_eq!(blocks(text), vec![(0, 1, Heal::None), (1, 3, Heal::Fence), (3, 4, Heal::None), (4, 5, Heal::None), (5, 7, Heal::Math(DisplayMathDelimiter::Dollar)), (7, 8, Heal::None), (8, 9, Heal::None)]);
        assert_eq!(preview_text(&["```rust", "fn a()"], Heal::Fence), "```rust\nfn a()\n```");
        assert_eq!(preview_text(&["$$", "\\frac{1}{2"], Heal::Math(DisplayMathDelimiter::Dollar)), "$$\n\\frac{1}{2\n}$$");
    }

    #[test]
    fn hovering_a_rendered_row_selects_the_whole_item_it_belongs_to() {
        // Items of 1, 3 and 2 rows drawn from screen row 10, nothing scrolled off.
        let heights = [1, 3, 2];
        assert_eq!(hovered_item_rows(&heights, 0, (10, 6), 10), Some((10, 11)));
        assert_eq!(hovered_item_rows(&heights, 0, (10, 6), 12), Some((11, 14)), "any row of a wrapped item");
        assert_eq!(hovered_item_rows(&heights, 0, (10, 6), 15), Some((14, 16)));
        assert_eq!(hovered_item_rows(&heights, 0, (10, 6), 16), None, "below the block");
        assert_eq!(hovered_item_rows(&heights, 0, (10, 6), 9), None, "above the block");
        // The first two rows are scrolled off: the 3-row item shows only its last row, at the pane top.
        assert_eq!(hovered_item_rows(&heights, 2, (10, 4), 10), Some((9, 12)));
    }

    #[test]
    fn frontmatter_is_one_block() {
        assert_eq!(segment_blocks(&["---", "tags: [a]", "---", "body"]), vec![LiveBlock { start: 0, end: 3, heal: Heal::None, frontmatter: true }, LiveBlock { start: 3, end: 4, heal: Heal::None, frontmatter: false }]);
    }
}
