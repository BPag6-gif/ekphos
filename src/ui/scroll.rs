//! Mouse-wheel viewport scrolling shared by the sidebar, outline and content panes.
use ratatui::{
    layout::Rect,
    style::Style,
    widgets::{Scrollbar, ScrollbarOrientation, ScrollbarState},
    Frame,
};

use crate::config::Theme;

/// Rows moved per wheel notch.
pub const WHEEL_STEP: usize = 1;

/// The first visible row of a list viewport.
///
/// `offset` is the stored (wheel-driven) top row. When the selection moved since the last frame
/// (`selected != anchor`, i.e. the keyboard moved it) the viewport follows the selection; otherwise the
/// wheel position is kept even if the selection is off-screen.
pub fn resolve_list_offset(offset: usize, anchor: Option<usize>, selected: Option<usize>, len: usize, height: usize) -> usize {
    let height = height.max(1);
    let max = len.saturating_sub(height);
    let mut top = offset.min(max);
    if selected != anchor {
        if let Some(selected) = selected {
            if selected < top {
                top = selected;
            } else if selected >= top + height {
                top = selected + 1 - height;
            }
        }
    }
    top.min(max)
}

/// The selection to hand to a ratatui `List`, which would otherwise yank the viewport back to it.
pub fn visible_selection(selected: Option<usize>, top: usize, height: usize) -> Option<usize> {
    selected.filter(|&index| index >= top && index < top + height)
}

/// A vertical scrollbar in the right-hand column of `panel` across the rows of `rows`.
/// Draws nothing when everything fits.
pub fn render_vertical_scrollbar(f: &mut Frame, theme: &Theme, panel: Rect, rows: Rect, total: usize, top: usize, viewport: usize) {
    if total <= viewport || panel.width == 0 || rows.height == 0 {
        return;
    }
    let area = Rect { x: panel.right() - 1, y: rows.y, width: 1, height: rows.height };
    let mut state = ScrollbarState::new(total.saturating_sub(viewport)).position(top).viewport_content_length(viewport);
    let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight).begin_symbol(None).end_symbol(None).track_symbol(Some("│")).thumb_symbol("┃").style(Style::default().fg(theme.muted)).thumb_style(Style::default().fg(theme.primary));
    f.render_stateful_widget(scrollbar, area, &mut state);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_offset_survives_until_the_selection_moves() {
        assert_eq!(resolve_list_offset(10, Some(2), Some(2), 50, 10), 10);
        assert_eq!(resolve_list_offset(10, Some(2), Some(3), 50, 10), 3);
        assert_eq!(resolve_list_offset(0, Some(2), Some(25), 50, 10), 16);
        assert_eq!(resolve_list_offset(99, None, None, 50, 10), 40);
        assert_eq!(resolve_list_offset(5, None, None, 4, 10), 0);
    }

    #[test]
    fn off_screen_selection_is_not_passed_to_the_list() {
        assert_eq!(visible_selection(Some(2), 10, 5), None);
        assert_eq!(visible_selection(Some(12), 10, 5), Some(12));
    }
}
