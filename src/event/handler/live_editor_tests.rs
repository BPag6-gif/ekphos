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

// ---- Clicks land on the source character under the pointer (rendered x -> source column) ----

impl LiveApp {
    /// Screen `(x, y)` of the first cell of `needle` drawn in the editor (`nth` occurrence).
    fn cell_of(&self, needle: &str, nth: usize) -> (u16, u16) {
        let area = self.app.editor.editor_area;
        let buffer = self.terminal.backend().buffer();
        let mut seen = 0;
        for y in area.y + 1..area.bottom().saturating_sub(1) {
            let mut text = String::new();
            let mut starts = Vec::new();
            for x in area.x + 1..area.right().saturating_sub(1) {
                let symbol = buffer[(x, y)].symbol();
                if symbol.is_empty() {
                    continue;
                }
                starts.push((text.len(), x));
                text.push_str(symbol);
            }
            let mut from = 0;
            while let Some(found) = text[from..].find(needle) {
                let at = from + found;
                if seen == nth {
                    return (starts.iter().find(|(offset, _)| *offset == at).expect("a cell starts there").1, y);
                }
                seen += 1;
                from = at + needle.chars().next().map_or(1, char::len_utf8);
            }
        }
        panic!("{needle:?} (#{nth}) is not drawn: {:#?}", self.rows());
    }

    /// Click `dx` cells right of the first cell of `needle`; returns the cursor.
    fn click_on(&mut self, needle: &str, dx: u16) -> (usize, usize) {
        let (x, y) = self.cell_of(needle, 0);
        self.click(x + dx, y);
        self.app.editor.cursor()
    }
}

/// A note whose line `line` is under test; line 0 holds the cursor so every other line is rendered.
fn click_fixture(lines: &[&str], height: u16) -> LiveApp {
    let note = format!("first\n\n{}\n", lines.join("\n\n"));
    let mut fixture = LiveApp::new(&note, height);
    fixture.cursor_to(0, 0);
    fixture
}

#[test]
fn clicks_inside_formatted_text_land_on_the_character_under_the_pointer() {
    // Source "a **bold** word": `bo` sits at columns 4..6 behind the hidden `**`.
    let mut fixture = click_fixture(&["a **bold** word"], 20);
    assert_eq!(fixture.click_on("bold", 1), (2, 5), "second letter of the bold word");
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("bold", 0), (2, 4));
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("word", 2), (2, 13), "text after the closing markers");
    fixture.cursor_to(0, 0);
    let (x, y) = fixture.cell_of("word", 0);
    fixture.click(x + 30, y);
    assert_eq!(fixture.app.editor.cursor(), (2, 15), "past the end of the row: the end of the source line");

    let mut fixture = click_fixture(&["an _it_ and `co` and [label](http://example.test) end"], 20);
    assert_eq!(fixture.click_on("it", 1), (2, 5), "italic: `an _it_`");
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("co", 1), (2, 14), "code: `an _it_ and `co``");
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("label", 3), (2, 25), "a link label sits behind the hidden `[`");
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("end", 1), (2, 51), "after a hidden destination");
}

#[test]
fn clicks_in_headings_land_on_the_character_under_the_pointer() {
    let mut fixture = click_fixture(&["## Heading two here", "# Title here"], 20);
    assert_eq!(fixture.click_on("two", 1), (2, 12), "`## Heading two`: the `w`");
    fixture.cursor_to(0, 0);
    // H1 is drawn in capitals but maps to the source letters.
    assert_eq!(fixture.click_on("HERE", 2), (4, 10), "`# Title here`: the `r`");
}

#[test]
fn clicks_in_big_headings_follow_the_scaled_cells() {
    let mut fixture = LiveApp::new("first\n\n# Hello world\n\n## Heading two here\n", 30);
    fixture.app.state.big_text_supported = true;
    fixture.cursor_to(0, 0);
    let cells = big_cells(&fixture);
    assert_eq!(cells.len(), 2, "two big headings: {:#?}", fixture.rows());
    // H1 is 3 rows tall and 3 cells per character.
    let (x, y, _) = &cells[0];
    fixture.click(x + 3 * 6, *y);
    assert_eq!(fixture.app.editor.cursor(), (2, 8), "`# Hello world`: the `w` is character 6 at cell 18");
    for row in 1..3 {
        fixture.cursor_to(0, 0);
        fixture.click(x + 3 * 6 + 2, *y + row);
        assert_eq!(fixture.app.editor.cursor(), (2, 8), "every row of the big line maps the same, and the last cell of a character is that character");
    }
    // H2 is 2.25 cells per character (4 characters take 9 cells).
    fixture.cursor_to(0, 0);
    let (x, y, _) = &cells[1];
    fixture.click(x + 9, y + 2);
    assert_eq!(fixture.app.editor.cursor(), (4, 7), "`## Heading two`: cell 9 starts the second chunk, character 4");
    fixture.cursor_to(0, 0);
    fixture.click(x + 8, *y);
    assert_eq!(fixture.app.editor.cursor(), (4, 6), "cell 8 is the last cell of the first chunk's 4th character");
}

#[test]
fn clicks_in_lists_tasks_and_quotes_skip_their_decorations() {
    let mut fixture = click_fixture(&["- some **bold** item", "- [ ] task here **x**", "> quoted *em* text"], 24);
    assert_eq!(fixture.click_on("item", 1), (2, 17), "bullet: `- some **bold** item`, the `t`");
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("•", 0), (2, 2), "a click on the bullet lands on the start of the text");
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("here", 1), (4, 12), "task: `- [ ] task here`, the `e`");
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("task", 0), (4, 6));
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("text", 2), (6, 16), "quote: `> quoted *em* text`, the `x`");
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("em t", 1), (6, 11), "italic inside a quote");
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("┃", 0), (6, 2), "a click on the bar lands on the start of the text");
}

#[test]
fn clicks_on_wide_characters_use_their_two_cells() {
    // Source "宽宽 **粗体** end": columns 宽0 宽1 _2 *3 *4 粗5 体6 *7 *8 _9 e10.
    let mut fixture = click_fixture(&["宽宽 **粗体** end"], 20);
    assert_eq!(fixture.click_on("体", 0), (2, 6));
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("体", 1), (2, 6), "the right half of a wide character is that character");
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("end", 1), (2, 11));
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("宽", 2), (2, 1), "the second wide character");
}

#[test]
fn clicks_on_wrapped_rows_map_to_the_right_source_offset() {
    let words: Vec<String> = (10..40).map(|index| format!("w{index}")).collect();
    let source = words.iter().map(|word| if word == "w27" { "**w27**".to_string() } else { word.clone() }).collect::<Vec<_>>().join(" ");
    let mut fixture = click_fixture(&[source.as_str()], 24);
    for word in ["w12", "w27", "w38"] {
        let expected = source.find(word).unwrap() + 1;
        let (x, y) = fixture.cell_of(word, 0);
        fixture.click(x + 1, y);
        assert_eq!(fixture.app.editor.cursor(), (2, expected), "{word}");
        fixture.cursor_to(0, 0);
    }
    let (_, first_y) = fixture.cell_of("w10", 0);
    let (_, last_y) = fixture.cell_of("w38", 0);
    assert!(last_y > first_y, "the paragraph wraps: {:#?}", fixture.rows());
    // Past the end of a wrapped row (not the last one) lands after that row's last character.
    let (_, y) = fixture.cell_of("w10", 0);
    let area = fixture.app.editor.editor_area;
    fixture.click(area.right() - 3, y);
    let cursor = fixture.app.editor.cursor();
    assert_eq!(cursor.0, 2);
    assert!(cursor.1 > 20 && cursor.1 < source.len(), "{cursor:?} lies at the end of the first row, not the line: {source}");
}

#[test]
fn drag_selection_uses_the_same_mapping() {
    let mut fixture = click_fixture(&["a **bold** word"], 20);
    let (x0, y) = fixture.cell_of("bold", 0);
    let (x1, _) = fixture.cell_of("word", 0);
    let down = |kind, column, row| crossterm::event::MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE };
    handle_mouse_event(&mut fixture.app, down(MouseEventKind::Down(MouseButton::Left), x0 + 1, y));
    assert_eq!(fixture.app.editor.cursor(), (2, 5), "press on the `o` of bold");
    fixture.draw();
    // The press revealed the line as source; drag to the rendered cell of the `r` of word at its old place.
    handle_mouse_event(&mut fixture.app, down(MouseEventKind::Drag(MouseButton::Left), x1 + 2, y));
    handle_mouse_event(&mut fixture.app, down(MouseEventKind::Up(MouseButton::Left), x1 + 2, y));
    let (start, end) = fixture.app.editor.selection_range().expect("a selection");
    assert_eq!((start.row, end.row), (2, 2));
    assert_eq!(start.col, 5);
    assert!(end.col > start.col);
}

#[test]
fn pulling_the_cursor_into_view_keeps_the_screen_column_on_the_row_it_lands_on() {
    let note: String = (0..40).map(|index| format!("- some **bold** item {index}\n")).collect();
    let mut fixture = LiveApp::new(&note, 12);
    fixture.cursor_to(0, 8);
    fixture.app.editor.scroll_rows(30);
    fixture.app.pull_editor_cursor_into_view();
    let (row, col) = fixture.app.editor.cursor();
    assert!(row > 0, "the cursor was pulled off the top: {:?}", fixture.app.editor.cursor());
    // The cursor sat at display column 8 of its source line; it lands under that column of the rendered row:
    // `• some bold item N` shows 4 columns of decoration before the text, source `- some **bold** item N`.
    let live = fixture.app.editor.live_rows().unwrap();
    let expected = live.target(row, 0).unwrap().col_at(8);
    assert_eq!(col, expected, "pulled cursor ({row}, {col})");
    assert!(col > 2, "not simply the start of the row: {col}");
}

#[test]
fn clicks_in_tables_callouts_and_code_map_per_cell_and_per_line() {
    let note = "first\n\n| name | value |\n|---|---|\n| **foo** | bar baz |\n\n> [!note] Title here\n> body **bold** text\n\n```\nlet a = 1;\n```\n";
    let mut fixture = LiveApp::new(note, 30);
    fixture.cursor_to(0, 0);
    // Source "| **foo** | bar baz |": f4 o5 o6, then b12 a13 r14 _15 b16 a17 z18.
    assert_eq!(fixture.click_on("oo", 1), (4, 6), "second `o` of the bold cell");
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("baz", 1), (4, 17), "a character of the second cell");
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("name", 2), (2, 4), "header cell: `| name |`");
    // `> [!note] Title here`: the `e` of `here` is column 17.
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("here", 1), (6, 17), "callout title");
    // `> body **bold** text`: the `o` of bold is column 10.
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("bold", 1), (7, 10), "callout body behind the hidden markers");
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("let", 4), (10, 4), "code line: `let a = 1;` the `a`");
}

#[test]
fn clicks_in_nested_quotes_skip_every_bar() {
    // `> > nested *em* text`: the `x` of text is column 18; each level draws `┃ `.
    let mut fixture = click_fixture(&["> > nested *em* text", ">>> deep word"], 20);
    assert_eq!(fixture.click_on("text", 2), (2, 18));
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("em", 1), (2, 13));
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("word", 1), (4, 10), "`>>> deep word`: the `o`");
    fixture.cursor_to(0, 0);
    assert_eq!(fixture.click_on("deep", 0), (4, 4), "three bars hide `>>> `");
}
