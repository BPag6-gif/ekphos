//! Mouse-wheel viewport scrolling shared by the sidebar, outline and content panes.
use ratatui::{layout::Rect, style::Style, Frame};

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
    render_slider_column(f, theme, area, total, top, viewport);
}

/// Row of the `━` handle within a column of `height` rows (0 = top, `height - 1` = scrolled to the end).
pub fn slider_handle_row(height: u16, total: usize, top: usize, viewport: usize) -> u16 {
    let max_top = total.saturating_sub(viewport);
    if height <= 1 || max_top == 0 {
        return 0;
    }
    let span = usize::from(height - 1);
    ((top.min(max_top) * span + max_top / 2) / max_top) as u16
}

/// Scrollbar drawn like tui-slider's vertical ("LFO Rate") slider: a thin `│` line, accent-coloured from the
/// top down to the position, muted after it, with a bright `━` handle at the position. `area` is the 1-column
/// strip to draw in. Draws nothing when everything fits.
pub fn render_slider_column(f: &mut Frame, theme: &Theme, area: Rect, total: usize, top: usize, viewport: usize) {
    if total <= viewport || area.width == 0 || area.height == 0 {
        return;
    }
    let handle = slider_handle_row(area.height, total, top, viewport);
    let filled = Style::default().fg(theme.primary);
    let empty = Style::default().fg(theme.muted);
    let knob = Style::default().fg(theme.foreground);
    let buffer = f.buffer_mut();
    for row in 0..area.height {
        let (symbol, style) = match row.cmp(&handle) {
            std::cmp::Ordering::Less => ("│", filled),
            std::cmp::Ordering::Equal => ("━", knob),
            std::cmp::Ordering::Greater => ("│", empty),
        };
        buffer[(area.x, area.y + row)].set_symbol(symbol).set_style(style);
    }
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
    fn slider_handle_spans_the_whole_column() {
        assert_eq!(slider_handle_row(10, 100, 0, 20), 0);
        assert_eq!(slider_handle_row(10, 100, 80, 20), 9);
        assert_eq!(slider_handle_row(10, 100, 999, 20), 9);
        assert_eq!(slider_handle_row(11, 100, 40, 20), 5);
        assert_eq!(slider_handle_row(10, 10, 0, 20), 0);
    }

    #[test]
    fn off_screen_selection_is_not_passed_to_the_list() {
        assert_eq!(visible_selection(Some(2), 10, 5), None);
        assert_eq!(visible_selection(Some(12), 10, 5), Some(12));
    }
}
