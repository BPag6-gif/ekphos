//! Row highlighting through the whole app: the cursor line and the hovered line while editing, plain and live.
use super::*;
use crate::app::AppDependencies;
use ratatui::backend::TestBackend;
use ratatui::style::Color;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    app: App,
    root: PathBuf,
    terminal: Terminal<TestBackend>,
}

impl Fixture {
    fn new(content: &str, live: bool) -> Self {
        let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ekphos-linehl-{}-{id}", std::process::id()));
        let vault = root.join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        let note = vault.join("Note.md");
        std::fs::write(&note, content).unwrap();
        let config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, ..Default::default() };
        let mut app = App::new_injected(config, vault, None, AppDependencies::headless(root.join("config"), root.join("cache")));
        app.state.show_welcome = false;
        app.state.show_changelog = false;
        app.state.dialog = DialogState::None;
        assert!(app.select_note_by_path(&note));
        app.state.focus = Focus::Content;
        app.state.config.editor.live_editor = live;
        app.enter_edit_mode();
        let mut fixture = Self { app, root, terminal: Terminal::new(TestBackend::new(90, 20)).unwrap() };
        fixture.draw();
        fixture
    }

    fn draw(&mut self) {
        self.terminal.draw(|frame| crate::ui::render(frame, &mut self.app)).unwrap();
    }

    fn cursor_to(&mut self, row: usize, col: usize) {
        self.app.editor.set_cursor_no_scroll(row, col);
        self.draw();
    }

    fn move_pointer(&mut self, column: u16, row: u16) {
        handle_mouse_event(&mut self.app, crossterm::event::MouseEvent { kind: MouseEventKind::Moved, column, row, modifiers: KeyModifiers::NONE });
        self.draw();
    }

    /// The pointer onto the first row whose text contains `needle`.
    fn hover_text(&mut self, needle: &str) -> u16 {
        let y = self.screen_row_with(needle);
        let x = self.app.editor.editor_area.x + 4;
        self.move_pointer(x, y);
        y
    }

    fn screen_row_with(&self, needle: &str) -> u16 {
        let area = self.app.editor.editor_area;
        let buffer = self.terminal.backend().buffer();
        (area.y + 1..area.bottom() - 1).find(|&y| (area.x + 1..area.right() - 1).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>().contains(needle)).unwrap_or_else(|| panic!("no row shows {needle:?}"))
    }

    /// Backgrounds of the text columns of screen row `y` (inside the border, right of the line-number gutter).
    fn row_bgs(&self, y: u16) -> Vec<Color> {
        let area = self.app.editor.editor_area;
        let buffer = self.terminal.backend().buffer();
        (area.x + 1 + self.app.editor.content_left_offset()..area.right() - 1).map(|x| buffer[(x, y)].bg).collect()
    }

    fn row_is(&self, y: u16, color: Color) -> bool {
        self.row_bgs(y).iter().all(|bg| *bg == color)
    }

    /// The editor's un-highlighted row: the focused pane's faint tint over the theme background.
    fn plain(&self) -> Color {
        self.app.state.theme.focus_bg
    }

    fn active(&self) -> Color {
        self.app.state.theme.editor.active_line_bg
    }

    fn hover(&self) -> Color {
        self.app.state.theme.editor.hover_line_bg
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

const NOTE: &str = "## Heading two\n\nSome **bold** text\n\n- item one\n- [ ] task item\n";
const LONG: &str = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau upsilon phi chi psi omega alpha beta gamma delta epsilon zeta eta theta iota kappa";

#[test]
fn the_cursor_line_of_the_plain_editor_has_the_active_background_across_the_full_width() {
    let mut fixture = Fixture::new(NOTE, false);
    fixture.cursor_to(2, 3);
    let y = fixture.screen_row_with("Some **bold** text");
    assert!(fixture.row_is(y, fixture.active()), "{:?}", fixture.row_bgs(y));
    let other = fixture.screen_row_with("- item one");
    assert!(!fixture.row_is(other, fixture.active()));
    assert_ne!(fixture.active(), fixture.app.state.theme.background);
}

#[test]
fn hovering_tints_the_row_subtly_and_the_active_row_keeps_its_stronger_tint() {
    let mut fixture = Fixture::new(NOTE, false);
    fixture.cursor_to(0, 0);
    let y = fixture.hover_text("- item one");
    assert!(fixture.row_is(y, fixture.hover()), "{:?}", fixture.row_bgs(y));
    assert_ne!(fixture.hover(), fixture.active());
    let active_y = fixture.hover_text("## Heading two");
    assert!(fixture.row_is(active_y, fixture.active()), "the cursor line wins over hover");
    assert!(fixture.row_is(y, fixture.plain()), "the previously hovered row is released");
}

#[test]
fn the_pointer_leaving_the_editor_clears_the_hover_tint() {
    let mut fixture = Fixture::new(NOTE, false);
    fixture.cursor_to(0, 0);
    let y = fixture.hover_text("- item one");
    assert_eq!(fixture.app.editor.hover_row(), Some(y));
    fixture.move_pointer(0, 0);
    assert_eq!(fixture.app.editor.hover_row(), None);
    assert!(fixture.row_is(y, fixture.plain()));
}

#[test]
fn a_selection_background_wins_over_the_line_tints() {
    let mut fixture = Fixture::new(NOTE, false);
    fixture.cursor_to(2, 0);
    fixture.app.editor.start_selection();
    fixture.app.editor.set_cursor_no_scroll(2, 4);
    fixture.draw();
    let y = fixture.screen_row_with("Some **bold** text");
    let area = fixture.app.editor.editor_area;
    let first = area.x + 1 + fixture.app.editor.content_left_offset();
    let buffer = fixture.terminal.backend().buffer();
    assert_eq!(buffer[(first, y)].bg, fixture.app.state.theme.selection, "selected text keeps the selection background");
    assert_eq!(buffer[(first + 10, y)].bg, fixture.active(), "the rest of the line is tinted");
    assert_ne!(buffer[(first + 10, y)].fg, Color::Reset, "foreground colours stay");
}

#[test]
fn every_row_of_a_wrapped_line_is_tinted() {
    let mut fixture = Fixture::new(&format!("short\n{LONG}\ntail\n"), false);
    fixture.app.state.config.editor.line_wrap = true;
    fixture.cursor_to(1, 2);
    let first = fixture.screen_row_with("alpha beta");
    let tinted: Vec<u16> = (first..fixture.app.editor.editor_area.bottom() - 1).take_while(|&y| fixture.row_is(y, fixture.active())).collect();
    assert!(tinted.len() >= 2, "the line wraps onto several rows: {tinted:?}");
    let tail = fixture.screen_row_with("tail");
    assert_eq!(tail, first + tinted.len() as u16, "the next line starts right after the tinted rows and is not tinted");
    assert!(!fixture.row_is(tail, fixture.active()));
    // Hovering the last wrapped row tints them all with the hover colour.
    fixture.cursor_to(0, 0);
    let x = fixture.app.editor.editor_area.x + 4;
    fixture.move_pointer(x, first + tinted.len() as u16 - 1);
    assert!((first..first + tinted.len() as u16).all(|y| fixture.row_is(y, fixture.hover())));
}

#[test]
fn switching_theme_changes_both_line_colours_on_the_next_frame() {
    let mut fixture = Fixture::new(NOTE, false);
    fixture.cursor_to(2, 0);
    let (active, hover) = (fixture.active(), fixture.hover());
    let y = fixture.hover_text("- item one");
    assert!(fixture.row_is(y, hover));
    let cursor_y = fixture.screen_row_with("Some **bold** text");
    assert!(fixture.row_is(cursor_y, active));
    fixture.app.cycle_theme(true);
    fixture.draw();
    let (new_active, new_hover) = (fixture.active(), fixture.hover());
    assert_ne!((new_active, new_hover), (active, hover), "the new theme derives its own line colours");
    assert!(fixture.row_is(cursor_y, new_active), "{:?}", fixture.row_bgs(cursor_y));
    assert!(fixture.row_is(y, new_hover), "{:?}", fixture.row_bgs(y));
}

#[test]
fn the_live_editor_tints_the_source_cursor_block_and_the_hovered_rendered_row() {
    let mut fixture = Fixture::new(NOTE, true);
    fixture.cursor_to(0, 0);
    let cursor_y = fixture.screen_row_with("## Heading two");
    assert!(fixture.row_is(cursor_y, fixture.active()), "{:?}", fixture.row_bgs(cursor_y));
    let y = fixture.hover_text("Some bold text");
    assert!(fixture.row_is(y, fixture.hover()), "a rendered row takes the hover tint: {:?}", fixture.row_bgs(y));
    assert!(fixture.row_is(cursor_y, fixture.active()), "and the cursor line keeps the active one");
    fixture.move_pointer(0, 0);
    assert!(fixture.row_is(y, fixture.plain()));
    // Hovering the cursor's own source row shows the active tint.
    fixture.hover_text("## Heading two");
    assert!(fixture.row_is(cursor_y, fixture.active()));
}
