//! The tab bar: one row above the content pane with a tab for every open document.
//!
//! Each tab is a rounded pill in the style of barbar.nvim's buffer line (romgrk, the author of kui.nvim): the
//! document's icon, its name, and at the right a close button (shown on the active and the hovered tab), a dot
//! while it has unsaved changes, or a pin. The active tab is the accent-tinted pill, the others are dim. The
//! rounded ends are Powerline half-circle glyphs; everything is ordinary terminal text, so it is as smooth as
//! the rest of the screen and works in every terminal (see `docs` in the CHANGELOG for why not kitty graphics).
//!
//! When the tabs do not fit, `‹` and `›` mark the hidden ends and the strip scrolls through
//! `ui::row_viewport`: a tab is a unit as many "rows" tall as it is columns wide (plus a one-column gap), the
//! viewport's first unit and clipped columns say what is cut off on the left, the wheel moves it with
//! `apply_wheel`, and keeping the active tab visible is `follow_cursor`.
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
    Frame,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::icons;
use super::row_viewport::{self, CursorRows, RowGeometry, RowViewport};
use crate::app::{App, TabHit};
use crate::config::blend_colors;

/// Columns between two tabs.
pub const GAP: usize = 1;
/// The longest title shown whole; longer ones end in `…`.
pub const MAX_TITLE: usize = 24;
/// Columns of a tab besides its title: cap, space, icon, space, (title), space, button, space, cap.
const CHROME: usize = 8;
/// Notches of the wheel move this many columns.
pub const WHEEL_COLUMNS: i32 = 4;

/// The columns a tab with this title takes.
pub fn tab_width(title: &str) -> usize {
    CHROME + title.width().min(MAX_TITLE)
}

/// `title` cut to at most `max` columns, ending in `…` when it was cut.
pub fn fit_title(title: &str, max: usize) -> String {
    if title.width() <= max {
        return title.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for ch in title.chars() {
        let width = ch.width().unwrap_or(0);
        if used + width + 1 > max {
            break;
        }
        out.push(ch);
        used += width;
    }
    out.push('…');
    out
}

/// The tabs as units of the shared viewport: each is as tall as it is wide, with its gap.
pub struct TabStrip {
    pub widths: Vec<usize>,
}

impl RowGeometry for TabStrip {
    fn unit_count(&self) -> usize {
        self.widths.len()
    }
    fn unit_height(&self, unit: usize) -> usize {
        self.widths.get(unit).map_or(0, |width| width + GAP)
    }
}

/// What the bar needs to know about one tab to draw it.
struct TabFace {
    title: String,
    icon: &'static str,
    icon_color: Color,
    active: bool,
    hovered: bool,
    preview: bool,
    pinned: bool,
    modified: bool,
}

/// The slot at the right of a tab: `(glyph, is_close)`. A pinned tab shows its pin; otherwise the close button on
/// the active or hovered tab (a hovered unsaved one swaps its dot for it), else the dot, else nothing.
fn button(face: &TabFace) -> (&'static str, ButtonKind) {
    if face.pinned {
        (icons::TAB_PIN, ButtonKind::Pin)
    } else if face.hovered || (face.active && !face.modified) {
        (icons::TAB_CLOSE, ButtonKind::Close)
    } else if face.modified {
        (icons::TAB_MODIFIED, ButtonKind::Modified)
    } else {
        (" ", ButtonKind::None)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonKind {
    Close,
    Pin,
    Modified,
    None,
}

struct Palette {
    bar: Color,
    active: Color,
    inactive: Color,
    hovered: Color,
}

fn palette(app: &App) -> Palette {
    let theme = &app.state.theme;
    let focused = app.focused_pane() == crate::app::Focus::Content;
    let bar = if app.state.config.transparent_bg { Color::Reset } else { theme.background };
    Palette { bar, active: blend_colors(theme.background, theme.primary, if focused { 0.38 } else { 0.24 }), inactive: blend_colors(theme.background, theme.foreground, 0.09), hovered: blend_colors(theme.background, theme.foreground, 0.17) }
}

/// One tab as a line of exactly `tab_width` columns.
fn tab_line(app: &App, palette: &Palette, face: &TabFace) -> Line<'static> {
    let theme = &app.state.theme;
    let pill = if face.active {
        palette.active
    } else if face.hovered {
        palette.hovered
    } else {
        palette.inactive
    };
    let text_fg = if face.active { theme.foreground } else { theme.muted };
    let body = Style::default().fg(text_fg).bg(pill);
    let mut title_style = body;
    if face.active {
        title_style = title_style.add_modifier(Modifier::BOLD);
    }
    if face.preview {
        title_style = title_style.add_modifier(Modifier::ITALIC);
    }
    let icon_color = if face.active { face.icon_color } else { blend_colors(face.icon_color, theme.muted, 0.5) };
    let (glyph, kind) = button(face);
    let button_fg = match kind {
        ButtonKind::Close if face.hovered => theme.error,
        ButtonKind::Close => text_fg,
        ButtonKind::Pin => theme.primary,
        ButtonKind::Modified => theme.warning,
        ButtonKind::None => text_fg,
    };
    let title = fit_title(&face.title, MAX_TITLE);
    let padding = " ".repeat(face.title.width().min(MAX_TITLE).saturating_sub(title.width()));
    let cap = Style::default().fg(pill).bg(palette.bar);
    Line::from(vec![
        Span::styled(icons::TAB_CAP_LEFT, cap),
        Span::styled(" ", body),
        Span::styled(face.icon, Style::default().fg(icon_color).bg(pill)),
        Span::styled(" ", body),
        Span::styled(format!("{title}{padding}"), title_style),
        Span::styled(" ", body),
        Span::styled(glyph, Style::default().fg(button_fg).bg(pill)),
        Span::styled(" ", body),
        Span::styled(icons::TAB_CAP_RIGHT, cap),
    ])
}

/// Where the button of a tab `tab_columns` wide drawn from column `start` sits (3 columns: the space on each side
/// makes the target easy to hit).
fn button_columns(title_width: usize) -> (usize, usize) {
    (4 + title_width, 3)
}

/// Draw the bar into `area` (one row) and record what was drawn for the mouse.
pub fn render_tab_bar(f: &mut Frame, app: &mut App, area: Rect) {
    let tabs = &mut app.state.tabs;
    tabs.bar = area;
    tabs.hits.clear();
    tabs.scroll_left = None;
    tabs.scroll_right = None;
    if area.width == 0 || area.height == 0 {
        return;
    }
    let palette = palette(app);
    f.render_widget(Paragraph::new("").style(Style::default().bg(palette.bar)), area);
    let count = app.state.tabs.tabs.len();
    if count == 0 || area.width < 10 {
        return;
    }
    let titles = app.tab_titles();
    let widths: Vec<usize> = titles.iter().map(|title| tab_width(title)).collect();
    let strip = TabStrip { widths: widths.clone() };
    let total: usize = widths.iter().sum::<usize>() + GAP * (count - 1);
    let overflow = total > area.width as usize;
    // The strip leaves a column and a gap for the scroll arrows at each end when the tabs overflow.
    let view = if overflow { Rect::new(area.x + 2, area.y, area.width.saturating_sub(4), 1) } else { area };
    let view_width = view.width as usize;

    let active = app.state.tabs.active.min(count - 1);
    let mut viewport = row_viewport::settle(&strip, app.state.tabs.viewport);
    if overflow {
        if let Some(delta) = app.state.tabs.wheel.take() {
            viewport = row_viewport::apply_wheel(&strip, viewport, delta, view_width);
        }
        let key = (active, count, area.width);
        if app.state.tabs.followed != Some(key) {
            viewport = row_viewport::follow_cursor(&strip, viewport, CursorRows { unit: active, first_row: 0, last_row: widths[active].saturating_sub(1) }, view_width, 0);
            app.state.tabs.followed = Some(key);
        }
        viewport = row_viewport::settle(&strip, viewport.min(row_viewport::last_page(&strip, view_width)));
    } else {
        // Everything fits: nothing is scrolled, and drop wheel notches that arrived meanwhile.
        app.state.tabs.wheel.take();
        viewport = RowViewport::default();
        app.state.tabs.followed = None;
    }
    app.state.tabs.viewport = viewport;

    let theme = app.state.theme.clone();
    let hover = app.state.tabs.hover;
    let mut x = view.x as i64 - viewport.clip as i64;
    let mut hits: Vec<TabHit> = Vec::new();
    let mut index = viewport.top;
    let right = view.right() as i64;
    let buffer: &mut Buffer = f.buffer_mut();
    while index < count && x < right {
        let width = widths[index] as i64;
        let kind_icon = icons::kind_icon(app.tab_kind(index), &theme);
        let face = TabFace { title: titles[index].clone(), icon: kind_icon.0, icon_color: kind_icon.1, active: index == active, hovered: hover == Some(index), preview: app.state.tabs.tabs[index].preview, pinned: app.state.tabs.tabs[index].pinned, modified: app.state.tabs.tabs[index].modified };
        let line = tab_line(app, &palette, &face);
        let mut scratch = Buffer::empty(Rect::new(0, 0, widths[index] as u16, 1));
        Paragraph::new(line).render(scratch.area, &mut scratch);
        let first = (view.x as i64 - x).max(0);
        let last = width.min(right - x);
        for column in first..last {
            let target = ((x + column) as u16, area.y);
            if let Some(cell) = buffer.cell_mut(target) {
                *cell = scratch[(column as u16, 0)].clone();
            }
        }
        let visible = Rect::new((x + first) as u16, area.y, (last - first).max(0) as u16, 1);
        let title_width = widths[index] - CHROME;
        let (offset, span) = button_columns(title_width);
        let button_from = x + offset as i64;
        let close = (button_from >= view.x as i64 && button_from + span as i64 <= right).then(|| Rect::new(button_from as u16, area.y, span as u16, 1));
        if visible.width > 0 {
            hits.push(TabHit { index, rect: visible, close });
        }
        x += width + GAP as i64;
        index += 1;
    }
    app.state.tabs.hits = hits;

    if overflow {
        let more_left = viewport.top > 0 || viewport.clip > 0;
        let more_right = index < count || x - GAP as i64 > right;
        let arrow = |hidden: bool| Style::default().fg(if hidden { theme.primary } else { theme.border }).bg(palette.bar).add_modifier(if hidden { Modifier::BOLD } else { Modifier::empty() });
        let left_cell = Rect::new(area.x, area.y, 1, 1);
        let right_cell = Rect::new(area.right() - 1, area.y, 1, 1);
        f.render_widget(Paragraph::new(icons::TAB_SCROLL_LEFT).style(arrow(more_left)), left_cell);
        f.render_widget(Paragraph::new(icons::TAB_SCROLL_RIGHT).style(arrow(more_right)), right_cell);
        app.state.tabs.scroll_left = Some(Rect::new(area.x, area.y, 2, 1));
        app.state.tabs.scroll_right = Some(Rect::new(area.right() - 2, area.y, 2, 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_cut_with_an_ellipsis_at_the_limit() {
        assert_eq!(fit_title("short", MAX_TITLE), "short");
        let long = "a".repeat(40);
        let fitted = fit_title(&long, MAX_TITLE);
        assert_eq!(fitted.width(), MAX_TITLE);
        assert!(fitted.ends_with('…'));
        // Wide characters never overflow the limit.
        assert!(fit_title(&"漢".repeat(30), MAX_TITLE).width() <= MAX_TITLE);
    }

    #[test]
    fn a_tab_is_as_wide_as_its_chrome_and_title() {
        assert_eq!(tab_width("Beta"), CHROME + 4);
        assert_eq!(tab_width(&"x".repeat(100)), CHROME + MAX_TITLE, "long titles are capped");
    }

    #[test]
    fn each_tab_is_a_unit_as_tall_as_it_is_wide_plus_its_gap() {
        let strip = TabStrip { widths: vec![10, 12] };
        assert_eq!((strip.unit_count(), strip.unit_height(0), strip.unit_height(1), strip.unit_height(2)), (2, 11, 13, 0));
        // The shared viewport code scrolls it by columns and never past the last page.
        let page = row_viewport::last_page(&strip, 15);
        assert_eq!(page, RowViewport { top: 0, clip: 9 }, "24 columns of tabs in 15 leave 9 scrolled off");
        let moved = row_viewport::apply_wheel(&strip, RowViewport::default(), 100, 15);
        assert_eq!(moved, page);
    }

    #[test]
    fn the_button_columns_cover_the_button_and_its_spaces() {
        let (from, span) = button_columns(5);
        // cap, space, icon, space, title(5), [space, button, space], cap
        assert_eq!((from, span), (9, 3));
        assert_eq!(from + span + 1, CHROME + 5);
    }
}
