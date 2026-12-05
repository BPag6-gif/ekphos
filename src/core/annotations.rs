//! Highlights and comments on Markdown text, the way macOS Preview annotates a PDF: select text, highlight it in a
//! colour, optionally attach a note, and find every annotation again in a sidebar list.
//!
//! The interaction model (select, then one key or a menu item to highlight or comment; a multi-line comment box
//! where Enter saves and Shift+Enter breaks the line; a list of notes in document order that jumps to each) follows
//! plannotator-tui (<https://github.com/plannotator/plannotator-tui>, MIT, Copyright (c) 2026 Michael Ramos). No code
//! is shared with it and nothing here sends annotations anywhere: they are plain Markdown inside the note.
//!
//! # Format (stored in the note, Obsidian-compatible)
//!
//! - A yellow highlight is `==text==` (Obsidian / markdown-it highlight syntax).
//! - Any other colour is `<mark style="background:#rrggbb">text</mark>` with the hex of [`HighlightColor::hex`];
//!   Obsidian and HTML renderers show the colour without a CSS snippet. When reading, `<mark>` (yellow),
//!   `<mark class="ekphos-green">` and any `background`/`background-color` style are accepted; an unknown colour
//!   is matched to the nearest of the five.
//! - A comment is an Obsidian comment `%%text%%` written immediately after the closing marker (Obsidian hides it in
//!   reading view). A line break inside a comment is stored as `<br>` so the annotation stays on one source line;
//!   `%%` inside a comment is written as `% %`.
//! - A highlight never spans a block boundary: a selection over several lines (or several table cells) becomes one
//!   highlight per line/cell, and the comment goes on the last one.
//! - Markers inside inline code or inline math, escaped markers (`\==`) and unbalanced markers stay literal text.
//!   Fenced code blocks, display math and frontmatter are never parsed or highlighted.
use crate::core::markdown;
use ratatui::style::Color;
use std::ops::Range;

/// The five highlight colours of Preview's highlighter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum HighlightColor {
    #[default]
    Yellow,
    Green,
    Blue,
    Pink,
    Purple,
}

impl HighlightColor {
    pub const ALL: [Self; 5] = [Self::Yellow, Self::Green, Self::Blue, Self::Pink, Self::Purple];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Yellow => "Yellow",
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::Pink => "Pink",
            Self::Purple => "Purple",
        }
    }

    /// The colour as written into `<mark style="background:…">` (yellow is written as `==` instead).
    pub const fn hex(self) -> &'static str {
        match self {
            Self::Yellow => "#ffe066",
            Self::Green => "#a8e6a1",
            Self::Blue => "#9ccfff",
            Self::Pink => "#ffadd2",
            Self::Purple => "#d0b0ff",
        }
    }

    pub const fn rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Yellow => (0xff, 0xe0, 0x66),
            Self::Green => (0xa8, 0xe6, 0xa1),
            Self::Blue => (0x9c, 0xcf, 0xff),
            Self::Pink => (0xff, 0xad, 0xd2),
            Self::Purple => (0xd0, 0xb0, 0xff),
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "yellow" | "gold" => Self::Yellow,
            "green" | "lime" => Self::Green,
            "blue" | "cyan" | "lightblue" => Self::Blue,
            "pink" | "red" | "magenta" => Self::Pink,
            "purple" | "violet" | "lavender" => Self::Purple,
            _ => return None,
        })
    }

    /// The palette colour nearest to a CSS colour value (`#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb(…)` or a name).
    fn from_css(value: &str) -> Option<Self> {
        let value = value.trim().trim_end_matches("!important").trim();
        if let Some(named) = Self::from_name(value) {
            return Some(named);
        }
        let rgb = if let Some(hex) = value.strip_prefix('#') {
            let digit = |index: usize, len: usize| u8::from_str_radix(hex.get(index..index + len)?, 16).ok();
            match hex.len() {
                3 | 4 => (digit(0, 1)? * 17, digit(1, 1)? * 17, digit(2, 1)? * 17),
                6 | 8 => (digit(0, 2)?, digit(2, 2)?, digit(4, 2)?),
                _ => return None,
            }
        } else {
            let inner = value.strip_prefix("rgba(").or_else(|| value.strip_prefix("rgb("))?.trim_end_matches(')');
            let mut parts = inner.split([',', ' ']).filter(|part| !part.is_empty()).map(|part| part.trim().parse::<u8>().ok());
            (parts.next()??, parts.next()??, parts.next()??)
        };
        let distance = |color: Self| {
            let (r, g, b) = color.rgb();
            let d = |a: u8, b: u8| (i32::from(a) - i32::from(b)).pow(2);
            d(r, rgb.0) + d(g, rgb.1) + d(b, rgb.2)
        };
        Self::ALL.into_iter().min_by_key(|color| distance(*color))
    }

    /// The opening and closing markers that write this colour.
    pub fn markers(self) -> (String, &'static str) {
        match self {
            Self::Yellow => ("==".to_string(), "=="),
            other => (format!("<mark style=\"background:{}\">", other.hex()), "</mark>"),
        }
    }
}

/// One highlight on a source line. Ranges are byte offsets into the line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Annotation {
    /// The whole construct: opening marker to the end of the comment (or of the closing marker).
    pub range: Range<usize>,
    pub open: Range<usize>,
    /// The highlighted text (its own inline markup included).
    pub text: Range<usize>,
    pub close: Range<usize>,
    /// The `%%…%%` right after the closing marker, delimiters included.
    pub comment: Option<Range<usize>>,
    pub color: HighlightColor,
}

impl Annotation {
    /// The comment as the reader wrote it (`<br>` back to line breaks, trimmed); `None` without one.
    pub fn comment_text(&self, line: &str) -> Option<String> {
        let range = self.comment.clone()?;
        let inner = line.get(range.start + 2..range.end - 2)?;
        Some(decode_comment(inner))
    }

    /// The parts that are not drawn: the markers and the comment.
    pub fn hidden(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        [Some(self.open.clone()), Some(self.close.clone()), self.comment.clone()].into_iter().flatten()
    }
}

/// `\`-escaped at `index` (an odd number of backslashes right before it).
fn escaped(bytes: &[u8], index: usize) -> bool {
    bytes[..index].iter().rev().take_while(|byte| **byte == b'\\').count() % 2 == 1
}

/// End of the inline code span opening at `start` (a run of backticks), or `None` when it never closes.
fn code_span_end(line: &str, start: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    let run = bytes[start..].iter().take_while(|byte| **byte == b'`').count();
    let mut cursor = start + run;
    while cursor < bytes.len() {
        if bytes[cursor] == b'`' {
            let closing = bytes[cursor..].iter().take_while(|byte| **byte == b'`').count();
            if closing == run {
                return Some(cursor + closing);
            }
            cursor += closing;
        } else {
            cursor += 1;
        }
    }
    None
}

/// Constructs whose characters are never markers: inline code and inline math. Returns where one opening at `at`
/// ends.
fn literal_span_end(line: &str, at: usize) -> Option<usize> {
    match line.as_bytes()[at] {
        b'`' => code_span_end(line, at),
        b'$' | b'\\' => markdown::inline_math_at(line, at).map(|math| math.range.end),
        _ => None,
    }
}

/// The closing `==` of a highlight whose text starts at `from`.
fn closing_equals(line: &str, from: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut cursor = from;
    while cursor + 1 < bytes.len() {
        if let Some(end) = literal_span_end(line, cursor) {
            cursor = end;
            continue;
        }
        if bytes[cursor] == b'=' && bytes[cursor + 1] == b'=' {
            let before = line[..cursor].chars().next_back();
            if cursor > from && !escaped(bytes, cursor) && before.is_some_and(|ch| !ch.is_whitespace()) && bytes.get(cursor + 2) != Some(&b'=') {
                return Some(cursor);
            }
            cursor += bytes[cursor..].iter().take_while(|byte| **byte == b'=').count();
            continue;
        }
        cursor += line[cursor..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// The value of attribute `name` in an HTML tag's attribute text.
fn attribute<'a>(attributes: &'a str, name: &str) -> Option<&'a str> {
    let lower = attributes.to_ascii_lowercase();
    let mut search = 0;
    while let Some(relative) = lower[search..].find(name) {
        let at = search + relative;
        search = at + name.len();
        let boundary = at == 0 || !lower.as_bytes()[at - 1].is_ascii_alphanumeric() && lower.as_bytes()[at - 1] != b'-';
        let rest = attributes[search..].trim_start();
        if !boundary || !rest.starts_with('=') {
            continue;
        }
        let rest = rest[1..].trim_start();
        let (quote, body) = match rest.chars().next() {
            Some(quote @ ('"' | '\'')) => (Some(quote), &rest[1..]),
            _ => (None, rest),
        };
        let end = match quote {
            Some(quote) => body.find(quote).unwrap_or(body.len()),
            None => body.find(|ch: char| ch.is_whitespace() || ch == '>').unwrap_or(body.len()),
        };
        return Some(&body[..end]);
    }
    None
}

/// The colour a `<mark …>` tag's attributes ask for (yellow when they do not say).
fn mark_color(attributes: &str) -> HighlightColor {
    if let Some(class) = attribute(attributes, "class") {
        if let Some(color) = class.split_whitespace().find_map(|name| name.strip_prefix("ekphos-").and_then(HighlightColor::from_name)) {
            return color;
        }
    }
    if let Some(style) = attribute(attributes, "style") {
        for declaration in style.split(';') {
            let Some((property, value)) = declaration.split_once(':') else { continue };
            if matches!(property.trim().to_ascii_lowercase().as_str(), "background" | "background-color") {
                if let Some(color) = HighlightColor::from_css(value) {
                    return color;
                }
            }
        }
    }
    HighlightColor::Yellow
}

/// A `<mark …>` opening tag at `at`: its end and colour.
fn mark_open(line: &str, at: usize) -> Option<(usize, HighlightColor)> {
    let rest = &line[at..];
    if rest.len() < 6 || !rest[..5].eq_ignore_ascii_case("<mark") {
        return None;
    }
    let after = rest.as_bytes()[5];
    if after != b'>' && !after.is_ascii_whitespace() {
        return None;
    }
    let close = rest.find('>')?;
    Some((at + close + 1, mark_color(&rest[5..close])))
}

/// The `</mark>` closing a highlight whose text starts at `from`.
fn mark_close(line: &str, from: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut cursor = from;
    while cursor < bytes.len() {
        if let Some(end) = literal_span_end(line, cursor) {
            cursor = end;
            continue;
        }
        if bytes[cursor] == b'<' && line.get(cursor..cursor + 7).is_some_and(|tag| tag.eq_ignore_ascii_case("</mark>")) {
            return Some(cursor);
        }
        cursor += line[cursor..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// A highlight starting exactly at `at`.
fn annotation_at_byte(line: &str, at: usize) -> Option<Annotation> {
    let bytes = line.as_bytes();
    let (open, text_start, close, close_len, color) = if line[at..].starts_with("==") {
        let next = line[at + 2..].chars().next()?;
        if escaped(bytes, at) || (at > 0 && bytes[at - 1] == b'=') || next.is_whitespace() || next == '=' {
            return None;
        }
        let close = closing_equals(line, at + 2)?;
        (at..at + 2, at + 2, close, 2, HighlightColor::Yellow)
    } else {
        if escaped(bytes, at) {
            return None;
        }
        let (text_start, color) = mark_open(line, at)?;
        let close = mark_close(line, text_start)?;
        if close == text_start {
            return None;
        }
        (at..text_start, text_start, close, 7, color)
    };
    let close_end = close + close_len;
    let comment = line[close_end..].starts_with("%%").then(|| line[close_end + 2..].find("%%").map(|end| close_end..close_end + 2 + end + 2)).flatten();
    let end = comment.as_ref().map_or(close_end, |comment| comment.end);
    Some(Annotation { range: open.start..end, open, text: text_start..close, close: close..close_end, comment, color })
}

/// Whether `line` could hold a highlight at all (cheap: no parsing).
pub fn may_have_annotations(line: &str) -> bool {
    line.contains("==") || line.contains("<mark") || line.contains("<MARK") || line.contains("<Mark")
}

/// Every highlight on one line of prose, left to right.
pub fn line_annotations(line: &str) -> Vec<Annotation> {
    let mut found = Vec::new();
    if !may_have_annotations(line) {
        return found;
    }
    let bytes = line.as_bytes();
    let mut cursor = 0;
    while cursor < bytes.len() {
        if let Some(end) = literal_span_end(line, cursor) {
            cursor = end;
            continue;
        }
        if bytes[cursor] == b'\\' {
            cursor += 1 + line[cursor + 1..].chars().next().map_or(0, char::len_utf8);
            continue;
        }
        if matches!(bytes[cursor], b'=' | b'<') {
            if let Some(annotation) = annotation_at_byte(line, cursor) {
                cursor = annotation.range.end;
                found.push(annotation);
                continue;
            }
            if bytes[cursor] == b'=' {
                cursor += bytes[cursor..].iter().take_while(|byte| **byte == b'=').count();
                continue;
            }
        }
        cursor += line[cursor..].chars().next().map_or(1, char::len_utf8);
    }
    found
}

/// The highlight on `line` covering byte `byte` (its text, markers or comment).
pub fn annotation_covering(line: &str, byte: usize) -> Option<Annotation> {
    line_annotations(line).into_iter().find(|annotation| annotation.range.contains(&byte))
}

/// Byte offset of character column `col` in `line` (the end for columns past it).
pub fn byte_of_col(line: &str, col: usize) -> usize {
    line.char_indices().nth(col).map_or(line.len(), |(byte, _)| byte)
}

/// Character column of byte offset `byte`.
pub fn col_of_byte(line: &str, byte: usize) -> usize {
    line.get(..byte).map_or_else(|| line.chars().count(), |before| before.chars().count())
}

/// Comment text as stored: `<br>` for line breaks, `% %` for `%%`, without the `%%` delimiters.
pub fn encode_comment(text: &str) -> String {
    let text = text.trim().replace("\r\n", "\n");
    let mut encoded = text.split('\n').map(str::trim_end).collect::<Vec<_>>().join("<br>");
    while encoded.contains("%%") {
        encoded = encoded.replace("%%", "% %");
    }
    encoded
}

/// The reader's text of a stored comment.
pub fn decode_comment(stored: &str) -> String {
    stored.trim().replace("<br />", "\n").replace("<br/>", "\n").replace("<br>", "\n")
}

/// A drawn piece of a line with highlights: source bytes, and how they look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    /// Source text drawn as is, highlighted in a colour or not.
    Text { source: Range<usize>, highlight: Option<HighlightColor> },
    /// The comment marker drawn after a commented highlight; `comment` is the hidden `%%…%%`.
    Marker { comment: Range<usize>, color: HighlightColor },
}

/// How `line` is drawn once its markers and comments are hidden. A line without highlights is one plain piece.
pub fn pieces(line: &str) -> Vec<Piece> {
    pieces_of(line, &line_annotations(line))
}

pub fn pieces_of(line: &str, annotations: &[Annotation]) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut cursor = 0;
    let text = |out: &mut Vec<Piece>, source: Range<usize>, highlight| {
        if !source.is_empty() {
            out.push(Piece::Text { source, highlight });
        }
    };
    for annotation in annotations {
        text(&mut out, cursor..annotation.open.start, None);
        text(&mut out, annotation.text.clone(), Some(annotation.color));
        if let Some(comment) = annotation.comment.clone() {
            out.push(Piece::Marker { comment, color: annotation.color });
        }
        cursor = annotation.range.end;
    }
    text(&mut out, cursor..line.len(), None);
    out
}

/// The drawn text of `line`: highlights without their markers, comments as [`COMMENT_MARKER`].
pub fn visible_text(line: &str) -> String {
    let annotations = line_annotations(line);
    if annotations.is_empty() {
        return line.to_string();
    }
    pieces_of(line, &annotations)
        .into_iter()
        .map(|piece| match piece {
            Piece::Text { source, .. } => line[source].to_string(),
            Piece::Marker { .. } => COMMENT_MARKER.to_string(),
        })
        .collect()
}

/// The comment marker glyph: Material Design "comment-text" (U+F0188), present in kitty's bundled Symbols Nerd
/// Font Mono, one cell wide.
pub const COMMENT_MARKER: &str = "\u{f0188}";

/// Characters of `line` before character column `up_to` that are not drawn because they are highlight markers or
/// comments, less the comment markers drawn in their place.
pub fn hidden_chars_before(line: &str, up_to: usize) -> usize {
    let annotations = line_annotations(line);
    if annotations.is_empty() {
        return 0;
    }
    let limit = byte_of_col(line, up_to);
    let mut hidden = 0usize;
    let mut markers = 0usize;
    for annotation in &annotations {
        for range in annotation.hidden() {
            let end = range.end.min(limit);
            if end > range.start {
                hidden += line[range.start..end].chars().count();
            }
        }
        if annotation.comment.as_ref().is_some_and(|comment| comment.start < limit) {
            markers += 1;
        }
    }
    hidden.saturating_sub(markers)
}

/// A highlight's place in a document: its source line and the byte its opening marker starts at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocatedAnnotation {
    pub line: usize,
    pub annotation: Annotation,
}

/// Which lines of a document are prose that may carry highlights: not frontmatter, fenced code or display math.
pub fn prose_lines(lines: &[&str]) -> Vec<bool> {
    let mut prose = vec![true; lines.len()];
    let mut index = 0;
    if let Some(end) = markdown::frontmatter_end_in_lines(lines.iter().copied()) {
        for flag in prose.iter_mut().take(end + 1) {
            *flag = false;
        }
        index = end + 1;
    }
    let mut fence: Option<(u8, usize)> = None;
    let mut math = None;
    while index < lines.len() {
        let line = lines[index];
        let trimmed = line.trim_start();
        if let Some((marker, len)) = fence {
            prose[index] = false;
            let run = trimmed.bytes().take_while(|byte| *byte == marker).count();
            if run >= len && trimmed[run..].trim().is_empty() {
                fence = None;
            }
            index += 1;
            continue;
        }
        let ticks = trimmed.bytes().take_while(|byte| *byte == b'`').count();
        let tildes = trimmed.bytes().take_while(|byte| *byte == b'~').count();
        if ticks >= 3 || tildes >= 3 {
            prose[index] = false;
            fence = Some(if ticks >= 3 { (b'`', ticks) } else { (b'~', tildes) });
            index += 1;
            continue;
        }
        if math.is_some() || markdown::display_math_body(line).is_some() {
            prose[index] = false;
            if math.is_some() {
                markdown::update_display_math_block(&mut math, line, |_| false);
            }
            index += 1;
            continue;
        }
        if markdown::update_display_math_block(&mut math, line, |opening| markdown::find_display_math_closing_line(opening, lines.iter().copied().enumerate().skip(index + 1)).is_some()) {
            prose[index] = false;
        }
        index += 1;
    }
    prose
}

/// Every highlight of a document, in document order.
pub fn document_annotations(lines: &[&str]) -> Vec<LocatedAnnotation> {
    let prose = prose_lines(lines);
    lines.iter().enumerate().filter(|(index, _)| prose[*index]).flat_map(|(line, text)| line_annotations(text).into_iter().map(move |annotation| LocatedAnnotation { line, annotation })).collect()
}

/// Byte where the prose of a line starts, after quote markers, a callout's `[!type]`, a heading's `#`s, a list
/// marker and a task's checkbox.
pub fn prose_start(line: &str) -> usize {
    let bytes = line.as_bytes();
    let mut at = 0;
    loop {
        let spaces = bytes[at..].iter().take_while(|byte| matches!(byte, b' ' | b'\t')).count();
        if bytes.get(at + spaces) == Some(&b'>') {
            at += spaces + 1;
            if bytes.get(at) == Some(&b' ') {
                at += 1;
            }
            continue;
        }
        break;
    }
    if line[at..].starts_with("[!") {
        if let Some(close) = line[at..].find(']') {
            at += close + 1;
            if matches!(bytes.get(at), Some(b'+' | b'-')) {
                at += 1;
            }
        }
    }
    let rest = &line[at..];
    if let Some(heading) = markdown::heading(rest.trim_start()) {
        let hashes = rest.len() - rest.trim_start().len() + heading.level;
        at += hashes;
    } else if let Some(marker) = markdown::list_marker(rest) {
        at += marker.content_start;
        let rest = &line[at..];
        if rest.len() >= 4 && matches!(&rest[..4], "[ ] " | "[x] " | "[X] ") {
            at += 4;
        }
    }
    at + line[at..].len() - line[at..].trim_start().len()
}

/// The cells of a table row (`| a | b |`) as byte ranges of their trimmed text; `None` when `line` is not one.
fn table_cells(line: &str) -> Option<Vec<Range<usize>>> {
    let trimmed = line.trim();
    if trimmed.len() < 2 || !trimmed.starts_with('|') || !trimmed.ends_with('|') {
        return None;
    }
    let bytes = line.as_bytes();
    let start = line.len() - line.trim_start().len();
    let end = start + trimmed.len();
    let mut cells = Vec::new();
    let mut cell_start = start + 1;
    let mut cursor = start + 1;
    while cursor < end {
        if bytes[cursor] == b'`' {
            if let Some(code_end) = code_span_end(line, cursor).filter(|code_end| *code_end < end) {
                cursor = code_end;
                continue;
            }
        }
        if bytes[cursor] == b'|' && !escaped(bytes, cursor) {
            let cell = &line[cell_start..cursor];
            let lead = cell.len() - cell.trim_start().len();
            cells.push(cell_start + lead..cell_start + lead + cell.trim().len());
            cell_start = cursor + 1;
        }
        cursor += 1;
    }
    let is_separator = cells.iter().all(|cell| line[cell.clone()].chars().all(|ch| matches!(ch, '-' | ':' | ' ')));
    (!is_separator).then_some(cells)
}

/// Inline constructs a highlight must take whole or not touch: code, math, links, images, bare URLs.
fn atomic_spans(line: &str) -> Vec<Range<usize>> {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut cursor = 0;
    while cursor < bytes.len() {
        let end = match bytes[cursor] {
            b'`' | b'$' | b'\\' => literal_span_end(line, cursor),
            b'[' => markdown::wiki_link_at(line, cursor).map(|link| link.range.end).or_else(|| markdown::markdown_link_at(line, cursor).map(|link| link.range.end)),
            b'!' if line[cursor..].starts_with("![") => markdown::markdown_link_at(line, cursor).map(|link| link.range.end),
            b'h' => markdown::bare_url_len(line, cursor).map(|len| cursor + len),
            _ => None,
        };
        match end {
            Some(end) if end > cursor => {
                spans.push(cursor..end);
                cursor = end;
            }
            _ => cursor += line[cursor..].chars().next().map_or(1, char::len_utf8),
        }
    }
    spans
}

/// Emphasis pairs (`**x**`, `__x__`, `~~x~~`, `*x*`, `_x_`) as `(whole, inner)` byte ranges.
fn emphasis_pairs(line: &str, atomic: &[Range<usize>]) -> Vec<(Range<usize>, Range<usize>)> {
    let bytes = line.as_bytes();
    let mut pairs = Vec::new();
    let mut cursor = 0;
    let in_atomic = |at: usize| atomic.iter().find(|span| span.contains(&at)).map(|span| span.end);
    while cursor < bytes.len() {
        if let Some(end) = in_atomic(cursor) {
            cursor = end;
            continue;
        }
        let marker = bytes[cursor];
        if !matches!(marker, b'*' | b'_' | b'~') || escaped(bytes, cursor) {
            cursor += 1;
            continue;
        }
        let double = bytes.get(cursor + 1) == Some(&marker);
        if marker == b'~' && !double {
            cursor += 1;
            continue;
        }
        let len = if double { 2 } else { 1 };
        let mut search = cursor + len;
        let mut found = None;
        while search + len <= bytes.len() {
            if let Some(end) = in_atomic(search) {
                search = end;
                continue;
            }
            let matches = bytes[search] == marker && (len == 1 || bytes.get(search + 1) == Some(&marker)) && (len == 2 || bytes.get(search + 1) != Some(&marker));
            if matches && search > cursor + len {
                found = Some(search);
                break;
            }
            search += 1;
        }
        match found {
            Some(close) => {
                pairs.push((cursor..close + len, cursor + len..close));
                cursor = close + len;
            }
            None => cursor += len,
        }
    }
    pairs
}

/// One highlight to write into a line: the byte range it covers once grown to whole constructs.
struct Segment {
    range: Range<usize>,
}

/// Grow `range` (bytes of `line`) so it neither splits an inline construct nor half-covers an emphasis pair or an
/// existing highlight, then trim whitespace. `None` when nothing highlightable is left or it lies inside code.
fn settle_segment(line: &str, mut range: Range<usize>, annotations: &[Annotation], atomic: &[Range<usize>], pairs: &[(Range<usize>, Range<usize>)]) -> Option<Segment> {
    let overlaps = |a: &Range<usize>, b: &Range<usize>| a.start < b.end && b.start < a.end;
    if atomic.iter().any(|span| span.start < range.start && range.end <= span.end && line[span.clone()].starts_with('`')) && !annotations.iter().any(|annotation| overlaps(&annotation.range, &range)) {
        return None;
    }
    loop {
        let before = range.clone();
        for annotation in annotations {
            if overlaps(&annotation.range, &range) {
                range = range.start.min(annotation.range.start)..range.end.max(annotation.range.end);
            }
        }
        for span in atomic {
            if overlaps(span, &range) {
                range = range.start.min(span.start)..range.end.max(span.end);
            }
        }
        for (whole, inner) in pairs {
            let inside = inner.start <= range.start && range.end <= inner.end;
            if overlaps(whole, &range) && !inside {
                range = range.start.min(whole.start)..range.end.max(whole.end);
            }
        }
        if range == before {
            break;
        }
    }
    let text = &line[range.clone()];
    let start = range.start + (text.len() - text.trim_start().len());
    let end = range.start + text.trim_end().len();
    (start < end).then_some(Segment { range: start..end })
}

/// The highlightable byte ranges of `line` between character columns `from` and `to` (end exclusive).
fn line_segments(line: &str, from: usize, to: usize) -> Vec<Segment> {
    let (from, to) = (byte_of_col(line, from), byte_of_col(line, to));
    if from >= to {
        return Vec::new();
    }
    let annotations = line_annotations(line);
    let atomic = atomic_spans(line);
    let pairs = emphasis_pairs(line, &atomic);
    let candidates: Vec<Range<usize>> = match table_cells(line) {
        Some(cells) => cells.into_iter().filter_map(|cell| (cell.start.max(from) < cell.end.min(to)).then(|| cell.start.max(from)..cell.end.min(to))).collect(),
        None => {
            let start = from.max(prose_start(line));
            (start < to).then_some(start..to).into_iter().collect()
        }
    };
    let mut segments: Vec<Segment> = candidates.into_iter().filter_map(|range| settle_segment(line, range, &annotations, &atomic, &pairs)).collect();
    segments.dedup_by(|later, earlier| {
        if later.range.start < earlier.range.end {
            earlier.range.end = earlier.range.end.max(later.range.end);
            true
        } else {
            false
        }
    });
    segments
}

/// Lines `first..=last` of a document replaced by `lines`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineEdit {
    pub first: usize,
    pub last: usize,
    pub lines: Vec<String>,
}

impl LineEdit {
    /// The replacement as one text (lines joined by `\n`).
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }
}

/// Write the highlight into `line` over `range` (comment `comment`), unwrapping the highlights inside it.
fn wrap_segment(line: &str, range: Range<usize>, color: HighlightColor, comment: Option<&str>) -> String {
    let mut inner = String::new();
    let mut cursor = range.start;
    for annotation in line_annotations(line).into_iter().filter(|annotation| range.start <= annotation.range.start && annotation.range.end <= range.end) {
        inner.push_str(&line[cursor..annotation.open.start]);
        inner.push_str(&line[annotation.text.clone()]);
        cursor = annotation.range.end;
    }
    inner.push_str(&line[cursor..range.end]);
    let (open, close) = color.markers();
    let mut out = String::with_capacity(line.len() + open.len() + close.len() + 8);
    out.push_str(&line[..range.start]);
    out.push_str(&open);
    out.push_str(&inner);
    out.push_str(close);
    if let Some(comment) = comment.map(encode_comment).filter(|comment| !comment.is_empty()) {
        out.push_str("%%");
        out.push_str(&comment);
        out.push_str("%%");
    }
    out.push_str(&line[range.end..]);
    out
}

/// Highlight the selection from `(line, col)` `start` to `end` (character columns, `end` exclusive) of the
/// document `lines` in `color`, with `comment` on the last highlight. Comments of highlights the selection swallows
/// are kept (joined before the new one). `None` when nothing in the selection can be highlighted (code, blank lines).
pub fn highlight_selection(lines: &[&str], start: (usize, usize), end: (usize, usize), color: HighlightColor, comment: Option<&str>) -> Option<LineEdit> {
    let ((first, first_col), (last, last_col)) = if start <= end { (start, end) } else { (end, start) };
    if first >= lines.len() {
        return None;
    }
    let last = last.min(lines.len() - 1);
    let prose = prose_lines(lines);
    let mut planned: Vec<(usize, Vec<Segment>)> = Vec::new();
    for (line_index, prose_line) in prose.iter().enumerate().take(last + 1).skip(first) {
        if !prose_line {
            continue;
        }
        let text = lines[line_index];
        let from = if line_index == first { first_col } else { 0 };
        let to = if line_index == last { last_col } else { usize::MAX };
        let segments = line_segments(text, from, to.min(text.chars().count()));
        if !segments.is_empty() {
            planned.push((line_index, segments));
        }
    }
    let edit_first = planned.first().map(|(line, _)| *line)?;
    let final_line = planned.last().map(|(line, _)| *line)?;
    let mut comments: Vec<String> = planned
        .iter()
        .flat_map(|(line_index, segments)| {
            let text = lines[*line_index];
            let annotations = line_annotations(text);
            segments.iter().flat_map(move |segment| annotations.clone().into_iter().filter(|annotation| segment.range.start <= annotation.range.start && annotation.range.end <= segment.range.end).filter_map(|annotation| annotation.comment_text(text))).collect::<Vec<_>>()
        })
        .filter(|text| !text.is_empty())
        .collect();
    if let Some(comment) = comment.map(str::trim).filter(|comment| !comment.is_empty()) {
        comments.push(comment.to_string());
    }
    let comment = (!comments.is_empty()).then(|| comments.join("\n"));
    let mut out: Vec<String> = (edit_first..=final_line).map(|line| lines[line].to_string()).collect();
    for (line_index, segments) in &planned {
        let mut text = lines[*line_index].to_string();
        for (index, segment) in segments.iter().enumerate().rev() {
            let is_final = *line_index == final_line && index + 1 == segments.len();
            text = wrap_segment(&text, segment.range.clone(), color, if is_final { comment.as_deref() } else { None });
        }
        out[line_index - edit_first] = text;
    }
    Some(LineEdit { first: edit_first, last: final_line, lines: out })
}

/// Whether [`highlight_selection`] would highlight anything.
pub fn can_highlight(lines: &[&str], start: (usize, usize), end: (usize, usize)) -> bool {
    highlight_selection(lines, start, end, HighlightColor::Yellow, None).is_some()
}

/// `line` with `annotation`'s comment set to `comment` (`None` or blank removes it).
pub fn set_comment(line: &str, annotation: &Annotation, comment: Option<&str>) -> String {
    let encoded = comment.map(encode_comment).filter(|comment| !comment.is_empty());
    let replace = annotation.comment.clone().unwrap_or(annotation.close.end..annotation.close.end);
    let mut out = String::with_capacity(line.len() + encoded.as_ref().map_or(0, |comment| comment.len() + 4));
    out.push_str(&line[..replace.start]);
    if let Some(encoded) = encoded {
        out.push_str("%%");
        out.push_str(&encoded);
        out.push_str("%%");
    }
    out.push_str(&line[replace.end..]);
    out
}

/// `line` with `annotation` in `color`.
pub fn set_color(line: &str, annotation: &Annotation, color: HighlightColor) -> String {
    let (open, close) = color.markers();
    format!("{}{}{}{}{}", &line[..annotation.open.start], open, &line[annotation.text.clone()], close, &line[annotation.close.end..])
}

/// `line` without `annotation`: markers and comment removed, the text kept.
pub fn remove_annotation(line: &str, annotation: &Annotation) -> String {
    format!("{}{}{}", &line[..annotation.open.start], &line[annotation.text.clone()], &line[annotation.range.end..])
}

/// Relative luminance of an sRGB colour (WCAG).
fn luminance((r, g, b): (u8, u8, u8)) -> f64 {
    let channel = |value: u8| {
        let value = f64::from(value) / 255.0;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
}

fn contrast(a: (u8, u8, u8), b: (u8, u8, u8)) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// The background a highlight is drawn with on a pane of `background` behind text of `foreground`: the palette
/// colour blended into the pane as strongly as it can be while the text keeps a 4.5:1 contrast (at least a faint
/// tint). Non-RGB theme colours fall back to a dark pane with light text.
pub fn highlight_background(color: HighlightColor, background: Option<(u8, u8, u8)>, foreground: Option<(u8, u8, u8)>) -> Color {
    let background = background.unwrap_or((24, 24, 32));
    let foreground = foreground.unwrap_or(if luminance(background) < 0.4 { (230, 230, 230) } else { (20, 20, 20) });
    let target = color.rgb();
    let blend = |amount: f64| {
        let mix = |from: u8, to: u8| (f64::from(from) + (f64::from(to) - f64::from(from)) * amount).round() as u8;
        (mix(background.0, target.0), mix(background.1, target.1), mix(background.2, target.2))
    };
    let mut amount = 0.9;
    while amount > 0.2 && contrast(blend(amount), foreground) < 4.5 {
        amount -= 0.05;
    }
    let (r, g, b) = blend(amount);
    Color::Rgb(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(line: &str) -> Vec<&str> {
        line_annotations(line).into_iter().map(|annotation| &line[annotation.text]).collect()
    }

    #[test]
    fn equals_highlights_are_found_with_their_markers() {
        let line = "a ==bright== b";
        let found = line_annotations(line);
        assert_eq!(found.len(), 1);
        let annotation = &found[0];
        assert_eq!((&line[annotation.open.clone()], &line[annotation.text.clone()], &line[annotation.close.clone()]), ("==", "bright", "=="));
        assert_eq!(annotation.color, HighlightColor::Yellow);
        assert_eq!(annotation.comment, None);
        assert_eq!(&line[annotation.range.clone()], "==bright==");
    }

    #[test]
    fn mark_tags_in_both_forms_carry_their_colour() {
        assert_eq!(line_annotations("<mark>plain</mark>")[0].color, HighlightColor::Yellow);
        assert_eq!(line_annotations("<mark class=\"ekphos-green\">g</mark>")[0].color, HighlightColor::Green);
        assert_eq!(line_annotations("<mark style=\"background:#9ccfff\">b</mark>")[0].color, HighlightColor::Blue);
        assert_eq!(line_annotations("<mark style=\"background-color: #FFB8EBA6;\">p</mark>")[0].color, HighlightColor::Pink, "Obsidian's pink with alpha maps to pink");
        assert_eq!(line_annotations("<MARK style='background: violet'>v</MARK>")[0].color, HighlightColor::Purple);
        for color in HighlightColor::ALL {
            let (open, close) = color.markers();
            let line = format!("x {open}word{close} y");
            let found = line_annotations(&line);
            assert_eq!((found.len(), found[0].color), (1, color), "{line}");
            assert_eq!(&line[found[0].text.clone()], "word");
        }
        assert!(line_annotations("<marker>no</marker>").is_empty());
    }

    #[test]
    fn a_comment_right_after_the_marker_belongs_to_the_highlight() {
        let line = "see ==this==%%why it matters<br>second line%% then";
        let annotation = &line_annotations(line)[0];
        assert_eq!(annotation.comment_text(line).as_deref(), Some("why it matters\nsecond line"));
        assert_eq!(&line[annotation.range.clone()], "==this==%%why it matters<br>second line%%");
        let spaced = line_annotations("==this== %%not attached%%");
        assert_eq!(spaced[0].comment, None, "a comment must follow the marker directly");
        let unclosed = line_annotations("==this==%%never closed");
        assert_eq!(unclosed[0].comment, None);
        let mark = "<mark style=\"background:#a8e6a1\">t</mark>%%c%%";
        assert_eq!(line_annotations(mark)[0].comment_text(mark).as_deref(), Some("c"));
    }

    #[test]
    fn escaped_unbalanced_and_code_markers_stay_literal() {
        assert!(texts(r"\==not== a highlight").is_empty());
        assert!(texts("==never closed").is_empty());
        assert!(texts("a == b and c == d").is_empty(), "markers next to spaces are comparisons");
        assert!(texts("`==code==` only").is_empty());
        assert!(texts("$a==b==c$").is_empty(), "inline math is literal");
        assert!(texts("=== heading-ish ===").is_empty());
        assert!(texts("<mark>unclosed").is_empty());
        assert_eq!(texts("`==x==` and ==y=="), ["y"]);
        assert_eq!(texts("==a== and ==b=="), ["a", "b"]);
    }

    #[test]
    fn inline_markup_nests_inside_highlights() {
        assert_eq!(texts("==**bold** and *it* `c`=="), ["**bold** and *it* `c`"]);
        assert_eq!(texts("==a `==` b=="), ["a `==` b"], "a code span inside the highlight hides its ==");
        assert_eq!(texts("**==inner==**"), ["inner"]);
        assert_eq!(texts("<mark>[[Wiki]] and [l](http://x.test)</mark>"), ["[[Wiki]] and [l](http://x.test)"]);
    }

    #[test]
    fn pieces_hide_markers_and_put_a_marker_for_comments() {
        let line = "a ==b==%%c%% d";
        assert_eq!(pieces(line), [Piece::Text { source: 0..2, highlight: None }, Piece::Text { source: 4..5, highlight: Some(HighlightColor::Yellow) }, Piece::Marker { comment: 7..12, color: HighlightColor::Yellow }, Piece::Text { source: 12..14, highlight: None }]);
        assert_eq!(visible_text(line), format!("a b{COMMENT_MARKER} d"));
        assert_eq!(visible_text("plain"), "plain");
        assert_eq!(hidden_chars_before(line, 0), 0);
        assert_eq!(hidden_chars_before(line, 4), 2, "the opening ==");
        assert_eq!(hidden_chars_before(line, 14), 4 + 5 - 1, "markers and comment, less the drawn marker");
    }

    #[test]
    fn document_annotations_skip_code_frontmatter_and_math() {
        let doc = ["---", "t: ==no==", "---", "==one==", "```", "==no==", "```", "$$", "==no==", "$$", "- ==two==%%c%%"];
        let found = document_annotations(&doc);
        assert_eq!(found.iter().map(|located| located.line).collect::<Vec<_>>(), [3, 10]);
        assert_eq!(found[1].annotation.comment_text(doc[10]).as_deref(), Some("c"));
    }

    fn apply(doc: &[&str], start: (usize, usize), end: (usize, usize), color: HighlightColor, comment: Option<&str>) -> Vec<String> {
        let edit = highlight_selection(doc, start, end, color, comment).expect("highlightable");
        let mut lines: Vec<String> = doc.iter().map(|line| line.to_string()).collect();
        lines.splice(edit.first..=edit.last, edit.lines);
        lines
    }

    #[test]
    fn highlighting_a_word_writes_equals_and_other_colours_write_mark() {
        assert_eq!(apply(&["say hello world"], (0, 4), (0, 9), HighlightColor::Yellow, None), ["say ==hello== world"]);
        assert_eq!(apply(&["say hello world"], (0, 4), (0, 9), HighlightColor::Green, Some("hi")), ["say <mark style=\"background:#a8e6a1\">hello</mark>%%hi%% world"]);
        assert_eq!(apply(&["say hello world"], (0, 3), (0, 10), HighlightColor::Yellow, None), ["say ==hello== world"], "surrounding spaces are trimmed");
    }

    #[test]
    fn block_prefixes_stay_outside_the_highlight() {
        assert_eq!(apply(&["# Title here"], (0, 0), (0, 12), HighlightColor::Yellow, None), ["# ==Title here=="]);
        assert_eq!(apply(&["- [ ] task text"], (0, 0), (0, 15), HighlightColor::Yellow, None), ["- [ ] ==task text=="]);
        assert_eq!(apply(&["> quoted"], (0, 0), (0, 8), HighlightColor::Yellow, None), ["> ==quoted=="]);
        assert_eq!(apply(&["1. item"], (0, 0), (0, 7), HighlightColor::Yellow, None), ["1. ==item=="]);
    }

    #[test]
    fn a_multi_line_selection_makes_one_highlight_per_line_with_the_comment_on_the_last() {
        let doc = ["first para", "", "second para", "third"];
        assert_eq!(apply(&doc, (0, 6), (2, 6), HighlightColor::Yellow, Some("note")), ["first ==para==", "", "==second==%%note%% para", "third"]);
    }

    #[test]
    fn table_cells_are_highlighted_separately() {
        let doc = ["| a cell | b cell |"];
        assert_eq!(apply(&doc, (0, 0), (0, 19), HighlightColor::Yellow, None), ["| ==a cell== | ==b cell== |"]);
        assert_eq!(apply(&doc, (0, 4), (0, 8), HighlightColor::Yellow, None), ["| a ==cell== | b cell |"]);
    }

    #[test]
    fn selections_grow_to_whole_constructs() {
        assert_eq!(apply(&["a **bold** b"], (0, 3), (0, 7), HighlightColor::Yellow, None), ["a ==**bold**== b"], "half a pair takes the pair");
        assert_eq!(apply(&["a **bold text** b"], (0, 4), (0, 8), HighlightColor::Yellow, None), ["a **==bold== text** b"], "inside a pair stays inside");
        assert_eq!(apply(&["see [link](http://x.test) now"], (0, 5), (0, 8), HighlightColor::Yellow, None), ["see ==[link](http://x.test)== now"]);
        assert_eq!(apply(&["an ==old==%%keep%% word"], (0, 0), (0, 23), HighlightColor::Blue, Some("new")), ["<mark style=\"background:#9ccfff\">an old word</mark>%%keep<br>new%%"], "a swallowed highlight's comment is kept");
    }

    #[test]
    fn code_is_not_highlightable() {
        assert!(!can_highlight(&["```", "code", "```"], (1, 0), (1, 4)));
        assert!(!can_highlight(&["a `code span` b"], (0, 4), (0, 8)), "inside inline code");
        assert!(can_highlight(&["a `code span` b"], (0, 0), (0, 15)), "around it is fine");
        assert!(!can_highlight(&["", "   "], (0, 0), (1, 3)), "blank lines");
    }

    #[test]
    fn comments_can_be_edited_and_highlights_recoloured_or_removed() {
        let line = "a ==b==%%old%% c";
        let annotation = &line_annotations(line)[0];
        assert_eq!(set_comment(line, annotation, Some("new\nlines")), "a ==b==%%new<br>lines%% c");
        assert_eq!(set_comment(line, annotation, None), "a ==b== c");
        assert_eq!(set_comment("a ==b== c", &line_annotations("a ==b== c")[0], Some("x %% y")), "a ==b==%%x % % y%% c");
        assert_eq!(set_color(line, annotation, HighlightColor::Purple), "a <mark style=\"background:#d0b0ff\">b</mark>%%old%% c");
        assert_eq!(remove_annotation(line, annotation), "a b c");
    }

    #[test]
    fn highlight_backgrounds_keep_the_text_readable() {
        let dark_bg = Some((20, 20, 28));
        let light_fg = Some((230, 230, 230));
        for color in HighlightColor::ALL {
            let Color::Rgb(r, g, b) = highlight_background(color, dark_bg, light_fg) else { panic!("rgb") };
            assert!(contrast((r, g, b), (230, 230, 230)) >= 4.5, "{color:?} on dark");
            let Color::Rgb(r, g, b) = highlight_background(color, Some((250, 250, 250)), Some((30, 30, 30))) else { panic!("rgb") };
            assert!(contrast((r, g, b), (30, 30, 30)) >= 4.5, "{color:?} on light");
            assert_ne!((r, g, b), (250, 250, 250), "still visibly tinted");
        }
    }
}
