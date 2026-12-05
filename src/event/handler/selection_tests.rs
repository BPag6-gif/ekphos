//! Selecting and copying text with the mouse in every mode: the rendered note, the live editor and the raw editor.
//! A selection is a source range, so what is copied is the Markdown of the text under the drag.
use super::*;
use crate::app::{AppDependencies, ContextAction, ContextTarget};
use ratatui::backend::TestBackend;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

struct SelApp {
    app: App,
    root: PathBuf,
    terminal: Terminal<TestBackend>,
}

#[derive(Clone, Copy, PartialEq)]
enum Pane {
    Note,
    Live,
    Raw,
}

impl SelApp {
    fn new(content: &str, height: u16, pane: Pane) -> Self {
        let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ekphos-selection-{}-{id}", std::process::id()));
        let vault = root.join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        let note = vault.join("Sel.md");
        std::fs::write(&note, content).unwrap();
        let config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, ..Default::default() };
        let mut app = App::new_injected(config, vault, None, AppDependencies::headless(root.join("config"), root.join("cache")));
        app.state.show_welcome = false;
        app.state.show_changelog = false;
        app.state.dialog = DialogState::None;
        assert!(app.select_note_by_path(&note));
        app.state.focus = Focus::Content;
        app.state.config.editor.live_editor = pane == Pane::Live;
        if pane != Pane::Note {
            app.enter_edit_mode();
        }
        let mut fixture = Self { app, root, terminal: Terminal::new(TestBackend::new(100, height)).unwrap() };
        fixture.draw();
        fixture
    }

    fn draw(&mut self) {
        self.terminal.draw(|frame| crate::ui::render(frame, &mut self.app)).unwrap();
    }

    /// The text area of the pane being tested.
    fn area(&self) -> Rect {
        if self.app.editor.mode == Mode::Edit {
            let area = self.app.editor.editor_area;
            Rect { x: area.x + 1, y: area.y + 1, width: area.width.saturating_sub(2), height: area.height.saturating_sub(2) }
        } else {
            self.app.state.content_area
        }
    }

    fn row_text(&self, y: u16) -> String {
        let buffer = self.terminal.backend().buffer();
        let area = self.area();
        (area.x..area.right()).map(|x| buffer[(x, y)].symbol().to_string()).collect()
    }

    /// Screen cell of the first character of `needle` (the `nth` occurrence, from 0).
    fn find_nth(&self, needle: &str, nth: usize) -> (u16, u16) {
        let area = self.area();
        let mut seen = 0;
        for y in area.y..area.bottom() {
            let text = self.row_text(y);
            let mut from = 0;
            while let Some(at) = text[from..].find(needle) {
                let byte = from + at;
                if seen == nth {
                    return (area.x + text[..byte].chars().count() as u16, y);
                }
                seen += 1;
                from = byte + needle.len();
            }
        }
        panic!("{needle:?} #{nth} is not on screen: {:#?}", (area.y..area.bottom()).map(|y| self.row_text(y)).collect::<Vec<_>>());
    }

    fn find(&self, needle: &str) -> (u16, u16) {
        self.find_nth(needle, 0)
    }

    /// The cell just past the text of the row `needle` is on.
    fn past_end_of(&self, needle: &str) -> (u16, u16) {
        let (_, y) = self.find(needle);
        (self.area().right() - 2, y)
    }

    fn mouse(&mut self, kind: MouseEventKind, (column, row): (u16, u16)) {
        self.app.state.pointer.remember_cell(column, row);
        handle_mouse_event(&mut self.app, crossterm::event::MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
        self.draw();
    }

    fn press(&mut self, from: (u16, u16)) {
        self.mouse(MouseEventKind::Down(MouseButton::Left), from);
    }

    fn drag_to(&mut self, to: (u16, u16)) {
        self.mouse(MouseEventKind::Drag(MouseButton::Left), to);
    }

    fn release(&mut self, at: (u16, u16)) {
        self.mouse(MouseEventKind::Up(MouseButton::Left), at);
    }

    /// A whole drag: press, a first step so the selection starts (and the layout settles), then the target.
    fn drag(&mut self, from: (u16, u16), to: (u16, u16)) {
        self.press(from);
        self.drag_to((from.0 + 1, from.1));
        self.drag_to(to);
        self.release(to);
    }

    fn key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        handle_key_event(&mut self.app, crossterm::event::KeyEvent::new(code, modifiers)).unwrap();
        self.draw();
    }

    fn clipboard(&self) -> String {
        self.app.clipboard().get_text().unwrap().unwrap_or_default()
    }

    fn bg(&self, (x, y): (u16, u16)) -> ratatui::style::Color {
        self.terminal.backend().buffer()[(x, y)].bg
    }

    fn tick(&mut self, times: usize) {
        for _ in 0..times {
            assert!(self.app.selection_drag_active(), "the drag must still be active");
            handle_continuous_auto_scroll(&mut self.app);
            self.draw();
        }
    }
}

impl Drop for SelApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

const NOTE: &str = "# Title here\n\nPlain **bold** and [link](http://x.test) end\n\n- list *item* one\n- second item\n\n> quoted text here\n\n```rust\nlet x = 1;\n```\n\n- [ ] a task\n";

fn selection_bg(fixture: &SelApp) -> ratatui::style::Color {
    fixture.app.state.theme.selection
}

// ---- the rendered note ----

#[test]
fn dragging_over_the_note_copies_the_markdown_of_the_range_and_paints_it() {
    let mut fixture = SelApp::new(NOTE, 40, Pane::Note);
    let from = fixture.find("bold");
    let to = fixture.find("end");
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "bold** and [link](http://x.test) e", "hidden markup and the link target are part of the source range, and the cell under the pointer is included");
    let selected = selection_bg(&fixture);
    assert_eq!(fixture.bg(from), selected, "the first selected cell is painted");
    let link = fixture.find("link");
    assert_eq!(fixture.bg(link), selected, "the link label is painted");
    assert_eq!(fixture.bg(to), selected, "the cell under the pointer at the end is selected");
    assert_ne!(fixture.bg((to.0 + 1, to.1)), selected, "and the next one is not");
    let before = fixture.find("Plain");
    assert_ne!(fixture.bg(before), selected, "text before the range is untouched");
}

#[test]
fn view_selection_covers_headings_lists_quotes_and_code_fences() {
    let mut fixture = SelApp::new(NOTE, 40, Pane::Note);
    let from = fixture.find("TITLE");
    let to = fixture.past_end_of("TITLE");
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "# Title here", "a heading: starting on its first character takes the marker");
    let from = fixture.find("list");
    let to = fixture.find("second");
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "- list *item* one\n- s", "a list across two items");
    let from = fixture.find("quoted");
    let to = fixture.past_end_of("quoted");
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "> quoted text here");
    let from = fixture.find("let");
    let to = fixture.past_end_of("let");
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "let x = 1;", "a code line");
    // Backwards, from the code line up into the quote.
    let from = fixture.find("let");
    let to = fixture.find("quoted");
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "> quoted text here\n\n```rust\nl", "backwards: the cell under the original press is included too");
}

#[test]
fn double_click_selects_a_word_and_triple_click_the_line() {
    let mut fixture = SelApp::new(NOTE, 40, Pane::Note);
    let cell = fixture.find("second");
    for _ in 0..2 {
        fixture.press(cell);
        fixture.release(cell);
    }
    assert_eq!(fixture.clipboard(), "second");
    fixture.press(cell);
    fixture.release(cell);
    assert_eq!(fixture.clipboard(), "- second item", "the third press takes the whole source line");
}

#[test]
fn a_click_without_movement_acts_on_release_and_a_drag_does_not_act() {
    let mut fixture = SelApp::new(NOTE, 40, Pane::Note);
    let (box_x, box_y) = fixture.find("[ ]");
    let task = (box_x + 1, box_y);
    let source = |fixture: &SelApp| std::fs::read_to_string(fixture.root.join("vault/Sel.md")).unwrap();
    fixture.press(task);
    assert!(!source(&fixture).contains("[x]"), "the press alone does nothing yet");
    fixture.release(task);
    assert!(source(&fixture).contains("- [x] a task"), "the click lands on release");
    // The same press, dragged, selects instead of toggling.
    let (box_x, box_y) = fixture.find("[x]");
    let end = fixture.past_end_of("a task");
    fixture.drag((box_x + 1, box_y), end);
    assert!(source(&fixture).contains("- [x] a task"), "still checked: a drag does not toggle");
    assert!(fixture.app.content_has_selection());
}

#[test]
fn keys_copy_and_clear_the_note_selection() {
    let mut fixture = SelApp::new(NOTE, 40, Pane::Note);
    let (from, to) = (fixture.find("quoted"), fixture.past_end_of("quoted"));
    fixture.drag(from, to);
    fixture.app.clipboard().set_text("other").unwrap();
    fixture.key(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(fixture.clipboard(), "> quoted text here", "Ctrl+C copies the selection");
    fixture.app.clipboard().set_text("other").unwrap();
    fixture.key(KeyCode::Char('c'), KeyModifiers::SUPER);
    assert_eq!(fixture.clipboard(), "> quoted text here", "so does Cmd+C where the terminal sends it");
    fixture.app.clipboard().set_text("other").unwrap();
    fixture.key(KeyCode::Char('y'), KeyModifiers::NONE);
    assert_eq!(fixture.clipboard(), "> quoted text here");
    assert!(fixture.app.content_has_selection(), "copying keeps the selection");
    fixture.key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(!fixture.app.content_has_selection(), "Esc drops it");
    // A click elsewhere drops it too.
    fixture.drag(from, to);
    assert!(fixture.app.content_has_selection());
    let elsewhere = fixture.find("TITLE");
    fixture.press(elsewhere);
    fixture.release(elsewhere);
    assert!(!fixture.app.content_has_selection());
}

#[test]
fn the_note_context_menu_offers_copy_only_over_a_selection() {
    let mut fixture = SelApp::new(NOTE, 40, Pane::Note);
    let quote = fixture.find("quoted");
    let (from, to) = (fixture.find("quoted"), fixture.past_end_of("quoted"));
    let menu_actions = |fixture: &SelApp| fixture.app.state.context_menu.as_ref().map(|menu| menu.items.iter().map(|item| item.action).collect::<Vec<_>>()).unwrap_or_default();
    fixture.mouse(MouseEventKind::Down(MouseButton::Right), quote);
    assert!(!menu_actions(&fixture).contains(&ContextAction::CopySelection), "{:?}", menu_actions(&fixture));
    fixture.app.close_context_menu();
    fixture.drag(from, to);
    fixture.mouse(MouseEventKind::Down(MouseButton::Right), quote);
    let actions = menu_actions(&fixture);
    assert_eq!(actions.first(), Some(&ContextAction::CopySelection), "{actions:?}");
    assert!(actions.contains(&ContextAction::EditHere), "the item's own entries stay: {actions:?}");
    fixture.app.clipboard().set_text("other").unwrap();
    let ContextTarget::ContentSelected(inner) = fixture.app.state.context_menu.as_ref().unwrap().target.clone() else { panic!("a selected target") };
    run_context_action(&mut fixture.app, ContextTarget::ContentSelected(inner), ContextAction::CopySelection);
    assert_eq!(fixture.clipboard(), "> quoted text here");
}

const MARKUP_NOTE: &str = "# Head\n\nsee **bold** now\n\nsee **strong**\n\n1. one\n2. [two](http://x.test)\n\n- [ ] done thing\n";

/// The cell of the `nth` character of `needle`.
fn char_cell(fixture: &SelApp, needle: &str, nth: usize) -> (u16, u16) {
    let (x, y) = fixture.find(needle);
    (x + nth as u16, y)
}

#[test]
fn the_end_cell_is_part_of_the_selection_in_both_directions() {
    let mut fixture = SelApp::new(MARKUP_NOTE, 40, Pane::Note);
    let (first, last) = (fixture.find("bold"), char_cell(&fixture, "bold", 3));
    fixture.drag(first, last);
    assert_eq!(fixture.clipboard(), "bold", "dragging across a word onto its last letter copies the word");
    let selected = selection_bg(&fixture);
    assert_eq!((fixture.bg(first), fixture.bg(last)), (selected, selected), "painted exactly as copied");
    assert_ne!(fixture.bg((last.0 + 1, last.1)), selected);
    assert_ne!(fixture.bg((first.0 - 1, first.1)), selected);
    fixture.drag(last, first);
    assert_eq!(fixture.clipboard(), "bold", "backwards, the cell under the original press is included");
    assert_eq!((fixture.bg(first), fixture.bg(last)), (selected, selected));
}

#[test]
fn a_selection_reaching_the_edges_of_a_line_takes_the_markup_with_it() {
    let mut fixture = SelApp::new(MARKUP_NOTE, 40, Pane::Note);
    // Starting on the first character of a line and ending on its last rendered one: the whole source line.
    let to = char_cell(&fixture, "strong", 5);
    let from = fixture.find_nth("see", 1);
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "see **strong**", "the closing ** is part of the last rendered word");
    // Ending on the last rendered character of a word mid-line does not.
    let (from, to) = (fixture.find_nth("see", 0), char_cell(&fixture, "bold", 3));
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "see **bold", "mid-line ends are exact");
    // Heading, ordered list, link and task markers all come along.
    let (from, to) = (fixture.find("HEAD"), fixture.past_end_of("HEAD"));
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "# Head");
    let (from, to) = (fixture.find("two"), fixture.past_end_of("two"));
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "two](http://x.test)", "starting mid-line is exact at the start, and the end takes the link's target");
    let (from, to) = (fixture.find("2."), fixture.past_end_of("two"));
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "2. [two](http://x.test)", "an ordered list number is the line's first rendered character");
    let (from, to) = (fixture.find("done"), fixture.past_end_of("done"));
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "- [ ] done thing");
    // Several lines copy as clean Markdown, ending on the last character of the last line.
    let (from, to) = (fixture.find("HEAD"), char_cell(&fixture, "one", 2));
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "# Head\n\nsee **bold** now\n\nsee **strong**\n\n1. one");
}

/// Forty one-row paragraphs, so a short pane has to scroll to reach the end.
fn long_note() -> String {
    (0..40).map(|i| format!("Line {i:02}\n\n")).collect()
}

fn viewport_top(fixture: &SelApp) -> (usize, u16) {
    (fixture.app.document.content_scroll_offset, fixture.app.state.content_top_clip)
}

#[test]
fn holding_a_note_drag_at_the_bottom_edge_scrolls_down_and_extends_the_selection() {
    let mut fixture = SelApp::new(&long_note(), 14, Pane::Note);
    let from = fixture.find("Line 00");
    let area = fixture.area();
    fixture.press(from);
    let edge = (from.0 + 4, area.bottom() - 1);
    fixture.drag_to(edge);
    let top = viewport_top(&fixture);
    let head = fixture.app.document.content_selection.unwrap().head.0;
    fixture.tick(20);
    assert_ne!(viewport_top(&fixture), top, "the note scrolled under the held pointer");
    let after = fixture.app.document.content_selection.unwrap().head.0;
    assert!(after > head + 4, "the head follows the scroll: {head} -> {after}");
    fixture.release(edge);
    let copied = fixture.clipboard();
    assert!(copied.starts_with("Line 00") && copied.contains("Line 12"), "text beyond the first screen is copied: {copied:?}");
}

#[test]
fn holding_a_note_drag_at_the_top_edge_scrolls_up() {
    let mut fixture = SelApp::new(&long_note(), 14, Pane::Note);
    fixture.app.document.content_wheel.push_rows(40);
    fixture.app.document.content_viewport_pinned = true;
    fixture.draw();
    let area = fixture.area();
    let scrolled = viewport_top(&fixture);
    assert!(scrolled.0 > 1);
    let from = (area.x + 3, area.y + area.height / 2);
    fixture.press(from);
    let edge = (from.0 + 4, area.y);
    fixture.drag_to(edge);
    let head = fixture.app.document.content_selection.unwrap().head.0;
    fixture.tick(12);
    assert!(viewport_top(&fixture).0 < scrolled.0, "scrolled up: {scrolled:?} -> {:?}", viewport_top(&fixture));
    assert!(fixture.app.document.content_selection.unwrap().head.0 < head, "the head moved up with it");
    fixture.release(edge);
}

#[test]
fn a_pointer_in_the_middle_does_not_scroll() {
    let mut fixture = SelApp::new(&long_note(), 14, Pane::Note);
    let from = fixture.find("Line 00");
    fixture.press(from);
    fixture.drag_to((from.0 + 4, from.1 + 2));
    let top = viewport_top(&fixture);
    fixture.tick(5);
    assert_eq!(viewport_top(&fixture), top);
}

// ---- the live editor ----

const LIVE_NOTE: &str = "## Heading two\n\nSome **bold** text\n\n- item one\n- [ ] task item\n";

#[test]
fn live_drag_selects_across_rendered_and_source_blocks_and_copies_the_source() {
    let mut fixture = SelApp::new(LIVE_NOTE, 24, Pane::Live);
    // Put the cursor in the middle block, so it is the one block shown as source.
    let cell = fixture.find("Some");
    fixture.press(cell);
    fixture.release(cell);
    assert!(fixture.row_text(fixture.find("Some").1).contains("**bold**"), "the cursor block shows its source");
    let from = fixture.find("Heading");
    let to = fixture.find("task item");
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "## Heading two\n\nSome **bold** text\n\n- item one\n- [ ] t", "the source between the two cells, markup included");
    let rows: Vec<String> = (fixture.area().y..fixture.area().bottom()).map(|y| fixture.row_text(y)).collect();
    assert!(rows.iter().any(|row| row.contains("Some bold text")) && rows.iter().all(|row| !row.contains("**bold**")), "the blocks stay rendered under the selection: {rows:#?}");
    let selected = selection_bg(&fixture);
    assert_eq!(fixture.bg(fixture.find("Some")), selected, "rendered cells in the range are painted");
    assert_eq!(fixture.bg(fixture.find("item one")), selected);
    assert_eq!(fixture.bg(fixture.find("task item")), selected, "the cell under the pointer at the end is selected");
    let after = fixture.find("task item");
    assert_ne!(fixture.bg((after.0 + 1, after.1)), selected, "and the next one is not");
}

#[test]
fn live_selection_includes_the_end_cell_and_the_markup_at_the_edges_of_lines() {
    let mut fixture = SelApp::new(LIVE_NOTE, 24, Pane::Live);
    let (first, last) = (fixture.find("bold"), char_cell(&fixture, "bold", 3));
    fixture.drag(first, last);
    assert_eq!(fixture.clipboard(), "bold", "the cell under the pointer is included");
    let selected = selection_bg(&fixture);
    assert_eq!((fixture.bg(first), fixture.bg(last)), (selected, selected), "painted as copied");
    assert_ne!(fixture.bg((last.0 + 1, last.1)), selected);
    fixture.drag(last, first);
    assert_eq!(fixture.clipboard(), "bold", "backwards too");
    // Whole lines: from the first rendered character to the last one takes the markers and closers.
    let (from, to) = (fixture.find("item one"), char_cell(&fixture, "item one", 7));
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "- item one");
    let (from, to) = (fixture.find("Some"), char_cell(&fixture, "text", 3));
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "Some **bold** text");
    let (from, to) = (fixture.find("Heading"), fixture.past_end_of("task item"));
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), LIVE_NOTE.trim_end(), "the heading marker to the end of the last line");
}

#[test]
fn live_typing_after_a_pointer_selection_replaces_the_selected_source() {
    let mut fixture = SelApp::new(LIVE_NOTE, 24, Pane::Live);
    let (from, to) = (fixture.find("Some"), fixture.find("text"));
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "Some **bold** t");
    assert!(fixture.app.editor.is_pointer_selection());
    fixture.key(KeyCode::Char('Z'), KeyModifiers::SHIFT);
    assert!(!fixture.app.editor.has_selection() && !fixture.app.editor.is_pointer_selection());
    assert_eq!(fixture.app.editor.line(2), Some("Zext"));
}

#[test]
fn holding_a_live_drag_at_the_edges_scrolls_both_ways_and_extends() {
    let mut fixture = SelApp::new(&long_note(), 14, Pane::Live);
    let area = fixture.area();
    let from = fixture.find("Line 00");
    fixture.press(from);
    let bottom = (from.0 + 4, area.bottom() - 1);
    fixture.drag_to((from.0 + 1, from.1));
    fixture.drag_to(bottom);
    let (head_row, _) = fixture.app.editor.cursor();
    let before = (fixture.app.editor.scroll_offset(), fixture.app.editor.scroll_clip());
    fixture.tick(20);
    assert_ne!((fixture.app.editor.scroll_offset(), fixture.app.editor.scroll_clip()), before, "the editor scrolled down");
    let (head_after, _) = fixture.app.editor.cursor();
    assert!(head_after > head_row + 4, "the cursor head follows: {head_row} -> {head_after}");
    // Now back up.
    let top = (from.0 + 4, area.y);
    fixture.drag_to(top);
    let scrolled = fixture.app.editor.scroll_offset();
    fixture.tick(12);
    assert!(fixture.app.editor.scroll_offset() < scrolled, "scrolled back up");
    fixture.release(top);
    assert!(fixture.clipboard().starts_with("Line 00"), "{:?}", fixture.clipboard());
}

// ---- the raw editor ----

#[test]
fn raw_editor_drag_copies_to_the_clipboard_on_release() {
    let mut fixture = SelApp::new("alpha beta\ngamma delta\n", 20, Pane::Raw);
    let from = fixture.find("beta");
    let to = fixture.find("delta");
    fixture.drag(from, to);
    assert_eq!(fixture.clipboard(), "beta\ngamma ");
    assert!(fixture.app.editor.has_selection(), "the selection stays for further editing");
}

#[test]
fn raw_editor_ctrl_c_copies_the_selection_again() {
    let mut fixture = SelApp::new("alpha beta\ngamma delta\n", 20, Pane::Raw);
    let (from, to) = (fixture.find("alpha"), fixture.find("gamma"));
    fixture.drag(from, to);
    fixture.app.clipboard().set_text("other").unwrap();
    fixture.key(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(fixture.clipboard(), "alpha beta\n");
    fixture.app.clipboard().set_text("other").unwrap();
    fixture.key(KeyCode::Char('c'), KeyModifiers::SUPER);
    assert_eq!(fixture.clipboard(), "alpha beta\n", "Cmd+C too, where the terminal reports it");
}

#[test]
fn raw_editor_auto_scroll_keeps_its_one_visual_row_per_tick() {
    let mut fixture = SelApp::new(&long_note(), 14, Pane::Raw);
    let area = fixture.area();
    let from = fixture.find("Line 00");
    fixture.press(from);
    fixture.drag_to((from.0 + 3, from.1));
    fixture.drag_to((from.0 + 3, area.bottom() - 1));
    let before = fixture.app.editor.scroll_clip() + fixture.app.editor.scroll_offset() * 2;
    fixture.tick(3);
    assert_ne!(fixture.app.editor.scroll_clip() + fixture.app.editor.scroll_offset() * 2, before);
    fixture.release((from.0 + 3, area.bottom() - 1));
}

#[test]
fn raw_editor_context_menu_offers_copy_only_with_a_selection() {
    let mut fixture = SelApp::new("alpha beta\n", 20, Pane::Raw);
    let actions = |target: &ContextTarget| crate::app::context_items(target).iter().map(|item| item.action).collect::<Vec<_>>();
    assert!(!actions(&ContextTarget::Editor { has_selection: false, can_paste: false, link: None }).contains(&ContextAction::EditorCopy));
    assert!(actions(&ContextTarget::Editor { has_selection: true, can_paste: false, link: None }).contains(&ContextAction::EditorCopy));
    let (from, to) = (fixture.find("alpha"), fixture.find("beta"));
    fixture.drag(from, to);
    fixture.mouse(MouseEventKind::Down(MouseButton::Right), from);
    let menu = fixture.app.state.context_menu.as_ref().unwrap();
    assert!(menu.items.iter().any(|item| item.action == ContextAction::EditorCopy));
}
