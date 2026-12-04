//! "Healing" of unfinished display math for previews, so a construct still being typed renders as if it
//! were closed. Healing only ever APPENDS synthetic closers to a temporary copy; the source is untouched.
//!
//! Ported from `heal_streaming_display_math` in gakonst/ratatex (`src/markdown.rs`, MIT License,
//! Copyright (c) 2026 Georgios Konstantopoulos): the scanner idea and closer set are theirs; this version
//! drops ratatex's fenced-code tracking (callers hand it a single math block) and adds [`heal_tex`] for a
//! math body whose outer delimiters are already known.
use std::borrow::Cow;
use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Closer {
    Dollars,
    Brackets,
    Environment(String),
    Group,
    Left,
}

impl Closer {
    fn write_to(&self, output: &mut String) {
        match self {
            Self::Dollars => output.push_str("$$"),
            Self::Brackets => output.push_str(r"\]"),
            Self::Environment(name) => {
                let _ = writeln!(output, "\\end{{{name}}}");
            }
            Self::Group => output.push('}'),
            Self::Left => output.push_str(r"\right."),
        }
    }
}

/// Complete a trailing, still-open display-math region (`$$`, `\[`, or a display environment such as
/// `\begin{align}`) by appending the closers it lacks: TeX groups, `\left` delimiters, environments and the
/// outer delimiter. Borrows `source` when nothing is open.
pub fn heal_streaming_display_math(source: &str) -> Cow<'_, str> {
    let closers = scan(source, Vec::new());
    finish(source, &closers)
}

/// Balance a display-math BODY (the text between its delimiters): close unbalanced `{`, `\left` and
/// `\begin{…}`. Borrows `body` when it is already balanced.
pub fn heal_tex(body: &str) -> Cow<'_, str> {
    let closers = scan(body, vec![Closer::Dollars]);
    let inner = closers.get(1..).unwrap_or_default();
    finish(body, inner)
}

fn finish<'a>(source: &'a str, closers: &[Closer]) -> Cow<'a, str> {
    if closers.is_empty() {
        return Cow::Borrowed(source);
    }
    let mut healed = String::with_capacity(source.len() + closers.len() * 16 + 1);
    healed.push_str(source);
    healed.push('\n');
    for closer in closers.iter().rev() {
        closer.write_to(&mut healed);
    }
    Cow::Owned(healed)
}

fn scan(source: &str, mut closers: Vec<Closer>) -> Vec<Closer> {
    let mut cursor = 0;
    while cursor < source.len() {
        if let Some(end) = inline_code_end(source, cursor) {
            cursor = end;
            continue;
        }
        if let Some(next) = advance(source, cursor, &mut closers) {
            cursor = next;
            continue;
        }
        cursor += source[cursor..].chars().next().map_or(1, char::len_utf8);
    }
    closers
}

/// A backtick code span starting at `cursor` (math inside it is not math): the byte after its closing run.
fn inline_code_end(source: &str, cursor: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    if bytes[cursor] != b'`' || is_escaped(source, cursor) {
        return None;
    }
    let run = bytes[cursor..].iter().take_while(|byte| **byte == b'`').count();
    let fence = &source[cursor..cursor + run];
    let mut search = cursor + run;
    while let Some(found) = source[search..].find(fence) {
        let at = search + found;
        let len = bytes[at..].iter().take_while(|byte| **byte == b'`').count();
        if len == run {
            return Some(at + run);
        }
        search = at + len;
    }
    None
}

fn advance(source: &str, cursor: usize, closers: &mut Vec<Closer>) -> Option<usize> {
    let rest = &source[cursor..];
    let escaped = || is_escaped(source, cursor);
    if closers.is_empty() {
        if rest.starts_with("$$") && !escaped() {
            closers.push(Closer::Dollars);
            return Some(cursor + 2);
        }
        if rest.starts_with(r"\[") && !escaped() {
            closers.push(Closer::Brackets);
            return Some(cursor + 2);
        }
        if rest.starts_with(r"\begin{") && !escaped() {
            if let Some((name, end)) = environment(source, cursor, r"\begin{") {
                if is_display_environment(name) {
                    closers.push(Closer::Environment(name.to_owned()));
                    return Some(end);
                }
            }
        }
        return None;
    }
    if closers.len() == 1 && closers[0] == Closer::Dollars && rest.starts_with("$$") && !escaped() {
        closers.clear();
        return Some(cursor + 2);
    }
    if closers.len() == 1 && closers[0] == Closer::Brackets && rest.starts_with(r"\]") && !escaped() {
        closers.clear();
        return Some(cursor + 2);
    }
    if rest.starts_with(r"\begin{") && !escaped() {
        if let Some((name, end)) = environment(source, cursor, r"\begin{") {
            closers.push(Closer::Environment(name.to_owned()));
            return Some(end);
        }
    }
    if rest.starts_with(r"\end{") && !escaped() {
        if let Some((name, end)) = environment(source, cursor, r"\end{") {
            if closers.last().is_some_and(|closer| matches!(closer, Closer::Environment(open) if open == name)) {
                closers.pop();
                return Some(end);
            }
        }
    }
    if rest.starts_with(r"\left") && command_ends_at(source, cursor + 5) && !escaped() {
        closers.push(Closer::Left);
        return Some(cursor + 5);
    }
    if rest.starts_with(r"\right") && command_ends_at(source, cursor + 6) && !escaped() && closers.last() == Some(&Closer::Left) {
        closers.pop();
        return Some(cursor + 6);
    }
    let byte = source.as_bytes()[cursor];
    if byte == b'{' && !escaped() {
        closers.push(Closer::Group);
        return Some(cursor + 1);
    }
    if byte == b'}' && !escaped() && closers.last() == Some(&Closer::Group) {
        closers.pop();
        return Some(cursor + 1);
    }
    None
}

fn environment<'a>(source: &'a str, start: usize, opener: &str) -> Option<(&'a str, usize)> {
    let name_start = start + opener.len();
    let close = source[name_start..].find('}')? + name_start;
    let name = &source[name_start..close];
    (!name.is_empty()).then_some((name, close + 1))
}

fn command_ends_at(source: &str, end: usize) -> bool {
    source.get(end..).and_then(|rest| rest.chars().next()).is_none_or(|character| !character.is_ascii_alphabetic())
}

fn is_display_environment(name: &str) -> bool {
    matches!(name, "align" | "align*" | "alignat" | "alignat*" | "displaymath" | "equation" | "equation*" | "flalign" | "flalign*" | "gather" | "gather*" | "multline" | "multline*")
}

fn is_escaped(source: &str, index: usize) -> bool {
    source[..index].bytes().rev().take_while(|byte| *byte == b'\\').count() % 2 == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heals_nested_constructs_in_an_open_display() {
        let healed = heal_streaming_display_math("\\[\n\\begin{aligned}\nx&=\\left(\\frac{1}{2");
        assert_eq!(healed, "\\[\n\\begin{aligned}\nx&=\\left(\\frac{1}{2\n}\\right.\\end{aligned}\n\\]");
    }

    #[test]
    fn heals_dollars_and_top_level_environments() {
        assert_eq!(heal_streaming_display_math("before\n$$x+1"), "before\n$$x+1\n$$");
        assert_eq!(heal_streaming_display_math("\\begin{align*}a&=b"), "\\begin{align*}a&=b\n\\end{align*}\n");
    }

    #[test]
    fn closed_math_and_code_spans_stay_borrowed() {
        for source in ["before\n\\[x\\]\nafter", "`\\[not math` and `$$`"] {
            assert!(matches!(heal_streaming_display_math(source), Cow::Borrowed(_)), "{source}");
        }
        assert!(matches!(heal_streaming_display_math(r"\$$ escaped"), Cow::Borrowed(_)));
    }

    #[test]
    fn a_body_is_balanced_without_outer_delimiters() {
        assert_eq!(heal_tex(r"\frac{1}{2"), "\\frac{1}{2\n}");
        assert_eq!(heal_tex(r"\begin{matrix} a & b"), "\\begin{matrix} a & b\n\\end{matrix}\n");
        assert!(matches!(heal_tex(r"\frac{1}{2}"), Cow::Borrowed(_)));
    }
}
