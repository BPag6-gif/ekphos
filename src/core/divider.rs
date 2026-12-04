//! Horizontal-rule ("divider") syntax, styled after ratatui-kit-markdown's `Divider`.
//!
//! | source        | divider            |
//! |---------------|--------------------|
//! | `---` `***` `___` (and spaced forms like `- - -`) | single `─` |
//! | `---===`      | double `═`         |
//! | `---...`      | dotted `┄`         |
//! | `------` (6+ dashes) | thick `━`   |
//!
//! Any form may be followed by ` color:<value>`, where `<value>` is a colour name (`blue`, `lightred`, …),
//! `#rrggbb`, or a 0–255 palette index: `--- color:blue`, `---=== color:#ff8800`.

use ratatui::style::Color;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DividerKind {
    Single,
    Double,
    Dotted,
    Thick,
}

impl DividerKind {
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Single => "─",
            Self::Double => "═",
            Self::Dotted => "┄",
            Self::Thick => "━",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Divider {
    pub kind: DividerKind,
    pub color: Option<Color>,
}

/// Parse a whole line as a divider; `None` if it is anything else.
pub fn parse_divider(line: &str) -> Option<Divider> {
    let trimmed = line.trim();
    let (marker, rest) = match trimmed.find(" color:") {
        Some(at) => (trimmed[..at].trim_end(), Some(trimmed[at + " color:".len()..].trim())),
        None => (trimmed, None),
    };
    let kind = divider_kind(marker)?;
    let color = match rest {
        None => None,
        Some(value) => Some(parse_color(value)?),
    };
    Some(Divider { kind, color })
}

fn divider_kind(marker: &str) -> Option<DividerKind> {
    match marker {
        "---===" => return Some(DividerKind::Double),
        "---..." => return Some(DividerKind::Dotted),
        _ => {}
    }
    let first = marker.chars().next()?;
    if !matches!(first, '-' | '*' | '_') || !marker.chars().all(|c| c == first || c == ' ') {
        return None;
    }
    let count = marker.chars().filter(|&c| c == first).count();
    if count < 3 {
        return None;
    }
    Some(if first == '-' && count >= 6 && !marker.contains(' ') { DividerKind::Thick } else { DividerKind::Single })
}

fn parse_color(value: &str) -> Option<Color> {
    if value.is_empty() || value.contains(char::is_whitespace) {
        return None;
    }
    Color::from_str(value).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(line: &str) -> Option<DividerKind> {
        parse_divider(line).map(|divider| divider.kind)
    }

    #[test]
    fn markers_map_to_divider_kinds() {
        assert_eq!(kind("---"), Some(DividerKind::Single));
        assert_eq!(kind("***"), Some(DividerKind::Single));
        assert_eq!(kind("___"), Some(DividerKind::Single));
        assert_eq!(kind("- - -"), Some(DividerKind::Single));
        assert_eq!(kind("-----"), Some(DividerKind::Single));
        assert_eq!(kind("---==="), Some(DividerKind::Double));
        assert_eq!(kind("---..."), Some(DividerKind::Dotted));
        assert_eq!(kind("------"), Some(DividerKind::Thick));
        assert_eq!(kind("  ------  "), Some(DividerKind::Thick));
    }

    #[test]
    fn colours_attach_to_any_kind() {
        assert_eq!(parse_divider("--- color:blue"), Some(Divider { kind: DividerKind::Single, color: Some(Color::Blue) }));
        assert_eq!(parse_divider("---=== color:blue"), Some(Divider { kind: DividerKind::Double, color: Some(Color::Blue) }));
        assert_eq!(parse_divider("---... color:#ff8800"), Some(Divider { kind: DividerKind::Dotted, color: Some(Color::Rgb(0xff, 0x88, 0x00)) }));
        assert_eq!(parse_divider("------ color:lightred"), Some(Divider { kind: DividerKind::Thick, color: Some(Color::LightRed) }));
    }

    #[test]
    fn non_dividers_are_rejected() {
        for line in ["--", "--*", "--- text", "- item", "---=", "---.. ", "--- color:", "--- color:notacolour", "--- color:blue extra", "---===x"] {
            assert_eq!(parse_divider(line), None, "{line:?}");
        }
    }
}
