//! The file tree's `eilmeldung` row look (`[ui] tree_style`), after christo-auer/eilmeldung's feed tree (the look
//! only; this code is written independently):
//!
//! * the selected row is one full-width bar in the row's own accent colour with the row text knocked out in the
//!   background colour (eilmeldung uses the `REVERSED` modifier); an unfocused pane keeps the bar, softened;
//! * hover is the same treatment, a faint wash of the accent;
//! * rows are `indent (2 per depth) + marker + icon + name [+ count]`, the marker being `▶ ` / `▼ ` for a folder
//!   and two blanks for a note, so a note's icon sits under its folder's icon; there are no guide lines;
//! * folders and notes take their own accent (`theme.sidebar.folder` / `item`), the count after a folder name is
//!   italic and dimmed, and the open note is bold (eilmeldung's "unread" emphasis).
use crate::config::blend_colors;
use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};

/// Marker of a closed folder.
pub const MARKER_CLOSED: &str = "▶ ";
/// Marker of an expanded folder.
pub const MARKER_OPEN: &str = "▼ ";
/// Placeholder where a note has no marker; as wide as the folder markers.
pub const MARKER_NONE: &str = "  ";
/// How far an unfocused selected bar is washed toward the pane background.
const UNFOCUSED_WASH: f32 = 0.55;
/// How far the pane background is moved toward the row accent for a hovered row.
const HOVER_WASH: f32 = 0.16;

/// What a row is: a folder (open or closed) or a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Folder { expanded: bool },
    Note,
}

/// Whether the pointer or selection marks a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    Plain,
    Hovered,
    Selected { focused: bool },
}

/// The colours the bars are made from.
#[derive(Debug, Clone, Copy)]
pub struct TreePalette {
    /// The pane background the rows sit on; `None` for a transparent terminal background.
    pub surface: Option<Color>,
    /// Stand-in base for the hover wash when `surface` is `None`.
    pub background: Color,
    /// Text colour of an unfocused selected row.
    pub foreground: Color,
}

/// One row's content and emphasis.
#[derive(Debug, Clone)]
pub struct Row<'a> {
    pub depth: usize,
    pub kind: RowKind,
    pub icon: &'a str,
    /// Icon colour; `None` takes the row's accent.
    pub icon_color: Option<Color>,
    pub name: &'a str,
    /// Entries under a folder; shown (italic, dimmed) when above zero.
    pub count: Option<usize>,
    /// Text colour of the row (its accent).
    pub accent: Color,
    /// Bold name: the open note, or a search match.
    pub emphasis: bool,
    /// Cut for a pending move: dim italic.
    pub cut: bool,
    pub state: RowState,
}

/// Style of the whole selected row (padding included) for a row in `accent`.
pub fn selected_style(accent: Color, palette: &TreePalette, focused: bool) -> Style {
    match (palette.surface, focused) {
        (Some(surface), true) => Style::default().fg(surface).bg(accent).add_modifier(Modifier::BOLD),
        (Some(surface), false) => Style::default().fg(palette.foreground).bg(blend_colors(accent, surface, UNFOCUSED_WASH)),
        (None, true) => Style::default().fg(accent).add_modifier(Modifier::REVERSED | Modifier::BOLD),
        (None, false) => Style::default().fg(accent).add_modifier(Modifier::REVERSED | Modifier::DIM),
    }
}

/// Style of the whole hovered row: only a faint accent wash behind the row's own colours.
pub fn hover_style(accent: Color, palette: &TreePalette) -> Style {
    Style::default().bg(blend_colors(palette.surface.unwrap_or(palette.background), accent, HOVER_WASH))
}

/// Style to give the whole list row (also the blank space after the text) in `state`.
pub fn row_style(accent: Color, palette: &TreePalette, state: RowState) -> Style {
    match state {
        RowState::Plain => Style::default(),
        RowState::Hovered => hover_style(accent, palette),
        RowState::Selected { focused } => selected_style(accent, palette, focused),
    }
}

/// The row as a line: indent, marker, icon, name and count, each styled for the row's state.
pub fn row_line(row: &Row<'_>, palette: &TreePalette) -> Line<'static> {
    let mut text = Style::default().fg(row.accent);
    if row.emphasis {
        text = text.add_modifier(Modifier::BOLD);
    }
    if row.cut {
        text = text.add_modifier(Modifier::DIM | Modifier::ITALIC);
    }
    let selected = matches!(row.state, RowState::Selected { .. });
    let bar = row_style(row.accent, palette, row.state);
    // A selected row is one colour pair; anywhere else the icon may keep its own colour.
    let icon_style = match row.icon_color {
        Some(color) if !selected => text.fg(color),
        _ => text,
    };
    let marker = match row.kind {
        RowKind::Folder { expanded: true } => MARKER_OPEN,
        RowKind::Folder { expanded: false } => MARKER_CLOSED,
        RowKind::Note => MARKER_NONE,
    };
    let mut spans = vec![Span::styled("  ".repeat(row.depth), text), Span::styled(marker, text), Span::styled(format!("{} ", row.icon), icon_style), Span::styled(row.name.to_string(), text)];
    if let Some(count) = row.count.filter(|count| *count > 0) {
        let mut style = text.add_modifier(Modifier::ITALIC);
        if !selected {
            style = style.add_modifier(Modifier::DIM);
        }
        spans.push(Span::styled(format!(" {count}"), style));
    }
    if selected {
        // The bar's colours replace the row's, so every span (icon included) reads on it.
        for span in &mut spans {
            span.style = span.style.patch(bar);
        }
    } else if matches!(row.state, RowState::Hovered) {
        for span in &mut spans {
            span.style = span.style.bg(bar.bg.unwrap_or_default());
        }
    }
    Line::from(spans).style(bar)
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    const ACCENT: Color = Color::Rgb(111, 180, 255);
    const SURFACE: Color = Color::Rgb(22, 24, 31);
    const FOREGROUND: Color = Color::Rgb(215, 217, 224);
    const ICON: Color = Color::Rgb(210, 139, 232);

    fn palette() -> TreePalette {
        TreePalette { surface: Some(SURFACE), background: SURFACE, foreground: FOREGROUND }
    }
    fn folder(state: RowState) -> Row<'static> {
        Row { depth: 1, kind: RowKind::Folder { expanded: false }, icon: "F", icon_color: None, name: "Docs", count: Some(3), accent: ACCENT, emphasis: false, cut: false, state }
    }
    fn note(state: RowState) -> Row<'static> {
        Row { depth: 2, kind: RowKind::Note, icon: "N", icon_color: Some(ICON), name: "todo", count: None, accent: ICON, emphasis: false, cut: false, state }
    }
    fn text(line: &Line<'_>) -> String {
        line.spans.iter().map(|span| span.content.as_ref()).collect()
    }

    #[test]
    fn focused_selection_is_an_accent_bar_with_the_text_knocked_out() {
        let style = selected_style(ACCENT, &palette(), true);
        assert_eq!((style.fg, style.bg), (Some(SURFACE), Some(ACCENT)));
        assert!(style.add_modifier.contains(Modifier::BOLD));
        let line = row_line(&folder(RowState::Selected { focused: true }), &palette());
        assert_eq!(line.style, style, "the bar covers the whole row, padding included");
        for span in &line.spans {
            assert_eq!((span.style.fg, span.style.bg), (Some(SURFACE), Some(ACCENT)), "{:?} sits on the bar", span.content);
        }
    }

    #[test]
    fn unfocused_selection_keeps_the_hue_but_is_softer_and_not_bold() {
        let focused = selected_style(ACCENT, &palette(), true);
        let unfocused = selected_style(ACCENT, &palette(), false);
        assert_ne!(unfocused.bg, focused.bg);
        assert_eq!(unfocused.fg, Some(FOREGROUND));
        assert!(!unfocused.add_modifier.contains(Modifier::BOLD));
        let Some(Color::Rgb(r, g, b)) = unfocused.bg else { panic!("a concrete wash") };
        assert!(r < 111 && g < 180 && b < 255, "washed toward the dark surface: {r},{g},{b}");
        assert!(r > 22 && g > 24 && b > 31, "still lighter than the surface");
    }

    #[test]
    fn hover_is_a_fainter_wash_than_either_selection_bar() {
        let hover = hover_style(ACCENT, &palette());
        let Some(Color::Rgb(hr, hg, hb)) = hover.bg else { panic!("a concrete wash") };
        let Some(Color::Rgb(ur, ug, ub)) = selected_style(ACCENT, &palette(), false).bg else { panic!() };
        assert!(hr > 22 && hr < ur && hg < ug && hb < ub, "surface < hover < unfocused bar");
        let line = row_line(&folder(RowState::Hovered), &palette());
        assert_eq!(line.style.bg, hover.bg);
        assert_eq!(line.spans[3].style.fg, Some(ACCENT), "hover keeps the row's own text colour");
        assert_eq!(line.spans[3].style.bg, hover.bg);
        assert!(!line.style.add_modifier.contains(Modifier::REVERSED));
    }

    #[test]
    fn transparent_background_falls_back_to_reversed_video() {
        let palette = TreePalette { surface: None, ..palette() };
        let focused = selected_style(ACCENT, &palette, true);
        assert!(focused.add_modifier.contains(Modifier::REVERSED) && focused.fg == Some(ACCENT) && focused.bg.is_none());
        let unfocused = selected_style(ACCENT, &palette, false);
        assert!(unfocused.add_modifier.contains(Modifier::REVERSED) && unfocused.add_modifier.contains(Modifier::DIM));
        assert!(hover_style(ACCENT, &palette).bg.is_some(), "hover still has a base to wash");
    }

    #[test]
    fn markers_indent_and_leaf_alignment_follow_eilmeldung() {
        let closed = row_line(&folder(RowState::Plain), &palette());
        assert_eq!(text(&closed), "  ▶ F Docs 3");
        let mut open = folder(RowState::Plain);
        open.kind = RowKind::Folder { expanded: true };
        assert_eq!(text(&row_line(&open, &palette())), "  ▼ F Docs 3");
        let leaf = row_line(&note(RowState::Plain), &palette());
        assert_eq!(text(&leaf), "      N todo", "two blanks stand where a marker would be");
        // A folder at depth d has its icon at column 2d+2; its notes (depth d+1) put their icon at 2(d+1)+2... i.e.
        // the note's marker slot lines up under the folder's icon.
        let folder_icon_col = 2 + MARKER_OPEN.width();
        let note_marker_col = 2 * 2;
        assert_eq!(folder_icon_col, note_marker_col, "a child note's marker slot is under its folder's icon");
        assert_eq!(text(&leaf).find("todo"), Some(2 * 2 + MARKER_NONE.width() + "N".width() + 1));
        assert!(!text(&closed).contains('│') && !text(&closed).contains('├'), "no guide glyphs");
    }

    #[test]
    fn folders_and_notes_take_their_accent_and_the_count_is_dimmed_italic() {
        let line = row_line(&folder(RowState::Plain), &palette());
        for span in line.spans.iter().filter(|span| !span.content.trim().is_empty()) {
            assert_eq!(span.style.fg, Some(ACCENT), "{:?}", span.content);
        }
        let count = line.spans.last().unwrap();
        assert_eq!(count.content, " 3");
        assert!(count.style.add_modifier.contains(Modifier::ITALIC) && count.style.add_modifier.contains(Modifier::DIM));
        let leaf = row_line(&note(RowState::Plain), &palette());
        assert_eq!(leaf.spans[2].style.fg, Some(ICON), "a note keeps its kind icon colour");
        assert_eq!(leaf.spans[3].style.fg, Some(ICON));
        assert_ne!(line.spans[3].style.fg, leaf.spans[3].style.fg, "folder and note colours differ");
        let mut empty = folder(RowState::Plain);
        empty.count = Some(0);
        assert_eq!(text(&row_line(&empty, &palette())), "  ▶ F Docs", "no count when empty");
    }

    #[test]
    fn emphasis_and_cut_modifiers_survive_unless_selected() {
        let mut open_note = note(RowState::Plain);
        open_note.emphasis = true;
        assert!(row_line(&open_note, &palette()).spans[3].style.add_modifier.contains(Modifier::BOLD));
        let mut cut = note(RowState::Plain);
        cut.cut = true;
        let modifiers = row_line(&cut, &palette()).spans[3].style.add_modifier;
        assert!(modifiers.contains(Modifier::DIM) && modifiers.contains(Modifier::ITALIC));
    }
}
