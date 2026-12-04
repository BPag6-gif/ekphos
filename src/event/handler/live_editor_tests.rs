//! Live (WYSIWYG) editor mode: rendered blocks around a source cursor block, healing, clicks and scrolling.
use super::*;
use crate::app::AppDependencies;
use ratatui::backend::TestBackend;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

struct LiveApp {
    app: App,
    root: PathBuf,
    terminal: Terminal<TestBackend>,
}

impl LiveApp {
    fn new(content: &str, height: u16) -> Self {
        let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ekphos-live-{}-{id}", std::process::id()));
        let vault = root.join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        let note = vault.join("Live.md");
        std::fs::write(&note, content).unwrap();
        let config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, ..Default::default() };
        let mut app = App::new_injected(config, vault, None, AppDependencies::headless(root.join("config"), root.join("cache")));
        app.state.show_welcome = false;
        app.state.show_changelog = false;
        app.state.dialog = DialogState::None;
        assert!(app.select_note_by_path(&note));
        app.state.focus = Focus::Content;
        app.state.config.editor.live_editor = true;
        app.enter_edit_mode();
        let mut fixture = Self { app, root, terminal: Terminal::new(TestBackend::new(90, height)).unwrap() };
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

    /// Text of each editor row inside the border.
    fn rows(&self) -> Vec<String> {
        let area = self.app.editor.editor_area;
        let buffer = self.terminal.backend().buffer();
        (area.y + 1..area.bottom().saturating_sub(1)).map(|y| (area.x + 1..area.right().saturating_sub(1)).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>().trim_end().to_string()).collect()
    }

    fn row_with(&self, needle: &str) -> Option<usize> {
        self.rows().iter().position(|row| row.contains(needle))
    }

    fn has(&self, needle: &str) -> bool {
        self.row_with(needle).is_some()
    }

    fn click(&mut self, column: u16, row: u16) {
        handle_mouse_event(&mut self.app, crossterm::event::MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column, row, modifiers: KeyModifiers::NONE });
        handle_mouse_event(&mut self.app, crossterm::event::MouseEvent { kind: MouseEventKind::Up(MouseButton::Left), column, row, modifiers: KeyModifiers::NONE });
        self.draw();
    }

    fn wheel(&mut self, down: bool, times: usize) {
        let area = self.app.editor.editor_area;
        let kind = if down { MouseEventKind::ScrollDown } else { MouseEventKind::ScrollUp };
        for _ in 0..times {
            handle_mouse_event(&mut self.app, crossterm::event::MouseEvent { kind, column: area.x + 3, row: area.y + 2, modifiers: KeyModifiers::NONE });
        }
        self.draw();
    }
}

impl Drop for LiveApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

const NOTE: &str = "## Heading two\n\nSome **bold** text\n\n- item one\n- [ ] task item\n";

#[test]
fn non_cursor_blocks_render_and_the_cursor_block_is_source() {
    let mut fixture = LiveApp::new(NOTE, 20);
    fixture.cursor_to(0, 0);
    let rows = fixture.rows();
    assert!(fixture.has("## Heading two"), "cursor line must be raw source: {rows:#?}");
    assert!(fixture.has("Some bold text") && !fixture.has("**bold**"), "bold must render without markers: {rows:#?}");
    assert!(fixture.has("• item one"), "list must render with a bullet: {rows:#?}");
    assert!(fixture.has("[ ] task item") && !fixture.has("- [ ]"), "task must render as a checkbox: {rows:#?}");
    // Moving the cursor swaps which block is source.
    handle_key_event(&mut fixture.app, crossterm::event::KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)).unwrap();
    handle_key_event(&mut fixture.app, crossterm::event::KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)).unwrap();
    fixture.draw();
    assert_eq!(fixture.app.editor.cursor().0, 2);
    let rows = fixture.rows();
    assert!(fixture.has("Some **bold** text"), "the cursor line shows its markers: {rows:#?}");
    assert!(fixture.has("Heading two") && !fixture.has("## Heading"), "the heading renders once the cursor leaves: {rows:#?}");
}

#[test]
fn flag_off_shows_plain_source_and_clears_the_live_geometry() {
    let mut fixture = LiveApp::new(NOTE, 20);
    assert!(fixture.app.editor.live_rows().is_some());
    fixture.app.state.config.editor.live_editor = false;
    fixture.draw();
    assert!(fixture.app.editor.live_rows().is_none());
    assert!(fixture.has("## Heading two") && fixture.has("Some **bold** text") && fixture.has("- item one"), "{:#?}", fixture.rows());
}

#[test]
fn an_unclosed_fence_being_typed_does_not_turn_later_blocks_into_code() {
    let mut fixture = LiveApp::new("# Title\n```rust\nfn x\n\n## Later\n**bold** text\n", 20);
    fixture.cursor_to(2, 4);
    let rows = fixture.rows();
    assert!(fixture.has("```rust") && fixture.has("fn x"), "the unfinished block is source: {rows:#?}");
    assert!(fixture.has("Later") && !fixture.has("## Later"), "later heading still renders: {rows:#?}");
    assert!(fixture.has("bold text") && !fixture.has("**bold**"), "later prose still renders: {rows:#?}");
    let later = fixture.row_with("Later").unwrap();
    let area = fixture.app.editor.editor_area;
    let cell = &fixture.terminal.backend().buffer()[(area.x + 4, area.y + 1 + later as u16)];
    assert_ne!(cell.bg, fixture.app.state.theme.content.code_background, "the later heading must not be drawn as code");
}

#[test]
fn an_unclosed_fence_previews_healed_when_the_cursor_is_elsewhere() {
    let mut fixture = LiveApp::new("intro\n```rust\nfn x\n\nafter\n", 20);
    fixture.cursor_to(0, 0);
    let rows = fixture.rows();
    assert!(!fixture.has("```"), "the healed fence renders as a code block: {rows:#?}");
    assert!(fixture.has("│ fn x"), "code line drawn in the code block: {rows:#?}");
    assert_eq!((fixture.app.editor.line_count(), fixture.app.editor.line(1)), (5, Some("```rust")), "healing never changes the buffer");
}

#[test]
fn unclosed_display_math_previews_healed() {
    let mut fixture = LiveApp::new("intro\n$$\n\\frac{1}{2\n\nafter\n", 20);
    fixture.cursor_to(0, 0);
    let rows = fixture.rows();
    assert!(!fixture.has("$$") && !fixture.has("\\frac"), "the open $$ block is previewed as math: {rows:#?}");
    assert!(fixture.has("after"), "{rows:#?}");
    assert_eq!(fixture.app.editor.line(2), Some("\\frac{1}{2"), "healing never changes the buffer");
}

#[test]
fn clicking_a_rendered_block_moves_the_cursor_there_and_reveals_it() {
    let mut fixture = LiveApp::new(NOTE, 20);
    fixture.cursor_to(5, 0);
    let row = fixture.row_with("Some bold text").expect("rendered paragraph on screen");
    let area = fixture.app.editor.editor_area;
    fixture.click(area.x + 4, area.y + 1 + row as u16);
    assert_eq!(fixture.app.editor.cursor().0, 2, "click lands on the clicked block's source line");
    assert!(fixture.has("Some **bold** text"), "{:#?}", fixture.rows());
    // A plain paragraph maps the click to the exact column.
    let mut fixture = LiveApp::new("first\n\nplain words here\n", 20);
    fixture.cursor_to(0, 0);
    let row = fixture.row_with("plain words here").unwrap();
    let column = fixture.rows()[row].find("words").unwrap() as u16;
    fixture.click(area.x + 1 + column, area.y + 1 + row as u16);
    assert_eq!(fixture.app.editor.cursor(), (2, 6));
}

#[test]
fn live_wheel_scrolls_through_the_shared_row_viewport() {
    use crate::ui::row_viewport::tests::wheel_calls;
    let note: String = (0..60).map(|index| format!("## Heading {index}\n\nParagraph **{index}**\n\n")).collect();
    let mut fixture = LiveApp::new(&note, 14);
    fixture.cursor_to(0, 0);
    let before = fixture.rows();
    let start = wheel_calls();
    fixture.wheel(true, 2);
    assert_eq!(wheel_calls(), start + 1, "the live editor applies the accumulated wheel once, through row_viewport::apply_wheel");
    let viewport = fixture.app.editor.viewport();
    assert!(viewport > crate::ui::row_viewport::RowViewport::default(), "the viewport moved: {viewport:?}");
    let after = fixture.rows();
    assert_eq!(after[..before.len() - 2], before[2..], "two notches move the view exactly two rows, no reflow");
    assert_eq!(fixture.app.editor.cursor(), (0, 0), "the wheel leaves the cursor (and so the layout) alone");
    fixture.wheel(true, 3000);
    let end = fixture.rows();
    assert!(end.iter().any(|row| row.contains("59")), "the last block is reachable: {end:#?}");
    let last_text = end.iter().rposition(|row| !row.is_empty()).unwrap();
    assert!(end[last_text].contains("Paragraph 59") && last_text + 2 >= end.len(), "the document end sits at the bottom (then its trailing blank line): {end:#?}");
    fixture.wheel(false, 1);
    assert_eq!(fixture.rows()[1..], end[..end.len() - 1], "one notch up moves exactly one row");
    // Moving the cursor brings the viewport back to it.
    handle_key_event(&mut fixture.app, crossterm::event::KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)).unwrap();
    fixture.draw();
    assert_eq!(fixture.app.editor.cursor().0, 1);
    assert!(fixture.app.editor.cursor_screen_row().is_some(), "the viewport follows the cursor again");
    assert!(fixture.has("Paragraph 0") && !fixture.has("Paragraph 59"), "{:#?}", fixture.rows());
}

fn big_cells(fixture: &LiveApp) -> Vec<(u16, u16, String)> {
    let buffer = fixture.terminal.backend().buffer();
    let mut found = Vec::new();
    for y in 0..buffer.area.height {
        for x in 0..buffer.area.width {
            if matches!(buffer[(x, y)].diff_option, ratatui::buffer::CellDiffOption::ForcedWidth(_)) {
                found.push((x, y, buffer[(x, y)].symbol().to_string()));
            }
        }
    }
    found
}

#[test]
fn rendered_heading_blocks_are_big_and_the_cursor_block_stays_raw_source() {
    let mut fixture = LiveApp::new("## Heading two\n\nSome text\n", 20);
    fixture.cursor_to(2, 0);
    assert!(big_cells(&fixture).is_empty(), "support off: no escape at all");
    assert_eq!(fixture.row_with("Some text"), Some(2));
    fixture.app.state.big_text_supported = true;
    fixture.cursor_to(2, 1);
    let cells = big_cells(&fixture);
    assert_eq!(cells.len(), 1, "{:?}", fixture.rows());
    assert!(cells[0].2.contains("\x1b]66;s=3:n=3:d=4:w=3:v=2;Head"), "{:?}", cells[0].2);
    assert_eq!(fixture.row_with("Some text"), Some(4), "the big H2 took three rows, the block height follows");
    // Cursor into the heading: raw source at normal size, no multicell glyph.
    fixture.cursor_to(0, 3);
    assert!(big_cells(&fixture).is_empty());
    assert!(fixture.has("## Heading two"), "{:#?}", fixture.rows());
    assert_eq!(fixture.row_with("Some text"), Some(2));
    // Back out: big again, and the editor's own row geometry agrees with what is drawn (a click on any of the
    // heading's three rows lands in the heading block).
    fixture.cursor_to(2, 0);
    assert_eq!(big_cells(&fixture).len(), 1);
    let area = fixture.app.editor.editor_area;
    let text_row = fixture.row_with("Some text").unwrap() as u16;
    assert_eq!(text_row, 4, "blank line is the row above the text");
    for row in 0..3u16 {
        fixture.cursor_to(2, 0);
        fixture.click(area.x + 8, area.y + 1 + row);
        assert_eq!(fixture.app.editor.cursor().0, 0, "click on row {row} of the heading targets the heading line");
    }
    // An H3 is a two-row block: the text below follows after two rows and a blank.
    let mut fixture = LiveApp::new("### Heading three\n\nSome text\n", 20);
    fixture.app.state.big_text_supported = true;
    fixture.cursor_to(2, 1);
    let cells = big_cells(&fixture);
    assert_eq!(cells.len(), 1);
    assert!(cells[0].2.contains("\x1b]66;s=2:n=3:d=4:w=3:v=2;Head"), "{:?}", cells[0].2);
    assert_eq!(fixture.row_with("Some text"), Some(3), "the big H3 took two rows");
    // H4 stays at normal size: no glyph, one row.
    let mut fixture = LiveApp::new("#### Heading four\n\nSome text\n", 20);
    fixture.app.state.big_text_supported = true;
    fixture.cursor_to(2, 1);
    assert!(big_cells(&fixture).is_empty());
    assert_eq!(fixture.row_with("Some text"), Some(2));
}

#[test]
fn rendered_nested_quotes_use_the_configured_step_and_clicks_land_on_the_clicked_word() {
    for indent in [1u16, 3] {
        let mut fixture = LiveApp::new("first\n\n> > quoted words here\n\nlast\n", 20);
        fixture.app.state.config.content.blockquote_indent = indent;
        fixture.cursor_to(0, 0);
        let bars = format!("┃{}", " ".repeat(indent as usize)).repeat(2);
        let row = fixture.row_with(&format!("{bars}quoted words here")).unwrap_or_else(|| panic!("indent {indent}: {:#?}", fixture.rows()));
        let area = fixture.app.editor.editor_area;
        let column = fixture.rows()[row][..fixture.rows()[row].find("words").unwrap()].chars().count() as u16;
        fixture.click(area.x + 1 + column, area.y + 1 + row as u16);
        assert_eq!(fixture.app.editor.cursor(), (2, "> > quoted ".len()), "indent {indent}: a click on a word of a nested quote lands on that word");
    }
}

#[test]
fn the_raw_cursor_block_of_a_nested_quote_keeps_its_source_markers() {
    let mut fixture = LiveApp::new("first\n\n> > > deep quote\n", 20);
    fixture.cursor_to(2, 0);
    assert!(fixture.has("> > > deep quote"), "{:#?}", fixture.rows());
    fixture.cursor_to(0, 0);
    assert!(fixture.has("┃ ┃ ┃ deep quote") && !fixture.has(">"), "{:#?}", fixture.rows());
}
