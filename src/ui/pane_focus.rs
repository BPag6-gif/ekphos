//! Very light focus highlighting: the focused pane's inner area gets a faint background tint (`Theme::focus_bg`)
//! that fades in over a few frames when focus moves. It is a post-pass over the already rendered buffer, so every
//! pane renderer stays unaware of it; only cells that sit on the plain pane background are patched, which leaves
//! selections, line highlights, code-block backgrounds, images and big-heading `Skip` cells untouched.
use std::time::{Duration, Instant};

use ratatui::{buffer::Buffer, layout::Rect, style::Color};
use ratatui::buffer::CellDiffOption;

use crate::app::{App, Focus, Mode};
use crate::config::{blend_colors, derive_focus_bg, StyleMode, Theme};

/// How long the tint takes to fade in after focus moves.
pub const FADE: Duration = Duration::from_millis(150);
/// Minimum spacing of the extra frames drawn while fading (~60 fps).
const FRAME: Duration = Duration::from_millis(16);

/// Tracks the pane the tint is on and how far its fade-in has progressed.
#[derive(Debug, Clone, Copy)]
pub struct PaneFocusFade {
    focus: Option<Focus>,
    since: Option<Instant>,
    last_frame: Option<Instant>,
    settled: bool,
}

impl Default for PaneFocusFade {
    fn default() -> Self {
        Self { focus: None, since: None, last_frame: None, settled: true }
    }
}

impl PaneFocusFade {
    /// Eased tint strength (0..=1) for a frame drawn at `now` with `focus` active. A focus change restarts the
    /// fade; the very first frame is fully tinted (nothing to fade from).
    pub fn progress(&mut self, focus: Focus, now: Instant) -> f32 {
        if self.focus != Some(focus) {
            self.settled = self.focus.is_none();
            self.focus = Some(focus);
            self.since = Some(now);
        }
        self.last_frame = Some(now);
        if self.settled {
            return 1.0;
        }
        let elapsed = now.saturating_duration_since(self.since.unwrap_or(now));
        if elapsed >= FADE {
            self.settled = true;
            return 1.0;
        }
        let t = elapsed.as_secs_f32() / FADE.as_secs_f32();
        1.0 - (1.0 - t).powi(3)
    }

    /// Whether the fade needs frames beyond the usual event-driven ones: a fade is running, or focus moved since
    /// the last frame was drawn.
    pub fn animating(&self, focus: Focus) -> bool {
        !self.settled || self.focus.is_some_and(|shown| shown != focus)
    }

    /// Whether a frame is due at `now`: at once after a focus change, then at most one per [`FRAME`] so the loop
    /// never spins.
    pub fn frame_due(&self, focus: Focus, now: Instant) -> bool {
        let moved = self.focus.is_some_and(|shown| shown != focus);
        moved || (self.animating(focus) && self.last_frame.is_none_or(|last| now.saturating_duration_since(last) >= FRAME))
    }
}

impl App {
    /// The pane that currently holds focus: the editor counts as the content pane.
    pub fn focused_pane(&self) -> Focus {
        if self.editor.mode == Mode::Edit {
            Focus::Content
        } else {
            self.state.focus
        }
    }

    /// Drives the fade from the background poll: `(redraw now, keep polling)`.
    pub fn tick_pane_focus(&self) -> (bool, bool) {
        let focus = self.focused_pane();
        if self.state.config.transparent_bg || !self.state.pane_focus.animating(focus) {
            return (false, false);
        }
        (self.state.pane_focus.frame_due(focus, self.dependencies.clock.now()), true)
    }
}

/// The part of `area` the tint covers: inside the border, or past the focus-bar column in the flat style.
fn tinted_area(style: StyleMode, area: Rect) -> Rect {
    match style {
        StyleMode::Outlined => Rect::new(area.x.saturating_add(1), area.y.saturating_add(1), area.width.saturating_sub(2), area.height.saturating_sub(2)),
        StyleMode::Flat => Rect::new(area.x.saturating_add(1), area.y, area.width.saturating_sub(1), area.height),
    }
}

/// Patch the focused pane `area` of `buf` with the focus tint at `strength` (0..=1, see [`PaneFocusFade::progress`]).
pub fn tint_pane(buf: &mut Buffer, area: Rect, style: StyleMode, theme: &Theme, strength: f32) {
    if strength <= 0.0 {
        return;
    }
    let area = tinted_area(style, area).intersection(buf.area);
    let is_pane_base = |bg: Color| bg == Color::Reset || [theme.background, theme.sidebar.background, theme.content.background, theme.outline.background].contains(&bg) || (style.is_flat() && (bg == theme.flat.surface || bg == theme.flat.content_bg));
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let Some(cell) = buf.cell_mut((x, y)) else { continue };
            // Image and big-heading cells are never touched (half blocks carry image pixels in their colours).
            if cell.diff_option == CellDiffOption::Skip || matches!(cell.symbol(), "▀" | "▄") {
                continue;
            }
            let bg = cell.bg;
            if !is_pane_base(bg) {
                continue;
            }
            let (from, to) = if bg == Color::Reset { (theme.background, theme.focus_bg) } else if bg == theme.background { (bg, theme.focus_bg) } else { (bg, derive_focus_bg(bg, Color::Reset)) };
            cell.bg = blend_colors(from, to, strength);
        }
    }
}

/// Tint the focused pane among the three main-row chunks (`[sidebar, content or canvas, outline or docs]`).
pub fn apply(f: &mut ratatui::Frame, app: &mut App, panes: &[Rect]) {
    if app.state.config.transparent_bg {
        return;
    }
    let focus = app.focused_pane();
    let now = app.dependencies.clock.now();
    let strength = app.state.pane_focus.progress(focus, now);
    let index = match focus {
        Focus::Sidebar => 0,
        Focus::Content => 1,
        Focus::Outline => 2,
    };
    if let Some(area) = panes.get(index) {
        tint_pane(f.buffer_mut(), *area, app.state.config.style, &app.state.theme, strength);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ThemeFile;
    use crate::ui::tests::GoldenApp;
    use ratatui::style::Style;
    use ratatui::{backend::TestBackend, Terminal};

    fn theme() -> Theme {
        Theme::from_file(&ThemeFile::default())
    }

    fn painted(theme: &Theme, area: Rect) -> Buffer {
        let mut buf = Buffer::empty(area);
        for cell in buf.content.iter_mut() {
            cell.set_style(Style::default().bg(theme.background));
        }
        buf
    }

    #[test]
    fn tint_covers_the_inner_area_of_the_focused_pane_only() {
        let theme = theme();
        let area = Rect::new(0, 0, 10, 6);
        let mut buf = painted(&theme, Rect::new(0, 0, 20, 6));
        tint_pane(&mut buf, area, StyleMode::Outlined, &theme, 1.0);
        assert_eq!(buf[(1, 1)].bg, theme.focus_bg);
        assert_eq!(buf[(8, 4)].bg, theme.focus_bg);
        for edge in [(0, 0), (9, 3), (3, 0), (3, 5), (0, 3)] {
            assert_eq!(buf[edge].bg, theme.background, "the border cell {edge:?} is not tinted");
        }
        assert_eq!(buf[(15, 3)].bg, theme.background, "the neighbouring pane keeps its background");
    }

    #[test]
    fn selection_line_highlight_and_code_backgrounds_survive_the_tint() {
        let theme = theme();
        let mut buf = painted(&theme, Rect::new(0, 0, 10, 6));
        let kept = [(2, 2, theme.selection), (3, 2, theme.editor.active_line_bg), (4, 2, theme.editor.hover_line_bg), (5, 2, theme.content.code_background), (6, 2, Color::Rgb(1, 2, 3))];
        for (x, y, bg) in kept {
            buf[(x, y)].set_bg(bg);
        }
        tint_pane(&mut buf, Rect::new(0, 0, 10, 6), StyleMode::Outlined, &theme, 1.0);
        for (x, y, bg) in kept {
            assert_eq!(buf[(x, y)].bg, bg, "({x},{y}) keeps its own background");
        }
        assert_eq!(buf[(7, 2)].bg, theme.focus_bg);
    }

    #[test]
    fn skip_cells_and_half_block_image_cells_are_never_touched() {
        let theme = theme();
        let mut buf = painted(&theme, Rect::new(0, 0, 10, 6));
        buf[(2, 2)].set_diff_option(CellDiffOption::Skip);
        buf[(3, 2)].set_symbol("▀");
        buf[(4, 2)].set_diff_option(CellDiffOption::ForcedWidth(std::num::NonZeroU16::new(4).unwrap()));
        tint_pane(&mut buf, Rect::new(0, 0, 10, 6), StyleMode::Outlined, &theme, 1.0);
        assert_eq!(buf[(2, 2)].bg, theme.background);
        assert_eq!(buf[(3, 2)].bg, theme.background);
        assert_eq!(buf[(5, 2)].bg, theme.focus_bg);
    }

    #[test]
    fn partial_strength_blends_and_zero_strength_changes_nothing() {
        let theme = theme();
        let mut half = painted(&theme, Rect::new(0, 0, 10, 6));
        let mut none = half.clone();
        tint_pane(&mut half, Rect::new(0, 0, 10, 6), StyleMode::Outlined, &theme, 0.5);
        tint_pane(&mut none, Rect::new(0, 0, 10, 6), StyleMode::Outlined, &theme, 0.0);
        assert_eq!(half[(3, 3)].bg, blend_colors(theme.background, theme.focus_bg, 0.5));
        assert_ne!(half[(3, 3)].bg, theme.focus_bg);
        assert_eq!(none[(3, 3)].bg, theme.background);
    }

    #[test]
    fn terminal_default_cells_tint_from_the_theme_background() {
        let theme = theme();
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 6));
        tint_pane(&mut buf, Rect::new(0, 0, 10, 6), StyleMode::Outlined, &theme, 1.0);
        assert_eq!(buf[(3, 3)].bg, theme.focus_bg);
    }

    #[test]
    fn flat_style_tints_past_the_focus_bar_column() {
        let theme = theme();
        let mut buf = painted(&theme, Rect::new(0, 0, 10, 6));
        tint_pane(&mut buf, Rect::new(0, 0, 10, 6), StyleMode::Flat, &theme, 1.0);
        assert_eq!(buf[(0, 3)].bg, theme.background, "the accent bar column is left alone");
        assert_eq!(buf[(1, 0)].bg, theme.focus_bg);
    }

    #[test]
    fn fade_starts_full_on_the_first_frame_then_eases_in_after_a_focus_change() {
        let t0 = Instant::now();
        let mut fade = PaneFocusFade::default();
        assert_eq!(fade.progress(Focus::Sidebar, t0), 1.0);
        assert!(!fade.animating(Focus::Sidebar));
        assert!(fade.animating(Focus::Content), "focus moved since the last frame");
        assert_eq!(fade.progress(Focus::Content, t0), 0.0, "the fade restarts at nothing");
        let mut last = 0.0;
        for ms in [30, 60, 90, 120] {
            let p = fade.progress(Focus::Content, t0 + Duration::from_millis(ms));
            assert!(p > last && p < 1.0, "{ms}ms: {p}");
            last = p;
        }
        assert!(fade.animating(Focus::Content));
        assert_eq!(fade.progress(Focus::Content, t0 + FADE), 1.0);
        assert!(!fade.animating(Focus::Content), "settled: no more extra frames");
        assert_eq!(fade.progress(Focus::Content, t0 + FADE * 3), 1.0);
    }

    #[test]
    fn fade_frames_are_rate_limited_so_the_loop_never_spins() {
        let t0 = Instant::now();
        let mut fade = PaneFocusFade::default();
        fade.progress(Focus::Sidebar, t0);
        fade.progress(Focus::Outline, t0);
        assert!(!fade.frame_due(Focus::Outline, t0 + Duration::from_millis(5)));
        assert!(fade.frame_due(Focus::Outline, t0 + FRAME));
        assert!(fade.frame_due(Focus::Sidebar, t0), "a pending focus change always wants a frame");
    }

    fn draw(fixture: &mut GoldenApp) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| crate::ui::render(frame, &mut fixture.app)).unwrap().buffer.clone()
    }

    /// Sampled empty cells well inside the sidebar, content and outline panes of a 100x30 frame.
    const SAMPLES: [(u16, u16); 3] = [(4, 25), (50, 25), (90, 25)];

    fn settled(fixture: &mut GoldenApp, focus: Focus) -> Buffer {
        fixture.app.state.focus = focus;
        fixture.app.state.pane_focus = PaneFocusFade::default();
        draw(fixture)
    }

    #[test]
    fn exactly_the_focused_pane_is_tinted_in_the_real_frame() {
        let mut fixture = GoldenApp::new();
        let theme = fixture.app.state.theme.clone();
        for (index, focus) in [Focus::Sidebar, Focus::Content, Focus::Outline].into_iter().enumerate() {
            let buf = settled(&mut fixture, focus);
            for (pane, sample) in SAMPLES.into_iter().enumerate() {
                let want = if pane == index { theme.focus_bg } else { theme.background };
                assert_eq!(buf[sample].bg, want, "{focus:?} focused, pane {pane}");
            }
        }
    }

    #[test]
    fn the_sidebar_divider_row_is_tinted_like_the_rest_of_the_focused_pane() {
        let mut fixture = GoldenApp::new();
        let theme = fixture.app.state.theme.clone();
        for (focus, want) in [(Focus::Sidebar, theme.focus_bg), (Focus::Content, theme.background)] {
            let buf = settled(&mut fixture, focus);
            let divider_y = crate::ui::sidebar::sidebar_divider_row(fixture.app.state.sidebar_area);
            assert_eq!(buf[(4, divider_y)].symbol(), "─");
            assert_eq!(buf[(4, divider_y)].bg, want, "{focus:?} focused");
            assert_eq!(buf[(4, divider_y)].bg, buf[SAMPLES[0]].bg, "same tint as the empty list area");
        }
    }

    #[test]
    fn a_theme_switch_retints_with_the_new_themes_focus_colour() {
        let mut fixture = GoldenApp::new();
        let before = settled(&mut fixture, Focus::Content)[SAMPLES[1]].bg;
        let light = crate::palette_themes::all().iter().filter_map(|name| crate::palette_themes::theme_by_name(&crate::palette_themes::theme_name(*name))).find(|t| matches!(t.background, Color::Rgb(r, ..) if r > 200)).expect("a light palette theme");
        fixture.app.state.theme = light.clone();
        let after = draw(&mut fixture)[SAMPLES[1]].bg;
        assert_ne!(before, after);
        assert_eq!(after, light.focus_bg);
    }

    #[test]
    fn editing_counts_as_the_content_pane_being_focused() {
        let mut fixture = GoldenApp::new();
        fixture.app.state.focus = Focus::Sidebar;
        fixture.app.editor.mode = Mode::Edit;
        assert_eq!(fixture.app.focused_pane(), Focus::Content);
    }

    #[test]
    fn a_focus_change_asks_for_fade_frames_until_it_settles() {
        let mut fixture = GoldenApp::new();
        settled(&mut fixture, Focus::Sidebar);
        assert_eq!(fixture.app.tick_pane_focus(), (false, false), "idle: no extra redraws");
        fixture.app.state.focus = Focus::Content;
        assert_eq!(fixture.app.tick_pane_focus(), (true, true));
        draw(&mut fixture);
        let (_, keep_polling) = fixture.app.tick_pane_focus();
        assert!(keep_polling, "the fade is still running right after the change");
        fixture.app.state.pane_focus.progress(Focus::Content, Instant::now() + FADE * 2);
        assert_eq!(fixture.app.tick_pane_focus(), (false, false), "settled again");
    }

    #[test]
    fn transparent_backgrounds_are_never_tinted() {
        let mut fixture = GoldenApp::new();
        fixture.app.state.config.transparent_bg = true;
        let buf = settled(&mut fixture, Focus::Sidebar);
        assert_eq!(buf[SAMPLES[0]].bg, Color::Reset);
        assert_eq!(fixture.app.tick_pane_focus(), (false, false));
    }
}
