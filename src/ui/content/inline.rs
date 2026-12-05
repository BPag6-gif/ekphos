use super::*;

pub(super) use crate::text::calc_formatting_shrinkage;

pub(super) const INLINE_MATH_MARKER: char = '\u{2063}';
/// Zero-width prefix on spans that carry Unicode math text; stripped before drawing.
pub(super) const INLINE_MATH_TEXT_MARKER: char = '\u{2064}';

pub(super) fn parse_inline_formatting<'a, F>(text: &'a str, theme: &Theme, selected_link: Option<usize>, wiki_link_validator: Option<F>) -> Vec<Span<'a>>
where
    F: Fn(&str) -> bool,
{
    parse_inline_formatting_with_math(text, theme, selected_link, wiki_link_validator, &[])
}

pub(super) fn parse_inline_formatting_with_math<'a, F>(text: &'a str, theme: &Theme, selected_link: Option<usize>, wiki_link_validator: Option<F>, math_states: &[InlineMathRenderState]) -> Vec<Span<'a>>
where
    F: Fn(&str) -> bool,
{
    parse_inline_with_origins(text, theme, selected_link, wiki_link_validator, math_states).0
}

/// Where a parsed span's text comes from in the text that was parsed (byte offsets).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Origin {
    /// The span's characters are the source characters starting here, one for one.
    Exact(usize),
    /// The span is drawn for a construct whose characters do not line up with the source (a link's
    /// destination, rendered math): every character stands for this offset.
    Whole(usize),
}

/// Spans and, for each, where in the parsed text it comes from (the editor's click mapping reads this).
struct Collected<'a> {
    spans: Vec<Span<'a>>,
    origins: Vec<Origin>,
}

impl<'a> Collected<'a> {
    fn push(&mut self, span: Span<'a>, origin: Origin) {
        self.spans.push(span);
        self.origins.push(origin);
    }
}

pub(super) fn parse_inline_with_origins<'a, F>(text: &'a str, theme: &Theme, selected_link: Option<usize>, wiki_link_validator: Option<F>, math_states: &[InlineMathRenderState]) -> (Vec<Span<'a>>, Vec<Origin>)
where
    F: Fn(&str) -> bool,
{
    let mut out = Collected { spans: Vec::new(), origins: Vec::new() };
    let mut chars = text.char_indices().peekable();
    let mut current_start = 0;
    let mut link_index = 0;
    let mut math_index = 0;
    let mut removed_preview_image = false;
    let content_theme = &theme.content;
    while let Some((i, c)) = chars.next() {
        if c == 'h' {
            if let Some(url_len) = detect_bare_url_len(text, i) {
                if i > current_start {
                    out.push(Span::styled(&text[current_start..i], Style::default().fg(content_theme.text)), Origin::Exact(current_start));
                }
                let is_selected = selected_link == Some(link_index);
                let style = if is_selected { Style::default().fg(theme.background).bg(theme.warning).add_modifier(Modifier::BOLD) } else { Style::default().fg(content_theme.link).add_modifier(Modifier::UNDERLINED) };
                out.push(Span::styled(&text[i..i + url_len], style), Origin::Exact(i));
                link_index += 1;
                let url_chars = text[i..i + url_len].chars().count();
                for _ in 1..url_chars {
                    chars.next();
                }
                current_start = i + url_len;
                continue;
            }
        }
        if c == '$' || c == '\\' {
            if let Some(math) = crate::core::markdown::inline_math_at(text, i) {
                if i > current_start {
                    out.push(Span::styled(&text[current_start..i], Style::default().fg(content_theme.text)), Origin::Exact(current_start));
                }
                if let Some(InlineMathRenderState::Ready { size, .. }) = math_states.get(math_index) {
                    out.push(Span::styled(inline_math_placeholder(size.width), Style::default().fg(content_theme.text)), Origin::Whole(math.range.start));
                } else if let Some(InlineMathRenderState::Text(text)) = math_states.get(math_index) {
                    out.push(Span::styled(format!("{INLINE_MATH_TEXT_MARKER}{text}"), Style::default().fg(content_theme.code)), Origin::Whole(math.range.start));
                } else {
                    out.push(Span::styled(math.source, Style::default().fg(theme.secondary).add_modifier(Modifier::ITALIC)), Origin::Exact(math.range.start));
                }
                math_index += 1;
                while chars.peek().is_some_and(|&(next, _)| next < math.range.end) {
                    chars.next();
                }
                current_start = math.range.end;
                continue;
            }
        }
        if c == '*' {
            if let Some(&(_, '*')) = chars.peek() {
                if i > current_start {
                    out.push(Span::styled(&text[current_start..i], Style::default().fg(content_theme.text)), Origin::Exact(current_start));
                }
                chars.next(); // consume second *
                let bold_start = i + 2;
                let mut bold_end = None;
                while let Some((j, ch)) = chars.next() {
                    if ch == '*' {
                        if let Some(&(_, '*')) = chars.peek() {
                            bold_end = Some(j);
                            chars.next(); // consume second *
                            break;
                        }
                    }
                }
                if let Some(end) = bold_end {
                    out.push(Span::styled(&text[bold_start..end], Style::default().fg(content_theme.text).add_modifier(Modifier::BOLD)), Origin::Exact(bold_start));
                    current_start = end + 2;
                } else {
                    current_start = i;
                }
                continue;
            } else {
                if i > current_start {
                    out.push(Span::styled(&text[current_start..i], Style::default().fg(content_theme.text)), Origin::Exact(current_start));
                }
                let italic_start = i + 1;
                let mut italic_end = None;
                while let Some((j, ch)) = chars.next() {
                    if ch == '*' && chars.peek().map(|&(_, c)| c != '*').unwrap_or(true) {
                        italic_end = Some(j);
                        break;
                    }
                }
                if let Some(end) = italic_end {
                    out.push(Span::styled(&text[italic_start..end], Style::default().fg(content_theme.text).add_modifier(Modifier::ITALIC)), Origin::Exact(italic_start));
                    current_start = end + 1;
                } else {
                    current_start = i;
                }
                continue;
            }
        }
        if c == '_' {
            if let Some(&(_, '_')) = chars.peek() {
                if i > current_start {
                    out.push(Span::styled(&text[current_start..i], Style::default().fg(content_theme.text)), Origin::Exact(current_start));
                }
                chars.next();
                let bold_start = i + 2;
                let mut bold_end = None;
                while let Some((j, ch)) = chars.next() {
                    if ch == '_' {
                        if let Some(&(_, '_')) = chars.peek() {
                            bold_end = Some(j);
                            chars.next();
                            break;
                        }
                    }
                }
                if let Some(end) = bold_end {
                    out.push(Span::styled(&text[bold_start..end], Style::default().fg(content_theme.text).add_modifier(Modifier::BOLD)), Origin::Exact(bold_start));
                    current_start = end + 2;
                } else {
                    current_start = i;
                }
                continue;
            } else {
                if i > current_start {
                    out.push(Span::styled(&text[current_start..i], Style::default().fg(content_theme.text)), Origin::Exact(current_start));
                }
                let italic_start = i + 1;
                let mut italic_end = None;
                while let Some((j, ch)) = chars.next() {
                    if ch == '_' && chars.peek().map(|&(_, c)| c != '_').unwrap_or(true) {
                        italic_end = Some(j);
                        break;
                    }
                }
                if let Some(end) = italic_end {
                    out.push(Span::styled(&text[italic_start..end], Style::default().fg(content_theme.text).add_modifier(Modifier::ITALIC)), Origin::Exact(italic_start));
                    current_start = end + 1;
                } else {
                    current_start = i;
                }
                continue;
            }
        }
        if c == '~' {
            if let Some(&(_, '~')) = chars.peek() {
                if i > current_start {
                    out.push(Span::styled(&text[current_start..i], Style::default().fg(content_theme.text)), Origin::Exact(current_start));
                }
                chars.next();
                let strike_start = i + 2;
                let mut strike_end = None;
                while let Some((j, ch)) = chars.next() {
                    if ch == '~' {
                        if let Some(&(_, '~')) = chars.peek() {
                            strike_end = Some(j);
                            chars.next();
                            break;
                        }
                    }
                }
                if let Some(end) = strike_end {
                    out.push(Span::styled(&text[strike_start..end], Style::default().fg(content_theme.text).add_modifier(Modifier::CROSSED_OUT)), Origin::Exact(strike_start));
                    current_start = end + 2;
                } else {
                    current_start = i;
                }
                continue;
            }
        }
        if c == '`' {
            if i > current_start {
                out.push(Span::styled(&text[current_start..i], Style::default().fg(content_theme.text)), Origin::Exact(current_start));
            }
            let code_start = i + 1;
            let mut code_end = None;
            for (j, ch) in chars.by_ref() {
                if ch == '`' {
                    code_end = Some(j);
                    break;
                }
            }
            if let Some(end) = code_end {
                out.push(Span::styled(&text[code_start..end], Style::default().fg(content_theme.code).bg(content_theme.code_background)), Origin::Exact(code_start));
                current_start = end + 1;
            } else {
                current_start = i;
            }
            continue;
        }
        if c == '!' {
            let remaining = &text[i..];
            if remaining.starts_with("!![") {
                if let Some(bracket_end) = remaining[2..].find("](") {
                    let after_bracket = &remaining[2 + bracket_end + 2..];
                    if let Some(paren_end) = after_bracket.find(')') {
                        if i > current_start {
                            out.push(Span::styled(&text[current_start..i], Style::default().fg(content_theme.text)), Origin::Exact(current_start));
                        }
                        let alt_text = &remaining[3..2 + bracket_end];
                        let image_url = &after_bracket[..paren_end];
                        let display_text = if alt_text.is_empty() { image_url.to_string() } else { alt_text.to_string() };
                        let is_selected = selected_link == Some(link_index);
                        let style = if is_selected { Style::default().fg(theme.background).bg(theme.warning).add_modifier(Modifier::BOLD) } else { Style::default().fg(content_theme.link).add_modifier(Modifier::UNDERLINED) };
                        let origin = if alt_text.is_empty() { Origin::Whole(i) } else { Origin::Exact(i + 3) };
                        out.push(Span::styled(display_text, style), origin);
                        link_index += 1;
                        let total_link_len = 2 + bracket_end + 2 + paren_end + 1; // !![alt](url)
                        let link_end = i + total_link_len;
                        while chars.peek().is_some_and(|&(j, _)| j < link_end) {
                            chars.next();
                        }
                        current_start = link_end;
                        continue;
                    }
                }
            }
            if remaining.starts_with("![") {
                if let Some(bracket_end) = remaining[1..].find("](") {
                    let after_bracket = &remaining[1 + bracket_end + 2..];
                    if let Some(paren_end) = after_bracket.find(')') {
                        if i > current_start {
                            out.push(Span::styled(&text[current_start..i], Style::default().fg(content_theme.text)), Origin::Exact(current_start));
                        }
                        link_index += 1;
                        removed_preview_image = true;
                        let total_link_len = 1 + bracket_end + 2 + paren_end + 1;
                        let link_end = i + total_link_len;
                        while chars.peek().is_some_and(|&(j, _)| j < link_end) {
                            chars.next();
                        }
                        current_start = link_end;
                        continue;
                    }
                }
            }
        }
        if c == '[' {
            if let Some(link) = crate::core::markdown::wiki_link_at(text, i) {
                if i > current_start {
                    out.push(Span::styled(&text[current_start..i], Style::default().fg(content_theme.text)), Origin::Exact(current_start));
                }
                let is_selected = selected_link == Some(link_index);
                let is_valid = wiki_link_validator.as_ref().map(|validator| validator(link.target)).unwrap_or(false);
                let style = if is_selected {
                    Style::default().fg(theme.background).bg(theme.warning).add_modifier(Modifier::BOLD)
                } else if is_valid {
                    Style::default().fg(content_theme.link).add_modifier(Modifier::UNDERLINED)
                } else {
                    Style::default().fg(content_theme.link_invalid).add_modifier(Modifier::UNDERLINED)
                };
                let display = link.display_text();
                out.push(Span::styled(display.to_string(), style), Origin::Exact(link.range.start + 2 + link.raw.len() - display.len()));
                link_index += 1;
                while chars.peek().is_some_and(|&(next, _)| next < link.range.end) {
                    chars.next();
                }
                current_start = link.range.end;
                continue;
            }
            if let Some(link) = crate::core::markdown::markdown_link_at(text, i) {
                if link.kind == crate::core::markdown::MarkdownLinkKind::Link {
                    if i > current_start {
                        out.push(Span::styled(&text[current_start..i], Style::default().fg(content_theme.text)), Origin::Exact(current_start));
                    }
                    let display_text = if link.label.is_empty() { link.destination } else { link.label };
                    let is_selected = selected_link == Some(link_index);
                    let style = if is_selected { Style::default().fg(theme.background).bg(theme.warning).add_modifier(Modifier::BOLD) } else { Style::default().fg(content_theme.link).add_modifier(Modifier::UNDERLINED) };
                    let origin = if link.label.is_empty() { Origin::Whole(link.range.start) } else { Origin::Exact(link.range.start + 1) };
                    out.push(Span::styled(display_text.to_string(), style), origin);
                    link_index += 1;
                    while chars.peek().is_some_and(|&(next, _)| next < link.range.end) {
                        chars.next();
                    }
                    current_start = link.range.end;
                    continue;
                }
            }
        }
    }
    if current_start < text.len() {
        out.push(Span::styled(&text[current_start..], Style::default().fg(content_theme.text)), Origin::Exact(current_start));
    }
    let Collected { mut spans, mut origins } = out;
    if removed_preview_image {
        while spans.first().is_some_and(|span| span.content.trim().is_empty()) {
            spans.remove(0);
            origins.remove(0);
        }
        while spans.last().is_some_and(|span| span.content.trim().is_empty()) {
            spans.pop();
            origins.pop();
        }
        if let (Some(first), Some(origin)) = (spans.first_mut(), origins.first_mut()) {
            let trimmed = first.content.trim_start().to_string();
            if let Origin::Exact(offset) = origin {
                *offset += first.content.len() - trimmed.len();
            }
            first.content = trimmed.into();
        }
        if let Some(last) = spans.last_mut() {
            let trimmed = last.content.trim_end().to_string();
            last.content = trimmed.into();
        }
    }
    if spans.is_empty() && !removed_preview_image {
        spans.push(Span::styled(text, Style::default().fg(content_theme.text)));
        origins.push(Origin::Exact(0));
    }
    (spans, origins)
}

pub(super) fn inline_math_placeholder(width: u16) -> String {
    format!("{INLINE_MATH_MARKER}{}", "□".repeat(width.max(1) as usize))
}

pub(super) fn is_inline_math_placeholder(text: &str) -> bool {
    text.starts_with(INLINE_MATH_MARKER)
}

pub(super) fn is_inline_math_text(text: &str) -> bool {
    text.starts_with(INLINE_MATH_TEXT_MARKER)
}

pub(super) fn inline_math_layout_source(text: &str, states: &[InlineMathRenderState]) -> String {
    if states.is_empty() {
        return text.to_string();
    }
    let mut result = String::with_capacity(text.len());
    let mut previous_end = 0;
    for (index, expression) in crate::core::markdown::inline_math(text).into_iter().enumerate() {
        result.push_str(&text[previous_end..expression.range.start]);
        if let Some(InlineMathRenderState::Ready { size, .. }) = states.get(index) {
            result.push_str(&"□".repeat(usize::from(size.width.max(1))));
        } else if let Some(InlineMathRenderState::Text(text)) = states.get(index) {
            result.push_str(text);
        } else {
            result.push_str(expression.source);
        }
        previous_end = expression.range.end;
    }
    result.push_str(&text[previous_end..]);
    result
}
