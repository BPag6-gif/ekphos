//! Nerd Font icons, the de-facto icon set of ratatui apps (yazi, ratatui file explorers, …).
//!
//! kitty bundles "Symbols Nerd Font Mono", so these render with no font install there; every codepoint
//! below was checked against that font. Files use Material Design icons (the family Overleaf's file tree
//! uses) and are coloured from the active ekphos theme; folders and UI buttons use Nerd Fonts' Font
//! Awesome / Material / Octicons ranges. All are one cell wide.

/// Octicons chevron-right / chevron-down: folder collapsed / expanded.
pub const CHEVRON_CLOSED: &str = "\u{f460}";
pub const CHEVRON_OPEN: &str = "\u{f47c}";
/// Font Awesome folder / folder-open.
pub const FOLDER: &str = "\u{f07b}";
pub const FOLDER_OPEN: &str = "\u{f07c}";
/// Material file-document (filled page, folded corner, text lines — Overleaf's note icon), vector-square
/// (canvas) and table (base).
pub const NOTE: &str = "\u{f0219}";
pub const CANVAS: &str = "\u{f0001}";
pub const BASE: &str = "\u{f04eb}";
/// Material Design folder-plus / file-plus: the sidebar's create rows.
pub const NEW_FOLDER: &str = "\u{f0257}";
pub const NEW_FILE: &str = "\u{f0224}";
/// Footer buttons: Font Awesome cog, Material palette, Font Awesome search.
pub const SETTINGS: &str = "\u{f013}";
pub const THEMES: &str = "\u{f03d8}";
pub const SEARCH: &str = "\u{f002}";

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn every_icon_is_one_cell_wide() {
        for icon in [CHEVRON_CLOSED, CHEVRON_OPEN, FOLDER, FOLDER_OPEN, NOTE, CANVAS, BASE, NEW_FOLDER, NEW_FILE, SETTINGS, THEMES, SEARCH] {
            assert_eq!(icon.width(), 1, "{icon:?}");
        }
    }
}
