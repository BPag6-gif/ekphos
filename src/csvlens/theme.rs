//! The colours the table is drawn in, taken from the Ekphos theme (csvlens' own `Theme` queried the terminal's
//! background and had fixed light and dark palettes).
use ratatui::style::Color;

#[derive(Clone, Debug)]
pub struct Theme {
    /// Plain text and the base the table is painted on.
    pub foreground: Color,
    pub background: Color,
    pub row_number: Color,
    pub border: Color,
    pub selected_foreground: Color,
    pub selected_background: Color,
    pub marked_foreground: Color,
    pub marked_background: Color,
    pub found: Color,
    pub found_selected_background: Color,
    pub status: Color,
    pub column_colors: [Color; 5],
}

impl Default for Theme {
    fn default() -> Self {
        Self::from_ekphos(&crate::config::Theme::default())
    }
}

impl Theme {
    /// Map the application theme onto csvlens' roles: gutter and borders muted, the selection in the theme's
    /// selection colours, found text in its error colour and the selected hit on its warning colour.
    pub fn from_ekphos(theme: &crate::config::Theme) -> Self {
        Theme {
            foreground: theme.foreground,
            background: theme.background,
            row_number: theme.muted,
            border: theme.muted,
            selected_foreground: theme.foreground,
            selected_background: theme.selection,
            marked_foreground: theme.background,
            marked_background: theme.info,
            found: theme.error,
            found_selected_background: theme.warning,
            status: theme.muted,
            column_colors: [theme.primary, theme.secondary, theme.info, theme.success, theme.warning],
        }
    }
}
