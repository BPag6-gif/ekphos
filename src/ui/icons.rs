//! Nerd Font icons, the de-facto icon set of ratatui apps (yazi, ratatui file explorers, …).
//!
//! kitty bundles "Symbols Nerd Font Mono", so these render with no font install there; every codepoint
//! below was checked against that font. File-type icons come from the `devicons` crate (the mapping most
//! ratatui apps use); folders and UI buttons use Nerd Fonts' Font Awesome / Material / Octicons ranges.
//! All are one cell wide.

use ratatui::style::Color;

/// Octicons chevron-right / chevron-down: folder collapsed / expanded.
pub const CHEVRON_CLOSED: &str = "\u{f460}";
pub const CHEVRON_OPEN: &str = "\u{f47c}";
/// Font Awesome folder / folder-open.
pub const FOLDER: &str = "\u{f07b}";
pub const FOLDER_OPEN: &str = "\u{f07c}";
/// Font Awesome object-group (canvas) and table (base).
pub const CANVAS: &str = "\u{f247}";
pub const BASE: &str = "\u{f0ce}";
/// Material Design folder-plus / file-plus: the sidebar's create rows.
pub const NEW_FOLDER: &str = "\u{f0257}";
pub const NEW_FILE: &str = "\u{f0224}";
/// Footer buttons: Font Awesome cog, Material palette, Font Awesome search.
pub const SETTINGS: &str = "\u{f013}";
pub const THEMES: &str = "\u{f03d8}";
pub const SEARCH: &str = "\u{f002}";

/// The devicons glyph and colour for a markdown note.
pub fn markdown() -> (char, Color) {
    let icon = devicons::icon_for_file(std::path::Path::new("note.md"), &None);
    (icon.icon, hex_color(icon.color).unwrap_or(Color::Reset))
}

fn hex_color(hex: &str) -> Option<Color> {
    let hex = hex.strip_prefix('#')?;
    let value = u32::from_str_radix(hex, 16).ok()?;
    (hex.len() == 6).then(|| Color::Rgb((value >> 16) as u8, (value >> 8) as u8, value as u8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn every_icon_is_one_cell_wide() {
        let (md, _) = markdown();
        for icon in [CHEVRON_CLOSED, CHEVRON_OPEN, FOLDER, FOLDER_OPEN, CANVAS, BASE, NEW_FOLDER, NEW_FILE, SETTINGS, THEMES, SEARCH, md.to_string().as_str()] {
            assert_eq!(icon.width(), 1, "{icon:?}");
        }
    }

    #[test]
    fn markdown_icon_comes_from_devicons_with_a_colour() {
        let (icon, color) = markdown();
        assert_eq!(icon, '\u{f48a}');
        assert!(matches!(color, Color::Rgb(..)));
    }
}
