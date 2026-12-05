use super::*;
use crate::ui::row_viewport::{self, CursorRows, FnGeometry, RowViewport};

pub fn render_content(f: &mut Frame, app: &mut App, area: Rect) {
    app.begin_image_frame();
    let mut code_block_highlights = std::collections::HashMap::new();
    let is_focused = app.state.focus == Focus::Content && app.editor.mode == Mode::Normal;
    let skip_images = app.state.dialog != DialogState::None || app.state.show_welcome || app.state.show_changelog;
    let theme_snapshot = app.state.theme.clone();
    let theme = &theme_snapshot;
    let accent = if app.editor.floating_cursor_mode { theme.warning } else { theme.primary };
    let floating_indicator = if app.editor.floating_cursor_mode { " [FLOAT] " } else { "" };
    let title = app.current_note().map(|n| format!(" {}{} ", n.title, floating_indicator)).unwrap_or_else(|| format!(" Content{} ", floating_indicator));

    const ZEN_MAX_WIDTH: u16 = 95;
    let inner_area = if app.state.zen_mode {
        let content_width = area.width.min(ZEN_MAX_WIDTH);
        let x_offset = (area.width.saturating_sub(content_width)) / 2;
        if app.editor.floating_cursor_mode {
            let status_area = Rect { x: area.x + x_offset, y: area.y, width: content_width, height: 1 };
            render_zen_content_status_line(f, theme, status_area);
        }
        let y_offset = if app.editor.floating_cursor_mode { 2 } else { 1 };
        Rect { x: area.x + x_offset, y: area.y + y_offset, width: content_width, height: area.height.saturating_sub(y_offset) }
    } else {
        let frame = PanelFrame { style: app.state.config.style, theme, title, focused: is_focused || app.editor.floating_cursor_mode, accent, surface: panel_surface(&app.state.config, theme, SurfaceKind::Content) };
        render_panel(f, &frame, area)
    };
    app.editor.editor_area = if app.state.zen_mode { inner_area } else { area };
    app.state.inline_image_rects.clear();
    // Selected text is painted in the selection colour, which is also the cursor row's: the cursor row's
    // highlight (and marker) steps aside while text is selected.
    let text_selected = app.content_has_selection();
    if app.document.content_items.is_empty() {
        app.finish_image_frame();
        return;
    }
    let mut cursor = app.document.content_cursor;
    let available_width = inner_area.width.saturating_sub(4) as usize;
    let max_item_height = inner_area.height.max(1);
    let standalone_image_height = app.state.config.effective_image_height();
    let inline_image_height = app.state.config.effective_inline_image_height();
    let (math_blocks, inline_math) = prepare_math(app, Size::new(inner_area.width, inner_area.height), !skip_images);
    let diagram_blocks = prepare_diagrams(app, Size::new(inner_area.width, inner_area.height), !skip_images);
    let document = app.document.active_document.as_ref().expect("normal-mode content requires a document snapshot");
    let document_tables = &app.document.document_tables;
    let document_link_ranges = &app.document.document_link_ranges;
    let mut scratch = std::mem::take(&mut app.document.content_render_scratch);
    let big_headings = app.state.big_text_supported && app.state.config.general.big_headings;
    let quote_indent = app.state.config.content.effective_blockquote_indent();
    let metrics = ItemMetrics { theme, width: inner_area.width, max_item_height, image_height: standalone_image_height, inline_image_height, document, tables: document_tables, link_ranges: document_link_ranges, big_headings, quote_indent };
    if scratch.height_generation != app.document.document_generation || scratch.height_width != available_width || scratch.height_big != big_headings || scratch.height_quote_indent != quote_indent || scratch.item_text_heights.len() != app.document.content_items.len() {
        let reusable: std::collections::HashMap<u64, u16> = if scratch.height_width == available_width && scratch.height_big == big_headings && scratch.height_quote_indent == quote_indent { scratch.item_height_keys.iter().zip(&scratch.item_text_heights).filter_map(|(key, height)| key.map(|key| (key, *height))).collect() } else { std::collections::HashMap::new() };
        scratch.item_height_keys.clear();
        scratch.item_height_keys.extend(app.document.content_items.iter().map(|item| item_height_key(document, item)));
        scratch.item_text_heights.clear();
        scratch.item_text_heights.extend(app.document.content_items.iter().zip(&scratch.item_height_keys).enumerate().map(|(idx, (item, key))| key.and_then(|key| reusable.get(&key).copied()).unwrap_or_else(|| metrics.text_height(idx, item, &inline_math[idx]))));
        scratch.height_generation = app.document.document_generation;
        scratch.height_width = available_width;
        scratch.height_big = big_headings;
        scratch.height_quote_indent = quote_indent;
    }
    let item_text_heights = &scratch.item_text_heights;
    let details_states = &app.document.details_open_states;
    let get_item_height = |idx: usize, item: &ContentItem| -> u16 {
        let extras = ItemExtras {
            math: math_blocks.get(idx).and_then(Option::as_ref),
            diagram: diagram_blocks.get(idx).and_then(Option::as_ref),
            highlight: code_block_highlights.get(&idx),
            details_open: matches!(item, ContentItem::Details { source_line, .. } if details_states.get(&(*source_line as usize)).copied().unwrap_or(false)),
        };
        metrics.item_height(idx, item, item_text_heights.get(idx).copied().unwrap_or(0), extras)
    };
    let item_count = app.document.content_items.len();
    let view_h = inner_area.height as usize;
    let any_fold = app.document.callout_fold_states.values().any(|folded| *folded) || app.document.heading_fold_states.values().any(|folded| *folded);
    let shown: Option<Vec<bool>> = any_fold.then(|| (0..item_count).map(|i| app.is_content_item_visible(i)).collect());
    let is_shown = |i: usize| shown.as_ref().map_or(true, |shown| shown[i]);
    // Height of an item in screen rows; folded-away items take none.
    let item_h = |i: usize| -> usize {
        if is_shown(i) {
            get_item_height(i, &app.document.content_items[i]) as usize
        } else {
            0
        }
    };
    // Row geometry of the note for the shared viewport code. The scrollbar counts code, table and diagram rows
    // as one row each (cheap estimates) so it never has to measure them.
    let bar_h = |i: usize| -> usize {
        match &app.document.content_items[i] {
            _ if !is_shown(i) => 0,
            ContentItem::CodeLine { .. } | ContentItem::TableRow { .. } | ContentItem::Diagram { .. } => 1,
            item => get_item_height(i, item) as usize,
        }
    };
    let geometry = FnGeometry { count: item_count, height: &item_h, bar_height: &bar_h };
    let mut top_clip = 0u16;
    let scroll_offset = if app.editor.floating_cursor_mode || app.document.content_viewport_pinned {
        // The viewport top is (item, rows of it clipped off); the cursor is a whole item that must be seen whole.
        let stored_rows = if app.document.content_scroll_rows.0 == app.document.content_scroll_offset { app.document.content_scroll_rows.1 as usize } else { 0 };
        let mut viewport = row_viewport::settle(&geometry, RowViewport { top: app.document.content_scroll_offset.saturating_sub(1).min(item_count - 1), clip: stored_rows });
        if let Some(delta) = app.document.content_wheel.take() {
            // The wheel moved the viewport: keep it, and bring the cursor inside it instead.
            viewport = row_viewport::apply_wheel(&geometry, viewport, delta, view_h);
            cursor = row_viewport::pull_cursor_into_view(&geometry, viewport, (cursor, 0), view_h, true, 0).0;
            app.document.content_cursor = cursor;
        } else {
            // A cursor left clipped at the top by the wheel or a click stays put until it moves.
            let anchored = app.document.content_cursor_anchor == Some(cursor);
            let first_row = if anchored && cursor == viewport.top { viewport.clip } else { 0 };
            viewport = row_viewport::follow_cursor(&geometry, viewport, CursorRows { unit: cursor, first_row, last_row: item_h(cursor).saturating_sub(1) }, view_h, 0);
        }
        app.document.content_scroll_offset = viewport.top + 1;
        top_clip = viewport.clip as u16;
        viewport.top
    } else {
        let mut first_page_height = 0usize;
        let mut first_page_last_idx = 0;
        for i in 0..item_count {
            if !is_shown(i) {
                continue;
            }
            let h = item_h(i);
            if first_page_height + h > view_h {
                break;
            }
            first_page_height += h;
            first_page_last_idx = i;
        }
        if cursor <= first_page_last_idx {
            app.document.content_scroll_offset = 1;
            0
        } else {
            let mut height_from_cursor = 0usize;
            let mut first_visible_idx = cursor;
            for i in (0..=cursor).rev() {
                if !is_shown(i) {
                    continue;
                }
                let h = item_h(i);
                if height_from_cursor + h > view_h {
                    break;
                }
                height_from_cursor += h;
                first_visible_idx = i;
            }
            app.document.content_scroll_offset = first_visible_idx + 1;
            first_visible_idx
        }
    };
    app.document.content_scroll_rows = (app.document.content_scroll_offset, top_clip);
    app.document.content_cursor_anchor = Some(cursor);
    scratch.constraints.clear();
    scratch.visible_indices.clear();
    let mut total_height = 0u16;
    // Rows of the first rendered item scrolled off the top, and that item's full height.
    let mut clip = 0u16;
    let mut top_full_height = 0u16;
    // Full height of every item in `visible_indices` (before any clipping).
    let mut full_heights: Vec<u16> = Vec::new();
    for (i, item) in app.document.content_items.iter().enumerate().skip(scroll_offset) {
        if !is_shown(i) {
            continue;
        }
        if total_height >= inner_area.height {
            break;
        }
        let mut item_height = get_item_height(i, item);
        full_heights.push(item_height);
        if scratch.visible_indices.is_empty() && i == scroll_offset && top_clip > 0 && top_clip < item_height {
            clip = top_clip;
            top_full_height = item_height;
            item_height -= clip;
        }
        let visible_height = visible_item_height(total_height, inner_area.height, item_height);
        scratch.constraints.push(Constraint::Length(visible_height));
        scratch.visible_indices.push(i);
        total_height = total_height.saturating_add(visible_height);
    }
    app.state.content_top_clip = clip;
    if scratch.constraints.is_empty() {
        app.state.content_area = inner_area;
        app.state.content_item_rects.clear();
        app.document.content_render_scratch = scratch;
        app.finish_image_frame();
        return;
    }
    let chunks = Layout::default().direction(Direction::Vertical).constraints(scratch.constraints.clone()).split(inner_area);
    let visible_indices = &scratch.visible_indices;
    if !app.state.zen_mode {
        row_viewport::render_scrollbar(f, theme, area, inner_area, &geometry, RowViewport { top: scroll_offset, clip: clip as usize }, view_h);
    }
    code_block_highlights = visible_code_block_highlights(app, visible_indices);
    app.state.content_area = inner_area;
    app.state.content_item_rects.clear();
    for (chunk_idx, &item_idx) in visible_indices.iter().enumerate() {
        if chunk_idx < chunks.len() {
            app.state.content_item_rects.push((item_idx, chunks[chunk_idx]));
        }
    }
    // A selection being dragged follows the pointer through the geometry of this very frame, so a note that
    // scrolled under a held pointer keeps extending it.
    app.follow_content_pointer();
    for (chunk_idx, &item_idx) in visible_indices.iter().enumerate() {
        if chunk_idx >= chunks.len() {
            break;
        }
        let is_cursor_line = item_idx == cursor && is_focused && !text_selected;
        // A partly scrolled-off top item is rendered at full height offscreen, then its visible rows are copied.
        let offscreen = chunk_idx == 0 && clip > 0;
        let (item_rect, viewport) = if offscreen {
            let rect = Rect { x: inner_area.x, y: 0, width: chunks[0].width, height: top_full_height.min(clip.saturating_add(inner_area.height)) };
            (rect, rect)
        } else {
            (chunks[chunk_idx], inner_area)
        };
        let mut frame_buffer = None;
        let inline_rects_before = app.state.inline_image_rects.len();
        if offscreen {
            let mut buffer = ratatui::buffer::Buffer::empty(item_rect);
            for x in item_rect.left()..item_rect.right() {
                if let Some(template) = f.buffer_mut().cell((x, inner_area.y)).cloned() {
                    for y in item_rect.top()..item_rect.bottom() {
                        buffer[(x, y)] = template.clone();
                    }
                }
            }
            std::mem::swap(f.buffer_mut(), &mut buffer);
            frame_buffer = Some(buffer);
            app.images.clip_deferred = Some(Vec::new());
        }
        let is_hovered = app.state.mouse_hover_item == Some(item_idx);
        match &app.document.content_items[item_idx] {
            ContentItem::TextLine { range, callout, .. } => {
                let line = app.document_slice(*range);
                let has_text_link = app.item_all_links_at(item_idx).iter().any(|link| !matches!(link, LinkInfo::Image { .. }));
                let selected_is_image = is_cursor_line && matches!(app.current_selected_link(), Some(LinkInfo::Image { .. }));
                let hovered_image = app.state.mouse_hover_inline_image.map(|(hovered_item, _)| hovered_item == item_idx).unwrap_or(false);
                let has_link = (is_cursor_line || is_hovered) && has_text_link && !selected_is_image && !hovered_image;
                let selected_link = if is_cursor_line { app.document.selected_link_index } else { 0 };
                let wiki_validator = |target: &str| app.wiki_link_exists(target);
                let fold_state = if app.is_heading_at(item_idx) { Some(app.is_heading_folded(item_idx)) } else { None };
                let big = if big_headings && inline_math[item_idx].is_empty() && app.inline_image_count_at(item_idx) == 0 { BigMode::On { skipped: if offscreen { clip } else { 0 }, item_rows: full_heights[chunk_idx] } } else { BigMode::Off };
                let context = RenderContext::new(&app.state.theme, item_rect, is_cursor_line, selected_link, has_link).with_big(big).with_quote_indent(quote_indent);
                let placements = render_content_line(f, line, context, Some(wiki_validator), fold_state, &inline_math[item_idx], *callout);
                render_inline_math(f, app, item_idx, &inline_math[item_idx], &placements, viewport);
                if !skip_images && app.inline_image_count_at(item_idx) > 0 {
                    let text_height = item_text_heights[item_idx];
                    render_inline_thumbnails(f, app, item_idx, item_rect, viewport, (text_height, inline_image_height), is_cursor_line);
                }
            }
            ContentItem::Callout { range, .. } => {
                let context = RenderContext::new(&app.state.theme, item_rect, is_cursor_line, 0, false).with_quote_indent(quote_indent);
                render_callout_header(f, app.document_slice(*range), app.is_callout_folded(item_idx), context);
            }
            ContentItem::MathBlock { range, marker, indent, .. } => {
                let latex = app.document_slice(*range).trim().to_string();
                let marker = app.document_slice(*marker).to_string();
                let state = math_blocks.get(item_idx).and_then(Option::as_ref).cloned().unwrap_or(MathBlockRenderState::Unsupported { height: 3 });
                render_math_block(f, app, MathBlockView { item_index: item_idx, latex: &latex, state: &state, viewport: viewport, is_cursor: is_cursor_line, marker: &marker, indent: *indent }, item_rect);
            }
            ContentItem::Image { path, .. } => {
                if !skip_images {
                    let path = app.document_slice(*path).to_owned();
                    render_inline_image_with_cursor(f, app, item_idx, &path, item_rect, viewport, (is_cursor_line, is_hovered));
                }
            }
            ContentItem::Diagram { range, .. } => {
                let source = app.document_slice(*range).to_string();
                let state = diagram_blocks.get(item_idx).and_then(Option::as_ref).cloned().unwrap_or(DiagramBlockState::Pending);
                render_diagram_block(f, app, DiagramBlockView { item_index: item_idx, source: &source, state: &state, viewport: viewport, is_cursor: is_cursor_line, is_hovered }, item_rect);
            }
            ContentItem::CodeLine { range, .. } => {
                let highlighted_spans = code_block_highlights.get(&item_idx).cloned();
                render_code_line(f, &app.state.theme, app.document_slice(*range), highlighted_spans, item_rect, is_cursor_line);
            }
            ContentItem::CodeFence { language, .. } => {
                render_code_fence(f, &app.state.theme, app.document_slice(*language), item_rect, is_cursor_line);
            }
            ContentItem::TaskItem { text, checked, indent, .. } => {
                let text = app.document_slice(*text);
                let selected_link = if is_cursor_line { app.document.selected_link_index } else { 0 };
                let has_links = !app.item_all_links_at(item_idx).is_empty();
                let has_next_sibling = task_has_next_sibling(&app.document.content_items, item_idx, *indent);
                let wiki_validator = |target: &str| app.wiki_link_exists(target);
                let context = RenderContext::new(&app.state.theme, item_rect, is_cursor_line, selected_link, has_links);
                let task = TaskItemRenderState { checked: *checked, indent: *indent as usize, has_next_sibling };
                let placements = render_task_item(f, text, task, context, Some(wiki_validator), &inline_math[item_idx]);
                render_inline_math(f, app, item_idx, &inline_math[item_idx], &placements, viewport);
                if !skip_images && app.inline_image_count_at(item_idx) > 0 {
                    let text_height = item_text_heights[item_idx];
                    render_inline_thumbnails(f, app, item_idx, item_rect, viewport, (text_height, inline_image_height), is_cursor_line);
                }
            }
            ContentItem::TableRow { cells, is_separator, is_header, table, .. } => {
                let has_link = !*is_separator && (is_cursor_line || is_hovered) && !app.item_all_links_at(item_idx).is_empty();
                let context = RenderContext::new(&app.state.theme, item_rect, is_cursor_line, 0, has_link);
                if let (Some(document), Some(metadata)) = (app.document(), app.table_metadata(*table)) {
                    render_table_row(f, document, cells, (*is_separator, *is_header), &metadata.column_widths, &metadata.alignments, context);
                }
            }
            ContentItem::Details { summary, content_lines, source_line } => {
                let is_open = app.document.details_open_states.get(&(*source_line as usize)).copied().unwrap_or(false);
                if let Some(document) = app.document() {
                    let context = RenderContext::new(&app.state.theme, item_rect, is_cursor_line, 0, false);
                    render_details(f, document, *summary, content_lines, is_open, context);
                }
            }
            ContentItem::FrontmatterDelimiter { .. } => {
                render_frontmatter_delimiter(f, &app.state.theme, item_rect, is_cursor_line);
            }
            ContentItem::FrontmatterLine { key, value, .. } => {
                render_frontmatter_line(f, &app.state.theme, app.document_slice(*key), app.document_slice(*value), item_rect, is_cursor_line);
            }
            ContentItem::TagBadges => {
                if let Some(frontmatter) = app.current_note().and_then(|note| note.frontmatter.as_ref()) {
                    render_tag_badges_inline(f, &app.state.theme, &frontmatter.tags, frontmatter.date.as_deref(), item_rect, is_cursor_line);
                }
            }
        }
        if let Some(mut real) = frame_buffer.take() {
            std::mem::swap(f.buffer_mut(), &mut real);
            let offscreen_buffer = real;
            let visible_rows = chunks[0].height;
            for row in 0..visible_rows {
                for x in item_rect.left()..item_rect.right() {
                    if let (Some(from), Some(to)) = (offscreen_buffer.cell((x, clip + row)), f.buffer_mut().cell_mut((x, inner_area.y + row))) {
                        *to = from.clone();
                    }
                }
            }
            // Protocol images cannot be copied cell by cell: redraw them shifted up by the clip.
            let deferred = app.images.clip_deferred.take().unwrap_or_default();
            for (key, placement) in deferred {
                if let Some(state) = app.images.image_states.get(&key) {
                    let target = Rect { x: placement.x, y: inner_area.y, width: placement.width, height: visible_rows };
                    f.render_widget(SlicedImage::new(&state.image, SignedPosition::from((0, placement.y as i16 - clip as i16))), target);
                }
            }
            // Hit rects recorded in offscreen coordinates move to the screen and lose their clipped part.
            let mut index = inline_rects_before;
            while index < app.state.inline_image_rects.len() {
                let rect = app.state.inline_image_rects[index].rect;
                let top = rect.top().max(clip);
                let bottom = rect.bottom().min(clip + visible_rows);
                if top >= bottom {
                    app.state.inline_image_rects.remove(index);
                } else {
                    app.state.inline_image_rects[index].rect = Rect { x: rect.x, y: inner_area.y + top - clip, width: rect.width, height: bottom - top };
                    index += 1;
                }
            }
        }
    }
    paint_content_selection(f, app, visible_indices, &chunks, clip);
    if app.search.buffer_search.active && !app.search.buffer_search.matches.is_empty() {
        apply_content_search_highlights(f, app, visible_indices, &chunks, clip);
    }
    app.document.content_render_scratch = scratch;
    app.finish_image_frame();
}

fn item_height_key(document: &DocumentSnapshot, item: &ContentItem) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let kind = match item {
        ContentItem::TextLine { .. } => 0u8,
        ContentItem::TaskItem { .. } => 1,
        ContentItem::Callout { .. } => 2,
        _ => return None,
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    kind.hash(&mut hasher);
    document.line(item.source_line()).unwrap_or("").hash(&mut hasher);
    Some(hasher.finish())
}

pub(super) fn task_has_next_sibling(items: &[ContentItem], item_index: usize, indent: u16) -> bool {
    for item in items.iter().skip(item_index + 1) {
        let ContentItem::TaskItem { indent: next_indent, .. } = item else {
            return false;
        };
        if *next_indent < indent {
            return false;
        }
        if *next_indent == indent {
            return true;
        }
    }
    false
}
fn visible_code_block_highlights(app: &mut App, visible_indices: &[usize]) -> std::collections::HashMap<usize, Vec<Span<'static>>> {
    let mut blocks = Vec::new();
    let mut block_start: Option<(usize, DocumentRange)> = None;
    for (index, item) in app.document.content_items.iter().enumerate() {
        if let ContentItem::CodeFence { language, .. } = item {
            if let Some((start, language_range)) = block_start.take() {
                let intersects_viewport = visible_indices.iter().any(|visible| *visible >= start && *visible <= index);
                if intersects_viewport {
                    let language = app.document_slice(language_range);
                    if !language.is_empty() {
                        blocks.push((start, index, language.to_owned()));
                    }
                }
            } else {
                block_start = Some((index, *language));
            }
        }
    }
    if blocks.is_empty() {
        return std::collections::HashMap::new();
    }
    app.ensure_highlighter();
    let Some(highlighter) = app.get_highlighter() else {
        return std::collections::HashMap::new();
    };
    let mut highlights = std::collections::HashMap::new();
    for (start, end, language) in blocks {
        let lines: Vec<(usize, String)> = ((start + 1)..end)
            .filter_map(|index| match app.document.content_items.get(index) {
                Some(ContentItem::CodeLine { range, .. }) => Some((index, expand_tabs(app.document_slice(*range)))),
                _ => None,
            })
            .collect();
        if lines.is_empty() {
            continue;
        }
        let mut content = String::new();
        for (line_index, (_, line)) in lines.iter().enumerate() {
            if line_index > 0 {
                content.push('\n');
            }
            content.push_str(line);
        }
        let block = highlighter.highlight_block(&content, &language);
        for (line_index, (item_index, _)) in lines.iter().enumerate() {
            if let Some(spans) = block.get(line_index) {
                highlights.insert(*item_index, spans.clone());
            }
        }
    }
    highlights
}
