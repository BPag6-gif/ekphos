//! Themes from the `ratatui-themes` crate, mapped onto ekphos's own [`Theme`].
//!
//! Each ratatui-themes entry is exposed under the name `ratatui-<slug>` (for example `ratatui-dracula`)
//! so it can sit beside ekphos's bundled themes of the same name without colliding. The mapping mirrors
//! how the bundled `dracula.toml` assigns a palette to ekphos's roles.

use ratatui::style::Color;
use ratatui_themes::{ThemeName, ThemePalette};

use crate::config::{ContentTheme, DialogTheme, EditorTheme, FlatTheme, OutlineTheme, SearchTheme, SidebarTheme, StatusbarTheme, Theme};

/// Prefix that marks a theme name as coming from ratatui-themes.
pub const NAME_PREFIX: &str = "ratatui-";

/// Every ratatui-themes theme, in the crate's own order (the order the Themes button cycles through).
pub fn all() -> &'static [ThemeName] {
    ThemeName::all()
}

/// The ekphos theme name for a ratatui-themes entry (`ratatui-<slug>`).
pub fn theme_name(name: ThemeName) -> String {
    format!("{NAME_PREFIX}{}", name.slug())
}

/// Resolve an ekphos theme name back to its ratatui-themes entry, if it is one.
pub fn parse_name(name: &str) -> Option<ThemeName> {
    let slug = name.strip_prefix(NAME_PREFIX)?;
    all().iter().copied().find(|candidate| candidate.slug() == slug)
}

/// The theme after (`forward`) or before the given ekphos theme name in ratatui-themes' list. Any name that
/// is not a ratatui-themes entry starts the cycle at the first (forward) or last (backward) entry.
pub fn cycle_from(current: &str, forward: bool) -> ThemeName {
    let list = all();
    match parse_name(current).and_then(|name| list.iter().position(|candidate| *candidate == name)) {
        Some(index) if forward => list[(index + 1) % list.len()],
        Some(index) => list[(index + list.len() - 1) % list.len()],
        None if forward => list[0],
        None => list[list.len() - 1],
    }
}

/// Build a complete ekphos theme from a ratatui-themes palette.
pub fn theme_from_palette(p: &ThemePalette) -> Theme {
    let surface = mix(p.bg, p.selection, 0.35);
    let (active_line_bg, hover_line_bg) = crate::config::derive_line_highlights(p.bg, p.selection);
    Theme {
        background: p.bg,
        background_secondary: p.selection,
        foreground: p.fg,
        muted: p.muted,
        primary: p.accent,
        secondary: p.secondary,
        error: p.error,
        warning: p.warning,
        success: p.success,
        info: p.info,
        border: p.muted,
        border_focused: p.accent,
        selection: p.selection,
        cursor: p.fg,
        focus_bg: crate::config::derive_focus_bg(p.bg, p.selection),
        statusbar: StatusbarTheme { background: p.bg, foreground: p.fg, brand: p.accent, mode: p.muted, separator: p.selection },
        dialog: DialogTheme { background: p.bg, border: p.accent, title: p.accent, text: p.fg },
        sidebar: SidebarTheme { background: p.bg, item: p.fg, item_selected: p.warning, folder: p.info, folder_expanded: p.info },
        content: ContentTheme {
            background: p.bg,
            text: p.fg,
            heading1: p.accent,
            heading2: p.success,
            heading3: p.warning,
            heading4: p.secondary,
            link: p.info,
            link_invalid: p.error,
            code: p.success,
            code_background: p.selection,
            blockquote: p.muted,
            list_marker: p.secondary,
            tag: p.secondary,
            tag_background: p.selection,
            frontmatter: p.muted,
        },
        outline: OutlineTheme { background: p.bg, heading1: p.accent, heading2: p.success, heading3: p.warning, heading4: p.secondary },
        search: SearchTheme { background: p.selection, border: p.accent, input: p.fg, match_highlight: p.warning, match_current: p.accent, match_count: p.muted },
        editor: EditorTheme {
            heading1: p.accent,
            heading2: p.success,
            heading3: p.warning,
            heading4: p.secondary,
            heading5: p.info,
            heading6: p.muted,
            code: p.success,
            link: p.info,
            blockquote: p.muted,
            list_marker: p.secondary,
            bold: p.warning,
            italic: p.info,
            active_line_bg,
            hover_line_bg,
        },
        flat: FlatTheme { surface, surface_raised: mix(p.bg, p.selection, 0.6), content_bg: p.bg },
        syntax_theme: None,
    }
}

/// The ekphos theme for a ratatui-themes entry name such as `ratatui-nord`.
pub fn theme_by_name(name: &str) -> Option<Theme> {
    parse_name(name).map(|entry| theme_from_palette(&entry.palette()))
}

/// Linear blend of two colours (`amount` 0.0 = `from`, 1.0 = `to`); non-RGB colours fall back to `from`.
fn mix(from: Color, to: Color, amount: f32) -> Color {
    match (from, to) {
        (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) => {
            let blend = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount).round() as u8;
            Color::Rgb(blend(r1, r2), blend(g1, g2), blend(b1, b2))
        }
        _ => from,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Color) -> f64 {
        let Color::Rgb(r, g, b) = color else { panic!("palette colours must be RGB, got {color:?}") };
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

    fn contrast(a: Color, b: Color) -> f64 {
        let (hi, lo) = (luminance(a).max(luminance(b)), luminance(a).min(luminance(b)));
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn every_ratatui_theme_maps_to_a_complete_readable_theme() {
        assert!(all().len() >= 10, "ratatui-themes should provide its full list");
        for name in all() {
            let ekphos_name = theme_name(*name);
            let theme = theme_by_name(&ekphos_name).unwrap_or_else(|| panic!("{ekphos_name} must resolve"));
            assert_eq!(parse_name(&ekphos_name), Some(*name));
            assert!(contrast(theme.foreground, theme.background) >= 3.0, "{ekphos_name}: foreground/background contrast too low");
            assert!(contrast(theme.content.text, theme.content.background) >= 3.0, "{ekphos_name}: content text contrast too low");
            assert!(contrast(theme.sidebar.item, theme.sidebar.background) >= 3.0, "{ekphos_name}: sidebar contrast too low");
            assert!(contrast(theme.foreground, theme.selection) >= 2.0, "{ekphos_name}: text on selection unreadable");
            for colour in [theme.primary, theme.secondary, theme.error, theme.warning, theme.success, theme.info, theme.border, theme.flat.surface, theme.flat.surface_raised, theme.statusbar.brand, theme.dialog.title] {
                assert!(matches!(colour, Color::Rgb(..)), "{ekphos_name}: every colour must be concrete RGB");
            }
        }
    }

    #[test]
    fn names_round_trip_and_do_not_collide_with_bundled_themes() {
        for name in all() {
            let ekphos_name = theme_name(*name);
            assert!(ekphos_name.starts_with(NAME_PREFIX));
            assert!(!crate::config::BUNDLED_THEMES.contains(&ekphos_name.as_str()));
            assert_eq!(parse_name(&ekphos_name), Some(*name));
        }
        assert_eq!(parse_name("dracula"), None);
        assert_eq!(parse_name("ratatui-no-such-theme"), None);
    }

    #[test]
    fn cycling_walks_the_list_and_wraps() {
        let list = all();
        let first = theme_name(list[0]);
        assert_eq!(cycle_from("dracula", true), list[0], "a non-ratatui theme starts at the first entry");
        assert_eq!(cycle_from("dracula", false), list[list.len() - 1]);
        assert_eq!(cycle_from(&first, true), list[1]);
        assert_eq!(cycle_from(&first, false), list[list.len() - 1], "backward from the first wraps to the last");
        assert_eq!(cycle_from(&theme_name(list[list.len() - 1]), true), list[0], "forward from the last wraps to the first");
    }
}
