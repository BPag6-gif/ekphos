use super::*;
use crate::core::markdown::{Callout, CalloutFold, CalloutKind};
use ratatui::style::Color;

/// Number of visual rows a code line occupies once wrapped. Built from the exact
/// same spans and wrap routine as `render_code_line`, so the layout's row budget
/// always matches what gets drawn.
///
/// `calc_wrapped_height` (used for prose) can't stand in here: it collapses
/// internal whitespace runs and assumes a narrower content width, so for code
/// with aligned trailing comments followed by wide (CJK) text it under-counted
/// rows and the renderer clipped the wrapped tail (issue #59).
pub(super) fn code_line_height(line: &str, highlight: Option<&Vec<Span<'static>>>, inner_width: u16, theme: &Theme) -> u16 {
    let mut spans = vec![Span::styled("  ", Style::default()), Span::styled("│ ", Style::default())];
    if let Some(hl) = highlight {
        spans.extend(hl.iter().cloned());
    } else {
        spans.push(Span::styled(expand_tabs(line), Style::default()));
    }
    let available_width = (inner_width as usize).saturating_sub(1);
    (wrap_line_for_cursor(spans, available_width, theme).len() as u16).max(1)
}

pub(super) fn render_content_line<F>(
    f: &mut Frame,
    line: &str,
    context: RenderContext<'_>,
    wiki_link_validator: Option<F>,
    fold_state: Option<bool>, // None = not foldable, Some(true) = folded, Some(false) = expanded
    math_states: &[InlineMathRenderState],
    callout: Option<CalloutKind>,
) -> Vec<InlineMathPlacement>
where
    F: Fn(&str) -> bool,
{
    let RenderContext { theme, mut area, is_cursor, selected_link, has_link, big, quote_indent } = context;
    let line = &normalize_whitespace(line);
    let cursor_indicator = if is_cursor { "▶ " } else { "  " };
    let available_width = (area.width as usize).saturating_sub(1); // 1 char right padding
    let fold_indicator = |is_folded: Option<bool>, color: ratatui::style::Color| -> Span {
        match is_folded {
            Some(true) => Span::styled("▶ ", Style::default().fg(color)),  // Folded
            Some(false) => Span::styled("▼ ", Style::default().fg(color)), // Expanded
            None => Span::styled("  ", Style::default()),                  // Not foldable
        }
    };
    let content_theme = &theme.content;
    if let (BigMode::On { skipped, item_rows }, None, true) = (big, callout, math_states.is_empty()) {
        if let Some(plan) = big_heading::plan(line, area.width, item_rows).filter(|plan| plan.height() == item_rows) {
            if skipped == 0 && area.height >= item_rows {
                let prefix = big_heading_prefix(plan.level, cursor_indicator, fold_state, theme);
                draw_big_heading(f, &plan, prefix, area, is_cursor, theme);
                return Vec::new();
            }
            // Clipped by the viewport: a multicell glyph cannot be half drawn, so show it at normal size in
            // the rows that are still visible.
            area = Rect { y: area.y.saturating_add(skipped), height: area.height.saturating_sub(skipped), ..area };
        }
    }
    let quote_lines = if callout.is_some() || line.starts_with('>') {
        let selected = if is_cursor { Some(selected_link) } else { None };
        QuoteDraw { theme, callout, indent: quote_indent, available_width, selected, validator: wiki_link_validator.as_ref(), math_states }.lines(line, cursor_indicator, has_link.then(|| Span::styled(" Open ↗", Style::default().fg(content_theme.link))))
    } else {
        None
    };
    if let Some(quote_lines) = quote_lines {
        return draw_content_rows(f, quote_lines, math_states, area, (is_cursor, theme));
    }
    let styled_line = if line.starts_with("###### ") {
        Line::from(vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning))].into_iter().chain(annotated_plain(line.trim_start_matches("###### "), Style::default().fg(content_theme.text).add_modifier(Modifier::ITALIC), theme, false)).collect::<Vec<_>>())
    } else if line.starts_with("##### ") {
        Line::from(vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning))].into_iter().chain(annotated_plain(line.trim_start_matches("##### "), Style::default().fg(content_theme.heading4).add_modifier(Modifier::BOLD), theme, false)).collect::<Vec<_>>())
    } else if line.starts_with("#### ") {
        Line::from(
            vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning)), Span::styled("› ", Style::default().fg(content_theme.heading4))]
                .into_iter()
                .chain(annotated_plain(line.trim_start_matches("#### "), Style::default().fg(content_theme.heading4).add_modifier(Modifier::BOLD), theme, false))
                .collect::<Vec<_>>(),
        )
    } else if line.starts_with("### ") {
        Line::from(
            vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning)), fold_indicator(fold_state, content_theme.heading3)]
                .into_iter()
                .chain(annotated_plain(line.trim_start_matches("### "), Style::default().fg(content_theme.heading3).add_modifier(Modifier::BOLD), theme, false))
                .collect::<Vec<_>>(),
        )
    } else if line.starts_with("## ") {
        Line::from(
            vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning)), fold_indicator(fold_state, content_theme.heading2)]
                .into_iter()
                .chain(annotated_plain(line.trim_start_matches("## "), Style::default().fg(content_theme.heading2).add_modifier(Modifier::BOLD), theme, false))
                .collect::<Vec<_>>(),
        )
    } else if line.starts_with("# ") {
        Line::from(
            vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning)), fold_indicator(fold_state, content_theme.heading1)]
                .into_iter()
                .chain(annotated_plain(line.trim_start_matches("# "), Style::default().fg(content_theme.heading1).add_modifier(Modifier::BOLD), theme, true))
                .collect::<Vec<_>>(),
        )
    } else if let Some(divider) = crate::core::divider::parse_divider(line) {
        let hr_width = available_width.saturating_sub(2);
        Line::from(vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning)), Span::styled(divider.kind.symbol().repeat(hr_width), Style::default().fg(divider.color.unwrap_or(theme.border)))])
    } else if let Some((indent, body)) = unordered_list_parts(line) {
        let selected = if is_cursor { Some(selected_link) } else { None };
        let mut spans = vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning))];
        if !indent.is_empty() {
            spans.push(Span::styled(indent.to_string(), Style::default()));
        }
        spans.push(Span::styled("• ", Style::default().fg(content_theme.list_marker)));
        spans.extend(parse_inline_formatting_with_math(body, theme, selected, wiki_link_validator, math_states));
        Line::from(spans)
    } else {
        let selected = if is_cursor { Some(selected_link) } else { None };
        let mut spans = vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning))];
        spans.extend(parse_inline_formatting_with_math(line, theme, selected, wiki_link_validator, math_states));
        Line::from(spans)
    };
    let final_line = if has_link {
        let mut spans = styled_line.spans;
        spans.push(Span::styled(" Open ↗", Style::default().fg(content_theme.link)));
        Line::from(spans)
    } else {
        styled_line
    };
    let wrapped_lines = wrap_line_for_cursor(final_line.spans, available_width, theme);
    draw_content_rows(f, wrapped_lines, math_states, area, (is_cursor, theme))
}

/// Draw the wrapped rows of a text item (making room for inline math) and report where the math goes.
fn draw_content_rows(f: &mut Frame, wrapped_lines: Vec<Line<'_>>, math_states: &[InlineMathRenderState], area: Rect, (is_cursor, theme): (bool, &Theme)) -> Vec<InlineMathPlacement> {
    let (wrapped_lines, placements) = extract_inline_math_placements(wrapped_lines, math_states, area);
    let bg_style = if is_cursor { Style::default().bg(theme.selection) } else { Style::default() };
    for (i, wrapped_line) in wrapped_lines.iter().enumerate() {
        let line_area = Rect { x: area.x, y: area.y.saturating_add(i as u16), width: area.width, height: 1 };
        if line_area.y < area.y + area.height {
            let paragraph = Paragraph::new(wrapped_line.clone()).style(bg_style);
            f.render_widget(paragraph, line_area);
        }
    }
    placements
}

/// Text style of a heading level (shared by the normal and the big renderer's look).
fn heading_text_style(level: u8, theme: &Theme) -> Style {
    let content = &theme.content;
    match level {
        1 => Style::default().fg(content.heading1).add_modifier(Modifier::BOLD),
        2 => Style::default().fg(content.heading2).add_modifier(Modifier::BOLD),
        _ => Style::default().fg(content.heading3).add_modifier(Modifier::BOLD),
    }
}

/// The normal-size markers in front of a big heading: cursor marker, then the fold marker.
fn big_heading_prefix(level: u8, cursor_indicator: &'static str, fold_state: Option<bool>, theme: &Theme) -> Vec<Span<'static>> {
    let content = &theme.content;
    let mut spans = vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning))];
    match level {
        1..=3 => {
            let color = match level {
                1 => content.heading1,
                2 => content.heading2,
                _ => content.heading3,
            };
            spans.push(match fold_state {
                Some(true) => Span::styled("▶ ", Style::default().fg(color)),
                Some(false) => Span::styled("▼ ", Style::default().fg(color)),
                None => Span::styled("  ", Style::default()),
            });
        }
        _ => {}
    }
    spans
}

/// Draw a planned big heading into `area` (which is at least `plan.height()` rows tall): the markers at normal
/// size on the first row, each text line as an OSC 66 block of the tier's rows.
fn draw_big_heading(f: &mut Frame, plan: &big_heading::BigHeadingPlan, prefix: Vec<Span<'static>>, area: Rect, is_cursor: bool, theme: &Theme) {
    let bg_style = if is_cursor { Style::default().bg(theme.selection) } else { Style::default() };
    f.buffer_mut().set_style(Rect { x: area.x, y: area.y, width: area.width, height: plan.height().min(area.height) }, bg_style);
    let text_style = heading_text_style(plan.level, theme).patch(bg_style);
    let text_x = area.x.saturating_add(plan.prefix_cols);
    for (index, text) in plan.lines.iter().enumerate() {
        let y = area.y.saturating_add(index as u16 * plan.tier.rows());
        if index == 0 {
            let marker_area = Rect { x: area.x, y, width: plan.prefix_cols.min(area.width), height: 1 };
            f.render_widget(Paragraph::new(Line::from(prefix.clone())).style(bg_style), marker_area);
        }
        big_heading::draw_line(f.buffer_mut(), text_x, y, text, plan.tier, text_style);
    }
}

pub(super) fn render_code_line(f: &mut Frame, theme: &Theme, line: &str, highlighted_spans: Option<Vec<Span<'static>>>, area: Rect, is_cursor: bool) {
    let cursor_indicator = if is_cursor { "▶ " } else { "  " };
    let expanded_line = expand_tabs(line);
    let available_width = (area.width as usize).saturating_sub(1); // 1 char right padding
    let content_theme = &theme.content;
    let mut spans = vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning)), Span::styled("│ ", Style::default().fg(theme.border))];
    if let Some(hl_spans) = highlighted_spans {
        spans.extend(hl_spans);
    } else {
        spans.push(Span::styled(expanded_line, Style::default().fg(content_theme.code)));
    }
    let wrapped_lines = wrap_line_for_cursor(spans, available_width, theme);
    let bg_style = if is_cursor { Style::default().bg(theme.selection) } else { Style::default().bg(content_theme.code_background) };
    for (i, wrapped_line) in wrapped_lines.iter().enumerate() {
        let line_area = Rect { x: area.x, y: area.y.saturating_add(i as u16), width: area.width, height: 1 };
        if line_area.y < area.y + area.height {
            let paragraph = Paragraph::new(wrapped_line.clone()).style(bg_style);
            f.render_widget(paragraph, line_area);
        }
    }
}

pub(super) fn render_code_fence(f: &mut Frame, theme: &Theme, _lang: &str, area: Rect, is_cursor: bool) {
    let cursor_indicator = if is_cursor { "▶ " } else { "  " };
    let content_theme = &theme.content;
    let styled_line = Line::from(vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning)), Span::styled("───", Style::default().fg(theme.border))]);
    let style = if is_cursor { Style::default().bg(theme.selection) } else { Style::default().bg(content_theme.code_background) };
    let paragraph = Paragraph::new(styled_line).style(style).wrap(Wrap { trim: false });
    f.render_widget(paragraph, area);
}

fn callout_color(theme: &Theme, kind: CalloutKind) -> Color {
    match kind {
        CalloutKind::Note | CalloutKind::Abstract | CalloutKind::Info | CalloutKind::Todo | CalloutKind::Tip => theme.info,
        CalloutKind::Success => theme.success,
        CalloutKind::Question | CalloutKind::Warning => theme.warning,
        CalloutKind::Failure | CalloutKind::Danger | CalloutKind::Bug => theme.error,
        CalloutKind::Example => theme.primary,
        CalloutKind::Quote => theme.content.blockquote,
    }
}

fn callout_title_spans(callout: &Callout<'_>, theme: &Theme) -> Vec<Span<'static>> {
    let style = Style::default().fg(callout_color(theme, callout.kind)).add_modifier(Modifier::BOLD);
    let mut spans = vec![Span::styled(format!("{} ", callout.kind.icon()), style)];
    if callout.title.is_empty() {
        spans.push(Span::styled(callout.display_title().into_owned(), style));
    } else {
        spans.extend(parse_inline_formatting::<fn(&str) -> bool>(callout.title, theme, None, None).into_iter().map(|span| {
            let span_style = if span.style.fg.is_none() || span.style.fg == Some(theme.content.text) { span.style.patch(style) } else { span.style.add_modifier(Modifier::BOLD) };
            Span::styled(span.content.into_owned(), span_style)
        }));
    }
    spans
}

/// One `┃` bar of a quote or callout level, followed by `indent` spaces.
fn quote_bar(color: Color, indent: usize) -> Span<'static> {
    Span::styled(format!("┃{}", " ".repeat(indent)), Style::default().fg(color))
}

/// How many of a quote's `depth` bars are drawn. Very deep quotes keep their text readable: the bars never
/// take more than half of the row.
pub(super) fn quote_bars_drawn(depth: usize, indent: usize, available_width: usize) -> usize {
    depth.min(((available_width / 2).saturating_sub(2) / (1 + indent)).max(1))
}

/// Columns the bars of a `depth`-deep quote take in a pane `width` columns wide.
pub(super) fn quote_bars_width(depth: usize, indent: usize, width: u16) -> usize {
    quote_bars_drawn(depth, indent, (width as usize).saturating_sub(1)) * (1 + indent)
}

/// How a quoted line is drawn: its bars (one per nesting level), then its body. Rendering, row measurement and
/// click mapping all build their rows from this one description, so they can never disagree.
pub(super) struct QuoteDraw<'a, F> {
    pub(super) theme: &'a Theme,
    /// The callout the line belongs to: its own bar (the outermost one) takes the callout's colour.
    pub(super) callout: Option<CalloutKind>,
    /// Spaces after each bar (`content.blockquote_indent`).
    pub(super) indent: usize,
    /// Columns available to a row (after the pane's right padding).
    pub(super) available_width: usize,
    pub(super) selected: Option<usize>,
    pub(super) validator: Option<F>,
    pub(super) math_states: &'a [InlineMathRenderState],
}

impl<'a, F: Fn(&str) -> bool> QuoteDraw<'a, F> {
    /// The bars and the body spans of `line`; `None` when the line is not quoted.
    pub(super) fn parts<'l>(self, line: &'l str) -> Option<(Vec<Span<'static>>, Vec<Span<'l>>)> {
        let theme = self.theme;
        let content_theme = &theme.content;
        let quote = crate::core::markdown::quote_line(line)?;
        let nested_callout = (quote.depth >= 2).then(|| crate::core::markdown::callout_from(line, quote.body_start)).flatten();
        let outer = self.callout.map_or(content_theme.blockquote, |kind| callout_color(theme, kind));
        let drawn = quote_bars_drawn(quote.depth, self.indent, self.available_width);
        let bars = (0..drawn)
            .map(|level| {
                let color = match (&nested_callout, level) {
                    (Some(nested), level) if level + 1 == quote.depth => callout_color(theme, nested.kind),
                    (_, 0) => outer,
                    _ => content_theme.blockquote,
                };
                quote_bar(color, self.indent)
            })
            .collect();
        let body = if let Some(nested) = nested_callout {
            callout_title_spans(&nested, theme)
        } else if self.callout.is_some() && quote.depth == 1 {
            callout_body_spans(quote.body, theme, self.selected, self.validator, self.math_states)
        } else {
            parse_inline_formatting_with_math(quote.body, theme, self.selected, self.validator, self.math_states)
                .into_iter()
                .map(|span| {
                    let style = if span.style.fg.is_none() || span.style.fg == Some(content_theme.text) { span.style.fg(content_theme.blockquote).add_modifier(Modifier::ITALIC) } else { span.style };
                    Span::styled(span.content, style)
                })
                .collect()
        };
        Some((bars, body))
    }

    /// The wrapped rows of a quoted line: the cursor marker and the bars lead every row, so continuation
    /// rows keep all the bars of their depth. `tail` is appended to the body (the "Open" hint).
    pub(super) fn lines<'l>(self, line: &'l str, cursor_indicator: &'static str, tail: Option<Span<'l>>) -> Option<Vec<Line<'l>>> {
        let available_width = self.available_width;
        let warning = self.theme.warning;
        let (bars, mut body) = self.parts(line)?;
        body.extend(tail);
        let mut prefix = vec![Span::styled(cursor_indicator, Style::default().fg(warning))];
        let mut continuation = vec![Span::raw("  ")];
        prefix.extend(bars.iter().cloned());
        continuation.extend(bars);
        if available_width == 0 {
            prefix.extend(body);
            return Some(vec![Line::from(prefix)]);
        }
        Some(wrap_with_prefix(prefix, continuation, body, available_width))
    }
}

fn callout_body_spans<'a, F>(body: &'a str, theme: &Theme, selected: Option<usize>, wiki_link_validator: Option<F>, math_states: &[InlineMathRenderState]) -> Vec<Span<'a>>
where
    F: Fn(&str) -> bool,
{
    let content_theme = &theme.content;
    if let Some(heading) = crate::core::markdown::heading(body) {
        let color = match heading.level {
            1 => content_theme.heading1,
            2 => content_theme.heading2,
            3 => content_theme.heading3,
            _ => content_theme.heading4,
        };
        return annotated_plain(heading.text, Style::default().fg(color).add_modifier(Modifier::BOLD), theme, false);
    }
    if let Some((indent, item)) = unordered_list_parts(body) {
        let mut spans = vec![Span::raw(indent), Span::styled("• ", Style::default().fg(content_theme.list_marker))];
        spans.extend(parse_inline_formatting_with_math(item, theme, selected, wiki_link_validator, math_states));
        return spans;
    }
    parse_inline_formatting_with_math(body, theme, selected, wiki_link_validator, math_states)
}

/// The wrapped rows of a callout header (`> [!kind]± title`); the bar leads every row.
fn callout_header_lines<'a>(callout: &Callout<'_>, theme: &Theme, cursor_indicator: &'a str, folded: Option<bool>, indent: usize, available_width: usize) -> Vec<Line<'a>> {
    let color = callout_color(theme, callout.kind);
    let prefix = vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning)), quote_bar(color, indent)];
    let mut content = callout_title_spans(callout, theme);
    if let Some(folded) = folded {
        content.push(Span::styled(if folded { " ▸" } else { " ▾" }, Style::default().fg(color)));
    }
    let continuation = vec![Span::raw("  "), quote_bar(color, indent)];
    if available_width == 0 {
        return vec![Line::from(prefix.into_iter().chain(content).collect::<Vec<_>>())];
    }
    wrap_with_prefix(prefix, continuation, content, available_width)
}

pub(super) fn callout_header_height(line: &str, inner_width: u16, theme: &Theme, indent: usize) -> u16 {
    crate::core::markdown::callout(line).map_or(1, |callout| (callout_header_lines(&callout, theme, "  ", (callout.fold != CalloutFold::Fixed).then_some(false), indent, (inner_width as usize).saturating_sub(1)).len() as u16).max(1))
}

pub(super) fn render_callout_header(f: &mut Frame, line: &str, folded: bool, context: RenderContext<'_>) {
    let RenderContext { theme, area, is_cursor, quote_indent, .. } = context;
    let Some(callout) = crate::core::markdown::callout(line) else {
        return;
    };
    let cursor_indicator = if is_cursor { "▶ " } else { "  " };
    let wrapped_lines = callout_header_lines(&callout, theme, cursor_indicator, (callout.fold != CalloutFold::Fixed).then_some(folded), quote_indent, (area.width as usize).saturating_sub(1));
    let bg_style = if is_cursor { Style::default().bg(theme.selection) } else { Style::default() };
    for (i, wrapped_line) in wrapped_lines.into_iter().enumerate() {
        let line_area = Rect { x: area.x, y: area.y.saturating_add(i as u16), width: area.width, height: 1 };
        if line_area.y < area.y + area.height {
            f.render_widget(Paragraph::new(wrapped_line).style(bg_style), line_area);
        }
    }
}

pub(super) struct TaskItemRenderState {
    pub(super) checked: bool,
    pub(super) indent: usize,
    pub(super) has_next_sibling: bool,
}

pub(super) fn render_task_item<F>(f: &mut Frame, text: &str, task: TaskItemRenderState, context: RenderContext<'_>, wiki_link_validator: Option<F>, math_states: &[InlineMathRenderState]) -> Vec<InlineMathPlacement>
where
    F: Fn(&str) -> bool,
{
    let TaskItemRenderState { checked, indent, has_next_sibling } = task;
    let RenderContext { theme, area, is_cursor, selected_link, has_link: has_links, .. } = context;
    let cursor_indicator = if is_cursor { "▶ " } else { "  " };
    let checkbox_selected = is_cursor && has_links && selected_link == 0;
    let checkbox_color = if checkbox_selected {
        theme.warning
    } else if checked {
        theme.success
    } else {
        theme.secondary
    };
    let expanded_text = expand_tabs(text);
    let available_width = (area.width as usize).saturating_sub(1); // 1 char right padding
    let link_selected = if is_cursor && has_links && selected_link > 0 {
        Some(selected_link - 1)
    } else if is_cursor && !has_links {
        Some(selected_link)
    } else {
        None
    };
    let mut text_spans = parse_inline_formatting_with_math(&expanded_text, theme, link_selected, wiki_link_validator, math_states);
    if checked {
        text_spans = text_spans
            .into_iter()
            .map(|span| {
                let mut style = span.style;
                style = style.fg(theme.muted).add_modifier(Modifier::CROSSED_OUT);
                Span::styled(span.content, style)
            })
            .collect();
    }
    let checkbox_style = if checkbox_selected { Style::default().fg(theme.background).bg(theme.warning).add_modifier(Modifier::BOLD) } else { Style::default().fg(checkbox_color).add_modifier(Modifier::BOLD) };
    let bracket_style = if checkbox_selected { Style::default().fg(theme.background).bg(theme.warning) } else { Style::default().fg(checkbox_color) };
    let mut spans = vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning))];
    if indent > 0 {
        spans.push(Span::styled(task_tree_prefix(indent, has_next_sibling), Style::default().fg(theme.border)));
    }
    spans.extend([Span::styled("[", bracket_style), Span::styled(if checked { "x" } else { " " }, checkbox_style), Span::styled("]", bracket_style), Span::styled(" ", Style::default())]);
    spans.extend(text_spans);
    let wrapped_lines = wrap_line_for_cursor(spans, available_width, theme);
    let (wrapped_lines, placements) = extract_inline_math_placements(wrapped_lines, math_states, area);
    let bg_style = if is_cursor { Style::default().bg(theme.selection) } else { Style::default() };
    for (i, wrapped_line) in wrapped_lines.iter().enumerate() {
        let line_area = Rect { x: area.x, y: area.y.saturating_add(i as u16), width: area.width, height: 1 };
        if line_area.y < area.y + area.height {
            let paragraph = Paragraph::new(wrapped_line.clone()).style(bg_style);
            f.render_widget(paragraph, line_area);
        }
    }
    placements
}

/// Build a branch connector with the same display width as the Markdown
/// indentation it replaces, so checkbox hit-testing and link columns do not
/// move when tree lines are shown.
pub(super) fn task_tree_prefix(indent: usize, has_next_sibling: bool) -> String {
    if indent == 0 {
        return String::new();
    }
    let branch = if has_next_sibling { '├' } else { '└' };
    match indent {
        1 => branch.to_string(),
        2 => format!("{branch}─"),
        3 => format!("{branch}──"),
        _ => format!("{}{branch}── ", " ".repeat(indent - 4)),
    }
}

#[derive(Clone, Copy)]
struct ReadyInlineMath {
    expression_index: usize,
    size: Size,
    text_row: u16,
}

impl ReadyInlineMath {
    fn rows_below(self) -> u16 {
        self.size.height.saturating_sub(self.text_row).saturating_sub(1)
    }
}

fn ready_inline_math(states: &[InlineMathRenderState]) -> impl Iterator<Item = ReadyInlineMath> + '_ {
    states.iter().enumerate().filter_map(|(expression_index, state)| match state {
        InlineMathRenderState::Ready { size, text_row, .. } => Some(ReadyInlineMath { expression_index, size: *size, text_row: *text_row }),
        _ => None,
    })
}

fn line_inline_math(line: &Line<'_>, ready: &mut impl Iterator<Item = ReadyInlineMath>) -> (Vec<(u16, ReadyInlineMath)>, u16, u16) {
    let mut x = 0u16;
    let mut expressions = Vec::new();
    for span in &line.spans {
        if is_inline_math_placeholder(span.content.as_ref()) {
            if let Some(expression) = ready.next() {
                expressions.push((x, expression));
            }
        }
        x = x.saturating_add(u16::try_from(UnicodeWidthStr::width(span.content.as_ref())).unwrap_or(u16::MAX));
    }
    let above = expressions.iter().map(|(_, expression)| expression.text_row).max().unwrap_or(0);
    let below = expressions.iter().map(|(_, expression)| expression.rows_below()).max().unwrap_or(0);
    (expressions, above, below)
}

pub(super) fn inline_math_visual_height(lines: &[Line<'_>], states: &[InlineMathRenderState]) -> u16 {
    let mut ready = ready_inline_math(states);
    lines
        .iter()
        .map(|line| {
            let (_, above, below) = line_inline_math(line, &mut ready);
            above.saturating_add(below).saturating_add(1)
        })
        .fold(0u16, u16::saturating_add)
        .max(1)
}

pub(super) fn inline_math_source_row_for_click(lines: &[Line<'_>], states: &[InlineMathRenderState], visual_row: usize, visual_col: usize) -> Option<usize> {
    let mut ready = ready_inline_math(states);
    let mut first_visual_row = 0usize;
    for (source_row, line) in lines.iter().enumerate() {
        let (expressions, above, below) = line_inline_math(line, &mut ready);
        let line_height = usize::from(above) + usize::from(below) + 1;
        if visual_row < first_visual_row.saturating_add(line_height) {
            let relative_row = visual_row.saturating_sub(first_visual_row);
            let on_expression = expressions.iter().any(|(x, expression)| {
                let top = usize::from(above - expression.text_row);
                (top..top + usize::from(expression.size.height)).contains(&relative_row) && (usize::from(*x)..usize::from(*x) + usize::from(expression.size.width)).contains(&visual_col)
            });
            return (relative_row == usize::from(above) || on_expression).then_some(source_row);
        }
        first_visual_row = first_visual_row.saturating_add(line_height);
    }
    None
}

pub(super) fn extract_inline_math_placements<'a>(lines: Vec<Line<'a>>, states: &[InlineMathRenderState], area: Rect) -> (Vec<Line<'a>>, Vec<InlineMathPlacement>) {
    let mut ready = ready_inline_math(states);
    let mut placements = Vec::new();
    let mut expanded_lines = Vec::with_capacity(usize::from(inline_math_visual_height(&lines, states)));
    for mut line in lines {
        for span in line.spans.iter_mut().filter(|span| is_inline_math_text(span.content.as_ref())) {
            span.content = span.content.trim_start_matches(INLINE_MATH_TEXT_MARKER).to_string().into();
        }
        let (expressions, above, below) = line_inline_math(&line, &mut ready);
        let mut math_spans = line.spans.iter_mut().filter(|span| is_inline_math_placeholder(span.content.as_ref()));
        let group_y = area.y.saturating_add(u16::try_from(expanded_lines.len()).unwrap_or(u16::MAX));
        for (x, expression) in expressions {
            if let Some(span) = math_spans.next() {
                span.content = " ".repeat(usize::from(expression.size.width)).into();
            }
            placements.push(InlineMathPlacement { expression_index: expression.expression_index, rect: Rect { x: area.x.saturating_add(x), y: group_y.saturating_add(above - expression.text_row), width: expression.size.width, height: expression.size.height } });
        }
        expanded_lines.extend((0..above).map(|_| Line::default()));
        expanded_lines.push(line);
        expanded_lines.extend((0..below).map(|_| Line::default()));
    }
    (expanded_lines, placements)
}

pub(super) fn render_table_row(f: &mut Frame, document: &DocumentSnapshot, cells: &[DocumentRange], row_flags: (bool, bool), natural_widths: &[u16], alignments: &[crate::app::Alignment], context: RenderContext<'_>) {
    let (is_separator, is_header) = row_flags;
    let RenderContext { theme, area, is_cursor, has_link, .. } = context;
    let border_color = theme.border;
    let row_bg = if is_cursor { Style::default().bg(theme.selection) } else { Style::default() };
    let n = natural_widths.len();
    let overhead = 3 + 3 * n;
    let budget = (area.width as usize).saturating_sub(overhead);
    let natural_widths: Vec<usize> = natural_widths.iter().map(|width| *width as usize).collect();
    let widths = cap_column_widths(&natural_widths, budget);
    if is_separator {
        let mut spans = vec![Span::styled(if is_cursor { "▶ " } else { "  " }, Style::default().fg(theme.warning)), Span::styled("│", Style::default().fg(border_color))];
        for (i, &width) in widths.iter().enumerate() {
            if i > 0 {
                spans.push(Span::styled("┼", Style::default().fg(border_color)));
            }
            let dashes = "─".repeat(width + 2);
            spans.push(Span::styled(dashes, Style::default().fg(border_color)));
        }
        spans.push(Span::styled("│", Style::default().fg(border_color)));
        let line_area = Rect { x: area.x, y: area.y, width: area.width, height: 1 };
        let paragraph = Paragraph::new(Line::from(spans)).style(row_bg);
        f.render_widget(paragraph, line_area);
        return;
    }
    let text_color = theme.content.text;
    let per_cell_lines: Vec<Vec<Vec<Span<'static>>>> = cells
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let w = widths.get(i).copied().unwrap_or(0);
            let expanded = expand_tabs(document.slice(*c));
            let mut all_visual_lines: Vec<Vec<Span<'static>>> = Vec::new();
            for logical in split_cell_by_br(&expanded) {
                let spans = parse_inline_formatting::<fn(&str) -> bool>(logical, theme, None, None);
                all_visual_lines.extend(distribute_spans_across_lines(spans, w, text_color));
            }
            if all_visual_lines.is_empty() {
                all_visual_lines.push(Vec::new());
            }
            all_visual_lines
        })
        .collect();
    let row_height = per_cell_lines.iter().map(|lines| lines.len()).max().unwrap_or(1).max(1);
    let default_style = if is_header { Style::default().fg(theme.info).add_modifier(Modifier::BOLD) } else { Style::default().fg(theme.foreground) };
    for line_idx in 0..row_height {
        let cursor_indicator = if is_cursor && line_idx == 0 { "▶ " } else { "  " };
        let mut spans: Vec<Span<'static>> = vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning)), Span::styled("│", Style::default().fg(border_color))];
        for (i, cell_lines) in per_cell_lines.iter().enumerate() {
            if i > 0 {
                spans.push(Span::styled("│", Style::default().fg(border_color)));
            }
            let line_spans_slice: &[Span<'static>] = cell_lines.get(line_idx).map(|v| v.as_slice()).unwrap_or(&[]);
            let width = widths.get(i).copied().unwrap_or(0);
            let visible: usize = line_spans_slice.iter().map(|s| UnicodeWidthStr::width(s.content.as_ref())).sum();
            let pad = width.saturating_sub(visible);
            let alignment = alignments.get(i).copied().unwrap_or(crate::app::Alignment::Left);
            let (left_pad, right_pad) = match alignment {
                crate::app::Alignment::Left => (0, pad),
                crate::app::Alignment::Right => (pad, 0),
                crate::app::Alignment::Center => (pad / 2, pad - pad / 2),
            };
            spans.push(Span::styled(format!(" {}", " ".repeat(left_pad)), default_style));
            for sp in line_spans_slice.iter().cloned() {
                let style = if is_plain_text_span(&sp.style, text_color) { default_style } else { sp.style };
                spans.push(Span::styled(sp.content, style));
            }
            spans.push(Span::styled(format!("{} ", " ".repeat(right_pad)), default_style));
        }
        spans.push(Span::styled("│", Style::default().fg(border_color)));
        if has_link && line_idx == 0 {
            spans.push(Span::styled(" Open ↗", Style::default().fg(theme.content.link)));
        }
        if (area.y + line_idx as u16) >= area.y + area.height {
            break;
        }
        let line_area = Rect { x: area.x, y: area.y + line_idx as u16, width: area.width, height: 1 };
        let paragraph = Paragraph::new(Line::from(spans)).style(row_bg);
        f.render_widget(paragraph, line_area);
    }
}

pub(super) fn render_inline_image_with_cursor(f: &mut Frame, app: &mut App, item_index: usize, path: &str, area: Rect, viewport: Rect, selection: (bool, bool)) {
    let (is_cursor, is_hovered) = selection;
    let configured_height = app.state.config.effective_image_height();
    let configured_area = Rect { height: configured_height, ..area };
    let visible_area = configured_area.intersection(viewport);
    let normalized_path = normalize_image_destination(path);
    let is_remote = normalized_path.starts_with("http://") || normalized_path.starts_with("https://");
    let is_pending = is_remote && app.is_image_pending(&normalized_path);
    let resolved_path = app.resolve_image_path(path);
    let resolved_path_str = resolved_path.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string());
    let state_key = standalone_image_state_key(item_index, &resolved_path_str);
    let is_cached = app.is_image_cached(&resolved_path_str);
    let warning_color = app.state.theme.warning;
    let info_color = app.state.theme.info;
    let secondary_color = app.state.theme.secondary;
    let selection_color = app.state.theme.selection;
    let error_color = app.state.theme.error;
    let show_hint = is_cursor || is_hovered;
    let border_color = if is_cursor {
        warning_color
    } else if is_hovered {
        info_color
    } else if is_pending {
        secondary_color
    } else {
        info_color
    };
    let title = if is_pending {
        " Loading... ".to_string()
    } else if show_hint {
        " Open ↗ ".to_string()
    } else {
        "".to_string()
    };
    let block = Block::default().title(title).borders(image_frame_borders(visible_area.height, configured_height)).border_style(Style::default().fg(border_color));
    let inner_area = block.inner(visible_area);
    let image_size = Size::new(visible_area.width.saturating_sub(2), configured_height.saturating_sub(2));
    if is_cursor {
        let bg = Paragraph::new("").style(Style::default().bg(selection_color));
        f.render_widget(bg, visible_area);
    }
    f.render_widget(block, visible_area);
    ensure_image_state(app, &state_key, resolved_path.as_deref(), &resolved_path_str, &normalized_path, is_remote, image_size);
    let is_pending = app.is_image_pending(&resolved_path_str);
    let load_failed = app.image_load_failed(&resolved_path_str);
    if inner_area.width == 0 || inner_area.height == 0 || image_size.height == 0 {
        return;
    }
    if is_pending || (is_remote && !is_cached && !load_failed && !app.images.image_states.contains_key(&state_key)) {
        let loading = Paragraph::new("  Loading remote image...").style(Style::default().fg(secondary_color).add_modifier(Modifier::ITALIC));
        f.render_widget(loading, inner_area);
        return;
    }
    if app.images.image_states.contains_key(&state_key) {
        draw_image(f, app, &state_key, inner_area);
    } else if !is_remote || load_failed {
        let placeholder = Paragraph::new("  [Image not found]").style(Style::default().fg(error_color).add_modifier(Modifier::ITALIC));
        f.render_widget(placeholder, inner_area);
    }
}

/// Render inline image thumbnails below text content
/// Returns the number of thumbnail rows rendered
pub(super) fn render_inline_thumbnails(f: &mut Frame, app: &mut App, item_index: usize, area: Rect, viewport: Rect, heights: (u16, u16), is_cursor_line: bool) -> u16 {
    let link_range = app.document.document_link_ranges.get(item_index).copied().unwrap_or_default();
    let task_offset = usize::from(matches!(app.document.content_items.get(item_index), Some(ContentItem::TaskItem { .. })) && link_range.len > 0);
    let image_count = app.inline_image_count_at(item_index);
    if image_count == 0 {
        return 0;
    }
    let images: Vec<(String, usize)> = (0..link_range.len as usize)
        .filter_map(|link_offset| match app.document.document_links.get(link_range.start as usize + link_offset) {
            Some(LinkInfo::Image { path, .. }) => Some((path.clone(), link_offset + task_offset)),
            _ => None,
        })
        .collect();
    let selected = is_cursor_line.then_some(app.document.selected_link_index);
    draw_inline_thumbnails(f, app, InlineThumbnails { item_index, images: &images, selected, record_hits: true }, area, viewport, heights);
    inline_thumbnails_height(image_count, area.width, heights.1)
}

/// The inline preview images of one item: `(path, selection index)` each, drawn under its text.
pub(super) struct InlineThumbnails<'a> {
    /// Image-state key namespace (the item index in the note view).
    pub(super) item_index: usize,
    pub(super) images: &'a [(String, usize)],
    /// Selection index of the selected link when the item has the cursor.
    pub(super) selected: Option<usize>,
    /// Record hit rects for hover/click (the note view only).
    pub(super) record_hits: bool,
}

pub(super) fn draw_inline_thumbnails(f: &mut Frame, app: &mut App, thumbnails: InlineThumbnails<'_>, area: Rect, viewport: Rect, heights: (u16, u16)) {
    let InlineThumbnails { item_index, images, selected, record_hits } = thumbnails;
    let (text_height, image_height) = heights;
    let secondary_color = app.state.theme.secondary;
    let error_color = app.state.theme.error;
    let info_color = app.state.theme.info;
    let warning_color = app.state.theme.warning;
    let selection_color = app.state.theme.selection;
    let thumbnail_width = inline_thumbnail_width(area.width, image_height);
    let per_row = inline_thumbnails_per_row(area.width, image_height);
    let mut image_index = 0usize;
    for (path, selection_index) in images {
        let selection_index = *selection_index;
        let row = image_index / per_row;
        let column = image_index % per_row;
        let y_offset = text_height.saturating_add(u16::try_from(row).unwrap_or(u16::MAX).saturating_mul(image_height));
        let x_offset = INLINE_THUMBNAIL_HORIZONTAL_PADDING.saturating_add(u16::try_from(column).unwrap_or(u16::MAX).saturating_mul(thumbnail_width.saturating_add(INLINE_THUMBNAIL_GAP)));
        let configured_thumb_area = Rect { x: area.x.saturating_add(x_offset), y: area.y.saturating_add(y_offset), width: thumbnail_width, height: image_height };
        let thumb_area = configured_thumb_area.intersection(viewport);
        if thumb_area.height == 0 || thumb_area.width == 0 {
            break;
        }
        if record_hits {
            app.state.inline_image_rects.push(InlineImageRect { item_index, selection_index, rect: thumb_area });
        }
        let normalized_path = normalize_image_destination(path);
        let is_remote = normalized_path.starts_with("http://") || normalized_path.starts_with("https://");
        let resolved_path = app.resolve_image_path(path);
        let resolved_path_str = resolved_path.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string());
        let state_key = inline_image_state_key(item_index, selection_index, &resolved_path_str);
        let is_pending = is_remote && app.is_image_pending(&normalized_path);
        let is_selected = selected == Some(selection_index);
        let is_hovered = app.state.mouse_hover_inline_image == Some((item_index, selection_index));
        let title = if is_pending {
            " Loading... "
        } else if is_selected || is_hovered {
            " Open ↗ "
        } else {
            ""
        };
        let border_color = if is_selected {
            warning_color
        } else if is_hovered {
            info_color
        } else {
            secondary_color
        };
        let block = Block::default().title(title).borders(image_frame_borders(thumb_area.height, image_height)).border_style(Style::default().fg(border_color));
        let image_area = block.inner(thumb_area);
        let image_size = Size::new(thumbnail_width.saturating_sub(2), image_height.saturating_sub(2));
        if is_selected {
            let highlight = Paragraph::new("").style(Style::default().bg(selection_color));
            f.render_widget(highlight, thumb_area);
        }
        f.render_widget(block, thumb_area);
        ensure_image_state(app, &state_key, resolved_path.as_deref(), &resolved_path_str, &normalized_path, is_remote, image_size);
        let is_pending = app.is_image_pending(&resolved_path_str);
        let load_failed = app.image_load_failed(&resolved_path_str);
        if image_area.width == 0 || image_area.height == 0 || image_size.height == 0 {
            continue;
        }
        if app.images.image_states.contains_key(&state_key) {
            draw_image(f, app, &state_key, image_area);
        } else if is_pending {
            let loading = Paragraph::new("  ⏳ Loading...").style(Style::default().fg(secondary_color).add_modifier(Modifier::ITALIC));
            f.render_widget(loading, image_area);
        } else if load_failed || (!is_remote && resolved_path.is_none()) {
            let not_found = Paragraph::new("  ❌ Not found").style(Style::default().fg(error_color).add_modifier(Modifier::ITALIC));
            f.render_widget(not_found, image_area);
        }
        image_index += 1;
    }
}

pub(super) fn render_details(f: &mut Frame, document: &DocumentSnapshot, summary: Option<DocumentRange>, content_lines: &[u32], is_open: bool, context: RenderContext<'_>) {
    let RenderContext { theme, area, is_cursor, .. } = context;
    let cursor_indicator = if is_cursor { "▶ " } else { "  " };
    let toggle_indicator = if is_open { "▼ " } else { "▶ " };
    let mut lines: Vec<Line> = Vec::new();
    let expanded_summary = expand_tabs(summary.map_or("Details", |range| document.slice(range)));
    let summary_spans = vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning)), Span::styled(toggle_indicator, Style::default().fg(theme.info)), Span::styled(expanded_summary, Style::default().fg(theme.info).add_modifier(Modifier::BOLD))];
    lines.push(Line::from(summary_spans));
    if is_open {
        for content in content_lines {
            let expanded_content = expand_tabs(document.line(*content as usize).unwrap_or(""));
            let content_spans = vec![Span::styled("  ", Style::default()), Span::styled("│ ", Style::default().fg(theme.border)), Span::styled(expanded_content, Style::default().fg(theme.foreground))];
            lines.push(Line::from(content_spans));
        }
    }
    let style = if is_cursor { Style::default().bg(theme.selection) } else { Style::default() };
    let paragraph = Paragraph::new(lines).style(style).wrap(Wrap { trim: false });
    f.render_widget(paragraph, area);
}

pub(super) fn render_frontmatter_delimiter(f: &mut Frame, theme: &Theme, area: Rect, is_cursor: bool) {
    let cursor_indicator = if is_cursor { "▶ " } else { "  " };
    let spans = vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning)), Span::styled("---", Style::default().fg(theme.content.frontmatter))];
    let style = if is_cursor { Style::default().bg(theme.selection) } else { Style::default() };
    let paragraph = Paragraph::new(Line::from(spans)).style(style);
    f.render_widget(paragraph, area);
}

/// Render tag badges as part of scrollable content (not fixed at top)
pub(super) fn render_tag_badges_inline(f: &mut Frame, theme: &Theme, tags: &[Box<str>], date: Option<&str>, area: Rect, is_cursor: bool) {
    if area.height == 0 {
        return;
    }
    let cursor_indicator = if is_cursor { "▶ " } else { "  " };
    let mut spans: Vec<Span> = vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning))];
    for (i, tag) in tags.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" ", Style::default()));
        }
        spans.push(Span::styled(format!(" {} ", tag), Style::default().fg(theme.content.tag).bg(theme.content.tag_background)));
    }
    if let Some(d) = date {
        if !tags.is_empty() {
            spans.push(Span::styled("  ", Style::default()));
        }
        spans.push(Span::styled(d, Style::default().fg(theme.content.frontmatter)));
    }
    let y_offset = if area.height >= 2 { 1 } else { 0 };
    let tag_area = Rect { x: area.x, y: area.y + y_offset, width: area.width, height: 1 };
    let style = if is_cursor { Style::default().bg(theme.selection) } else { Style::default() };
    let paragraph = Paragraph::new(Line::from(spans)).style(style);
    f.render_widget(paragraph, tag_area);
}

pub(super) fn render_zen_content_status_line(f: &mut Frame, theme: &Theme, area: Rect) {
    let status_line = Line::from(vec![Span::styled(" FLOAT ", Style::default().fg(theme.background).bg(theme.warning).add_modifier(Modifier::BOLD))]);
    let paragraph = Paragraph::new(status_line);
    f.render_widget(paragraph, area);
}

pub(super) fn render_frontmatter_line(f: &mut Frame, theme: &Theme, key: &str, value: &str, area: Rect, is_cursor: bool) {
    let cursor_indicator = if is_cursor { "▶ " } else { "  " };
    let spans = if key.is_empty() {
        vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning)), Span::styled(value, Style::default().fg(theme.content.frontmatter))]
    } else {
        vec![Span::styled(cursor_indicator, Style::default().fg(theme.warning)), Span::styled(format!("{}: ", key), Style::default().fg(theme.info)), Span::styled(value, Style::default().fg(theme.content.frontmatter))]
    };
    let style = if is_cursor { Style::default().bg(theme.selection) } else { Style::default() };
    let paragraph = Paragraph::new(Line::from(spans)).style(style);
    f.render_widget(paragraph, area);
}
