//! The `Name.design.md` file format.
//!
//! ````text
//! ```asciiflow            (or ```asciiflow ascii for a pure-ASCII drawing)
//! ┌──────┐
//! │ grid │                (plain text; trailing spaces trimmed per line)
//! └──────┘
//! ```
//!
//! Documentation: any Markdown, kept byte-for-byte.
//! ````
//!
//! The drawing is the first block of the note (blank lines or YAML frontmatter may precede it and are
//! kept verbatim). One blank line after the closing fence separates it from the documentation; everything
//! after that line is the documentation, untouched by a drawing-only save. The fence grows beyond three
//! backticks if the drawing itself contains a backtick run at the start of a line. A Markdown file with no
//! leading `asciiflow` block reads as an empty drawing whose documentation is the whole file.

/// The info string that marks the drawing block.
pub const INFO: &str = "asciiflow";
/// Info-string flag for a pure-ASCII drawing.
pub const ASCII_FLAG: &str = "ascii";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignFile {
    /// Text before the opening fence (frontmatter / blank lines), verbatim.
    pub prefix: String,
    /// The drawing's text (the fence body, lines joined by `\n`, no final newline).
    pub drawing: String,
    /// The drawing is stored as pure ASCII.
    pub ascii: bool,
    /// The documentation, byte-for-byte.
    pub documentation: String,
}

impl Default for DesignFile {
    fn default() -> Self {
        Self { prefix: String::new(), drawing: String::new(), ascii: false, documentation: String::new() }
    }
}

/// Split `source` into lines keeping their terminators.
fn lines_with_endings(source: &str) -> impl Iterator<Item = &str> {
    source.split_inclusive('\n')
}

fn strip_eol(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

/// Length in bytes of a leading YAML frontmatter block (`---` … `---`), if `source` starts with one.
fn frontmatter_len(source: &str) -> usize {
    let mut lines = lines_with_endings(source);
    let Some(first) = lines.next() else { return 0 };
    if strip_eol(first) != "---" {
        return 0;
    }
    let mut length = first.len();
    for line in lines {
        length += line.len();
        if matches!(strip_eol(line), "---" | "...") {
            return length;
        }
    }
    0
}

pub fn parse(source: &str) -> DesignFile {
    let fallback = || DesignFile { documentation: source.to_string(), ..DesignFile::default() };
    let mut offset = frontmatter_len(source);
    // Blank lines before the block are part of the prefix.
    for line in lines_with_endings(&source[offset..]) {
        if strip_eol(line).trim().is_empty() && line.ends_with('\n') {
            offset += line.len();
        } else {
            break;
        }
    }
    let prefix = &source[..offset];
    let rest = &source[offset..];
    let mut lines = lines_with_endings(rest);
    let Some(opening) = lines.next() else { return fallback() };
    let opening_text = strip_eol(opening);
    let fence_len = opening_text.chars().take_while(|&c| c == '`').count();
    if fence_len < 3 {
        return fallback();
    }
    let mut info = opening_text[fence_len..].split_whitespace();
    if info.next() != Some(INFO) {
        return fallback();
    }
    let ascii = info.any(|word| word == ASCII_FLAG);
    let mut consumed = opening.len();
    let mut body = Vec::new();
    let mut closed = false;
    for line in lines.by_ref() {
        consumed += line.len();
        let text = strip_eol(line);
        let ticks = text.chars().take_while(|&c| c == '`').count();
        if ticks >= fence_len && text[ticks..].trim().is_empty() {
            closed = true;
            break;
        }
        body.push(text.trim_end());
    }
    if !closed {
        return fallback();
    }
    while body.last().is_some_and(|line| line.is_empty()) {
        body.pop();
    }
    let mut documentation = &rest[consumed..];
    // The single blank separator line belongs to the format, not the documentation.
    if let Some(first) = lines_with_endings(documentation).next() {
        if strip_eol(first).is_empty() && first.ends_with('\n') {
            documentation = &documentation[first.len()..];
        }
    }
    DesignFile { prefix: prefix.to_string(), drawing: body.join("\n"), ascii, documentation: documentation.to_string() }
}

pub fn serialize(file: &DesignFile) -> String {
    let longest_run = file.drawing.lines().map(|line| line.chars().take_while(|&c| c == '`').count()).max().unwrap_or(0);
    let fence = "`".repeat(longest_run.max(2) + 1);
    let mut out = String::with_capacity(file.prefix.len() + file.drawing.len() + file.documentation.len() + 32);
    out.push_str(&file.prefix);
    out.push_str(&fence);
    out.push_str(INFO);
    if file.ascii {
        out.push(' ');
        out.push_str(ASCII_FLAG);
    }
    out.push('\n');
    for line in file.drawing.lines() {
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out.push_str(&fence);
    out.push('\n');
    out.push('\n');
    out.push_str(&file.documentation);
    out
}

/// The contents of a new design file.
pub fn new_file_contents() -> String {
    serialize(&DesignFile::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documentation_round_trips_byte_for_byte() {
        let source = "```asciiflow\n┌─┐\n└─┘\n```\n\n# Docs\r\n\n  trailing  \n\n\n";
        let file = parse(source);
        assert_eq!(file.drawing, "┌─┐\n└─┘");
        assert_eq!(file.documentation, "# Docs\r\n\n  trailing  \n\n\n");
        assert_eq!(serialize(&file), source);
        let edited = DesignFile { drawing: "x".into(), ..file.clone() };
        assert_eq!(parse(&serialize(&edited)).documentation, file.documentation);
    }

    #[test]
    fn drawing_lines_are_right_trimmed_and_trailing_blank_rows_dropped() {
        let file = parse("```asciiflow\nab   \n  c \t\n\n\n```\nDocs");
        assert_eq!(file.drawing, "ab\n  c");
        assert_eq!(file.documentation, "Docs");
        assert_eq!(serialize(&file), "```asciiflow\nab\n  c\n```\n\nDocs");
    }

    #[test]
    fn ascii_flag_frontmatter_and_long_fences() {
        let file = parse("---\ntags: [x]\n---\n\n````asciiflow ascii\n```\n````\n\nDoc");
        assert!(file.ascii);
        assert_eq!(file.prefix, "---\ntags: [x]\n---\n\n");
        assert_eq!(file.drawing, "```");
        assert_eq!(serialize(&file), "---\ntags: [x]\n---\n\n````asciiflow ascii\n```\n````\n\nDoc");
    }

    #[test]
    fn plain_markdown_is_all_documentation() {
        let file = parse("# Just notes\n```rust\nfn a() {}\n```\n");
        assert_eq!(file.drawing, "");
        assert_eq!(file.documentation, "# Just notes\n```rust\nfn a() {}\n```\n");
        assert!(serialize(&file).ends_with("```\n\n# Just notes\n```rust\nfn a() {}\n```\n"));
        assert_eq!(parse("```asciiflow\nunclosed").documentation, "```asciiflow\nunclosed");
        assert_eq!(new_file_contents(), "```asciiflow\n```\n\n");
    }
}
