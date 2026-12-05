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
/// Material file-word: a Word document (`Name.docx`, opened read-only as converted Markdown).
pub const WORD: &str = "\u{f022c}";
/// Material file-excel: a spreadsheet (`.xlsx`, `.xls`, `.ods`, `.csv`, ...), opened read-only as a cell grid.
pub const SHEET: &str = "\u{f021b}";
/// Material file-pdf-box: a PDF, opened read-only in the page viewer (checked with fontTools in kitty's
/// SymbolsNerdFontMono: present, one cell wide).
pub const PDF: &str = "\u{f0226}";
/// Material file-delimited: a `.csv` / `.tsv` table (checked the same way).
pub const CSV: &str = "\u{f0218}";
/// Material vector-polyline: a design file (`Name.design.md`, developer mode's ASCII diagram editor).
pub const DESIGN: &str = "\u{f0561}";
/// Material Design folder-plus / file-plus: the toolbar's create buttons.
pub const NEW_FOLDER: &str = "\u{f0257}";
pub const NEW_FILE: &str = "\u{f0224}";
/// Material vector-polyline-plus: the developer-mode "New design" toolbar button.
pub const NEW_DESIGN: &str = "\u{f1227}";
/// Octicons sidebar-collapse / sidebar-expand: the file tree toolbar's collapse button (and the expand button
/// on the collapsed rail). Font Awesome caret-down: the directory switcher's drop-down marker.
pub const SIDEBAR_COLLAPSE: &str = "\u{f514}";
pub const SIDEBAR_EXPAND: &str = "\u{f515}";
pub const CARET_DOWN: &str = "\u{f0d7}";
/// Font Awesome check: marks the current root in the directory drop-down.
pub const CHECK: &str = "\u{f00c}";
/// Footer buttons: Font Awesome cog, Material palette, Font Awesome search.
pub const SETTINGS: &str = "\u{f013}";
pub const THEMES: &str = "\u{f03d8}";
pub const SEARCH: &str = "\u{f002}";

/// Tab bar: Powerline "extra" left / right half circles (the rounded ends of a tab), Font Awesome circle (an
/// unsaved document), Material close, Font Awesome thumbtack (a pinned tab) and caret-left / caret-right (tabs
/// scrolled out of view). Each was checked against kitty's bundled SymbolsNerdFontMono with fontTools: present, and
/// one cell (2048 units) wide.
pub const TAB_CAP_LEFT: &str = "\u{e0b6}";
pub const TAB_CAP_RIGHT: &str = "\u{e0b4}";
pub const TAB_MODIFIED: &str = "\u{f111}";
pub const TAB_CLOSE: &str = "\u{f0156}";
pub const TAB_PIN: &str = "\u{f08d}";
pub const TAB_SCROLL_LEFT: &str = "\u{f0d9}";
pub const TAB_SCROLL_RIGHT: &str = "\u{f0da}";

/// The icon of a document kind and the theme colour it is drawn in (the file tree and the tab bar share it).
pub fn kind_icon(kind: Option<crate::vault::VaultFileKind>, theme: &crate::config::Theme) -> (&'static str, ratatui::style::Color) {
    use crate::vault::VaultFileKind as K;
    match kind {
        Some(K::Base) => (BASE, theme.info),
        Some(K::Canvas) => (CANVAS, theme.secondary),
        Some(K::Design) => (DESIGN, theme.warning),
        Some(K::Word) => (WORD, theme.info),
        Some(K::Sheet) => (SHEET, theme.success),
        Some(K::Pdf) => (PDF, theme.error),
        Some(K::Csv) => (CSV, theme.success),
        Some(K::Markdown) | None => (NOTE, theme.primary),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn every_icon_is_one_cell_wide() {
        for icon in [CHEVRON_CLOSED, CHEVRON_OPEN, FOLDER, FOLDER_OPEN, NOTE, CANVAS, BASE, WORD, SHEET, PDF, CSV, DESIGN, NEW_FOLDER, NEW_FILE, NEW_DESIGN, SIDEBAR_COLLAPSE, SIDEBAR_EXPAND, CARET_DOWN, CHECK, SETTINGS, THEMES, SEARCH, TAB_CAP_LEFT, TAB_CAP_RIGHT, TAB_MODIFIED, TAB_CLOSE, TAB_PIN, TAB_SCROLL_LEFT, TAB_SCROLL_RIGHT] {
            assert_eq!(icon.width(), 1, "{icon:?}");
        }
    }
}
