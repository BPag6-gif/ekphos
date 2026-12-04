use super::*;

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
    let calc_wrapped_height = |text: &str, prefix_len: usize| -> u16 {
        if text.is_empty() || available_width == 0 {
            return 1;
        }
        let content_width = available_width.saturating_sub(prefix_len);
        if content_width == 0 {
            return 1;
        }
        let mut lines = 1u16;
        let mut current_line_width = 0usize;
        for word in text.split_whitespace() {
            let word_width = cell_visible_width(word);
            if current_line_width == 0 {
                if word_width > content_width {
                    lines += ((word_width - 1) / content_width) as u16;
                }
                current_line_width = word_width;
            } else if current_line_width + 1 + word_width <= content_width {
                current_line_width += 1 + word_width;
            } else {
                lines += 1;
                if word_width > content_width {
                    lines += ((word_width - 1) / content_width) as u16;
                }
                current_line_width = word_width.min(content_width);
            }
        }
        lines.min(max_item_height)
    };
    let calc_inline_math_height = |spans: Vec<Span<'_>>, states: &[InlineMathRenderState]| -> u16 {
        let wrapped = wrap_line_for_cursor(spans, (inner_area.width as usize).saturating_sub(1), theme);
        inline_math_visual_height(&wrapped, states).min(max_item_height)
    };
    if scratch.height_generation != app.document.document_generation || scratch.height_width != available_width || scratch.item_text_heights.len() != app.document.content_items.len() {
        let reusable: std::collections::HashMap<u64, u16> = if scratch.height_width == available_width { scratch.item_height_keys.iter().zip(&scratch.item_text_heights).filter_map(|(key, height)| key.map(|key| (key, *height))).collect() } else { std::collections::HashMap::new() };
        let measure = |idx: usize, item: &ContentItem| -> u16 {
            match item {
                ContentItem::TextLine { range, .. } => {
                    let line = normalize_whitespace(document.slice(*range));
                    let (prose_source, prefix_len) = unordered_list_parts(&line).map_or((line.as_str(), 4), |(indent, body)| (body, 4 + indent.len()));
                    if !inline_math[idx].is_empty() {
                        let mut spans = vec![Span::raw("  ")];
                        if let Some((indent, body)) = unordered_list_parts(&line) {
                            if !indent.is_empty() {
                                spans.push(Span::raw(indent.to_string()));
                            }
                            spans.push(Span::raw("• "));
                            spans.extend(parse_inline_formatting_with_math::<fn(&str) -> bool>(body, theme, None, None, &inline_math[idx]));
                        } else if let Some(body) = line.strip_prefix("> ") {
                            spans.push(Span::raw("┃ "));
                            spans.extend(parse_inline_formatting_with_math::<fn(&str) -> bool>(body, theme, None, None, &inline_math[idx]));
                        } else {
                            spans.extend(parse_inline_formatting_with_math::<fn(&str) -> bool>(&line, theme, None, None, &inline_math[idx]));
                        }
                        return calc_inline_math_height(spans, &inline_math[idx]);
                    }
                    if app.inline_image_count_at(idx) == 0 {
                        calc_wrapped_height(&inline_math_layout_source(prose_source, &inline_math[idx]), prefix_len)
                    } else {
                        let prose_source = prose_source.strip_prefix("> ").unwrap_or(prose_source);
                        let prose = inline_prose_text_with_math(prose_source, theme, &inline_math[idx]);
                        if prose.is_empty() {
                            0
                        } else {
                            calc_wrapped_height(&prose, prefix_len)
                        }
                    }
                }
                ContentItem::TaskItem { text, indent, .. } => {
                    let text = document.slice(*text);
                    if !inline_math[idx].is_empty() {
                        let expanded = expand_tabs(text);
                        let mut spans = vec![Span::raw("  ")];
                        if *indent > 0 {
                            spans.push(Span::raw(task_tree_prefix(*indent as usize, false)));
                        }
                        spans.extend([Span::raw("["), Span::raw(" "), Span::raw("]"), Span::raw(" ")]);
                        spans.extend(parse_inline_formatting_with_math::<fn(&str) -> bool>(&expanded, theme, None, None, &inline_math[idx]));
                        return calc_inline_math_height(spans, &inline_math[idx]);
                    }
                    if app.inline_image_count_at(idx) == 0 {
                        calc_wrapped_height(&inline_math_layout_source(text, &inline_math[idx]), 6 + *indent as usize)
                    } else {
                        let prose = inline_prose_text_with_math(text, theme, &inline_math[idx]);
                        calc_wrapped_height(&prose, 6 + *indent as usize)
                    }
                }
                ContentItem::Callout { range, .. } => callout_header_height(document.slice(*range), inner_area.width, theme).min(max_item_height),
                _ => 0,
            }
        };
        scratch.item_height_keys.clear();
        scratch.item_height_keys.extend(app.document.content_items.iter().map(|item| item_height_key(document, item)));
        scratch.item_text_heights.clear();
        scratch.item_text_heights.extend(app.document.content_items.iter().zip(&scratch.item_height_keys).enumerate().map(|(idx, (item, key))| key.and_then(|key| reusable.get(&key).copied()).unwrap_or_else(|| measure(idx, item))));
        scratch.height_generation = app.document.document_generation;
        scratch.height_width = available_width;
    }
    let item_text_heights = &scratch.item_text_heights;
    let details_states = &app.document.details_open_states;
    let get_item_height = |idx: usize, item: &ContentItem| -> u16 {
        match item {
            ContentItem::TextLine { .. } => {
                let inline_image_count = document_link_ranges.get(idx).map_or(0, |range| range.image_count as usize);
                if inline_image_count == 0 {
                    item_text_heights[idx]
                } else {
                    item_text_heights[idx].saturating_add(inline_thumbnails_height(inline_image_count, inner_area.width, inline_image_height))
                }
            }
            ContentItem::Callout { .. } => item_text_heights[idx],
            ContentItem::MathBlock { .. } => math_blocks.get(idx).and_then(Option::as_ref).map_or(3, MathBlockRenderState::height),
            ContentItem::Image { .. } => standalone_image_height,
            ContentItem::Diagram { range, .. } => diagram_block_height(diagram_blocks.get(idx).and_then(Option::as_ref), document.slice(*range), diagram_card_width(inner_area.width)).min(max_item_height),
            ContentItem::CodeLine { range, .. } => code_line_height(document.slice(*range), code_block_highlights.get(&idx), inner_area.width, theme).min(max_item_height),
            ContentItem::CodeFence { .. } => 1u16,
            ContentItem::TaskItem { .. } => {
                let inline_image_count = document_link_ranges.get(idx).map_or(0, |range| range.image_count as usize);
                if inline_image_count == 0 {
                    item_text_heights[idx]
                } else {
                    item_text_heights[idx].saturating_add(inline_thumbnails_height(inline_image_count, inner_area.width, inline_image_height))
                }
            }
            ContentItem::TableRow { cells, is_separator, table, .. } => {
                if *is_separator {
                    1u16
                } else {
                    let metadata = document_tables.get(*table as usize);
                    let column_widths = metadata.map_or(&[][..], |metadata| metadata.column_widths.as_ref());
                    let n = column_widths.len();
                    let overhead = 3 + 3 * n;
                    let budget = (inner_area.width as usize).saturating_sub(overhead);
                    let natural: Vec<usize> = column_widths.iter().map(|width| *width as usize).collect();
                    let capped = cap_column_widths(&natural, budget);
                    let text_color = theme.content.text;
                    let row_lines = cells
                        .iter()
                        .enumerate()
                        .map(|(i, cell)| {
                            let w = capped.get(i).copied().unwrap_or(0);
                            let expanded = expand_tabs(document.slice(*cell));
                            let mut total: usize = 0;
                            for logical in split_cell_by_br(&expanded) {
                                let spans = parse_inline_formatting::<fn(&str) -> bool>(logical, theme, None, None);
                                total += distribute_spans_across_lines(spans, w, text_color).len();
                            }
                            total.max(1)
                        })
                        .max()
                        .unwrap_or(1)
                        .max(1);
                    (row_lines as u16).min(max_item_height)
                }
            }
            ContentItem::Details { content_lines, source_line, .. } => {
                let is_open = details_states.get(&(*source_line as usize)).copied().unwrap_or(false);
                if is_open {
                    1 + content_lines.len() as u16
                } else {
                    1u16
                }
            }
            ContentItem::FrontmatterLine { .. } => 1u16,
            ContentItem::FrontmatterDelimiter { .. } => 1u16,
            ContentItem::TagBadges => 2u16, // 1 line padding + 1 line for tags
        }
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
    let mut top_clip = 0u16;
    let scroll_offset = if app.editor.floating_cursor_mode || app.document.content_viewport_pinned {
        // The viewport top is (item `base`, `rows` rows of it clipped off); normalise so rows < height(base).
        let settle = |base: &mut usize, rows: &mut usize| {
            while *base + 1 < item_count {
                let h = item_h(*base);
                if *rows < h {
                    break;
                }
                *rows -= h;
                *base += 1;
            }
            *rows = (*rows).min(item_h(*base).saturating_sub(1));
        };
        let mut base = app.document.content_scroll_offset.saturating_sub(1).min(item_count - 1);
        let mut rows = if app.document.content_scroll_rows.0 == app.document.content_scroll_offset { app.document.content_scroll_rows.1 as usize } else { 0 };
        settle(&mut base, &mut rows);
        let wheel = app.document.content_wheel_pending;
        if wheel {
            let delta = std::mem::take(&mut app.document.content_wheel_delta);
            if delta > 0 {
                rows += delta as usize;
                settle(&mut base, &mut rows);
            } else if delta < 0 {
                let mut up = delta.unsigned_abs() as usize;
                loop {
                    if rows >= up {
                        rows -= up;
                        break;
                    }
                    up -= rows;
                    if base == 0 {
                        rows = 0;
                        break;
                    }
                    base -= 1;
                    rows = item_h(base);
                }
                settle(&mut base, &mut rows);
            }
            // Never scroll past the last row of the document: the last page starts here.
            let mut last_page = (0usize, 0usize);
            let mut tail = 0usize;
            for i in (0..item_count).rev() {
                let h = item_h(i);
                if h == 0 {
                    continue;
                }
                if tail + h >= view_h {
                    last_page = (i, tail + h - view_h);
                    break;
                }
                tail += h;
                last_page = (i, 0);
            }
            if (base, rows) > last_page {
                (base, rows) = last_page;
            }
        }
        // Items fully inside the viewport: `first_full..=last_full` (a clipped top item is not one of them).
        let first_full = if rows > 0 { (base + 1..item_count).find(|&i| is_shown(i)) } else { (base..item_count).find(|&i| is_shown(i)) };
        let last_full = {
            let avail = if rows > 0 { view_h.saturating_sub(item_h(base) - rows) } else { view_h };
            let mut used = 0usize;
            let mut last = first_full.unwrap_or(base);
            for i in first_full.unwrap_or(item_count)..item_count {
                if !is_shown(i) {
                    continue;
                }
                let h = item_h(i);
                if used + h > avail {
                    break;
                }
                used += h;
                last = i;
            }
            last
        };
        if wheel {
            // The wheel moved the viewport: keep it, and bring the cursor inside it instead.
            app.document.content_wheel_pending = false;
            let first_visible = first_full.unwrap_or(base);
            if cursor < first_visible {
                cursor = first_visible;
            } else if cursor > last_full {
                cursor = last_full;
            }
            app.document.content_cursor = cursor;
        } else if cursor < base || (cursor == base && rows > 0 && app.document.content_cursor_anchor != Some(cursor)) {
            base = cursor;
            rows = 0;
        } else if cursor > last_full {
            // Scroll the minimum that shows the cursor item in full, aligned to an item boundary.
            let mut used = 0usize;
            let mut new_base = cursor;
            for i in (0..=cursor).rev() {
                let h = item_h(i);
                if used + h > view_h {
                    break;
                }
                used += h;
                new_base = i;
            }
            base = new_base;
            rows = 0;
        }
        app.document.content_scroll_offset = base + 1;
        top_clip = rows as u16;
        base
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
    for (i, item) in app.document.content_items.iter().enumerate().skip(scroll_offset) {
        if !is_shown(i) {
            continue;
        }
        if total_height >= inner_area.height {
            break;
        }
        let mut item_height = get_item_height(i, item);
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
        // Row-based thumb from cheap height estimates (cached text heights; code, table and diagram rows count 1).
        let estimate = |i: usize, item: &ContentItem| -> usize {
            match item {
                ContentItem::CodeLine { .. } | ContentItem::TableRow { .. } | ContentItem::Diagram { .. } => 1,
                _ => get_item_height(i, item) as usize,
            }
        };
        let mut total = 0usize;
        let mut top = 0usize;
        for (i, item) in app.document.content_items.iter().enumerate() {
            if !is_shown(i) {
                continue;
            }
            let h = estimate(i, item);
            if i < scroll_offset {
                top += h;
            } else if i == scroll_offset {
                top += (clip as usize).min(h);
            }
            total += h;
        }
        let last_visible_item = (0..item_count).rev().find(|&i| is_shown(i));
        if total_height <= inner_area.height && visible_indices.last().copied() == last_visible_item && total_height > 0 && last_visible_item.is_some() {
            // The document's last row is on screen: the thumb sits at the bottom whatever the estimates said.
            top = top.max(total.saturating_sub(view_h));
        }
        crate::ui::scroll::render_vertical_scrollbar(f, theme, area, inner_area, total, top, view_h);
    }
    code_block_highlights = visible_code_block_highlights(app, visible_indices);
    app.state.content_area = inner_area;
    app.state.content_item_rects.clear();
    for (chunk_idx, &item_idx) in visible_indices.iter().enumerate() {
        if chunk_idx < chunks.len() {
            app.state.content_item_rects.push((item_idx, chunks[chunk_idx]));
        }
    }
    for (chunk_idx, &item_idx) in visible_indices.iter().enumerate() {
        if chunk_idx >= chunks.len() {
            break;
        }
        let is_cursor_line = item_idx == cursor && is_focused;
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
                let context = RenderContext::new(&app.state.theme, item_rect, is_cursor_line, selected_link, has_link);
                let placements = render_content_line(f, line, context, Some(wiki_validator), fold_state, &inline_math[item_idx], *callout);
                render_inline_math(f, app, item_idx, &inline_math[item_idx], &placements, viewport);
                if !skip_images && app.inline_image_count_at(item_idx) > 0 {
                    let text_height = item_text_heights[item_idx];
                    render_inline_thumbnails(f, app, item_idx, item_rect, viewport, (text_height, inline_image_height), is_cursor_line);
                }
            }
            ContentItem::Callout { range, .. } => {
                let context = RenderContext::new(&app.state.theme, item_rect, is_cursor_line, 0, false);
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
                    render_inline_image_with_cursor(f, app, item_idx, *path, item_rect, viewport, (is_cursor_line, is_hovered));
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

fn task_has_next_sibling(items: &[ContentItem], item_index: usize, indent: u16) -> bool {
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
