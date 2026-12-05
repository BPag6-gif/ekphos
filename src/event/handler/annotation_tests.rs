//! Highlights and comments end to end: selecting in the note, the live editor and the raw editor, highlighting by
//! key and by menu, the comment box, the popover, the highlights list and undo — checked against the note's source.
use super::*;
use crate::app::{AppDependencies, ContextAction, HighlightColor};
use crate::core::annotations::COMMENT_MARKER;
use ratatui::backend::TestBackend;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, PartialEq)]
enum Pane {
    Note,
    Live,
    Raw,
}

struct Fixture {
    app: App,
    root: PathBuf,
    note: PathBuf,
    terminal: Terminal<TestBackend>,
}

impl Fixture {
    fn new(content: &str, pane: Pane) -> Self {
        let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ekphos-annotations-{}-{id}", std::process::id()));
        let vault = root.join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        let note = vault.join("Notes.md");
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
        let mut fixture = Self { app, root, note, terminal: Terminal::new(TestBackend::new(100, 30)).unwrap() };
        fixture.draw();
        fixture
    }

    fn draw(&mut self) {
        self.terminal.draw(|frame| crate::ui::render(frame, &mut self.app)).unwrap();
    }

    fn file(&self) -> String {
        std::fs::read_to_string(&self.note).unwrap()
    }

    fn area(&self) -> Rect {
        if self.app.editor.mode == Mode::Edit {
            let area = self.app.editor.editor_area;
            Rect { x: area.x + 1, y: area.y + 1, width: area.width.saturating_sub(2), height: area.height.saturating_sub(2) }
        } else {
            self.app.state.content_area
        }
    }

    fn row_text_in(&self, area: Rect, y: u16) -> String {
        let buffer = self.terminal.backend().buffer();
        (area.x..area.right()).map(|x| buffer[(x, y)].symbol().to_string()).collect()
    }

    fn rows(&self) -> Vec<String> {
        let area = self.area();
        (area.y..area.bottom()).map(|y| self.row_text_in(area, y)).collect()
    }

    fn find_in(&self, area: Rect, needle: &str) -> Option<(u16, u16)> {
        (area.y..area.bottom()).find_map(|y| {
            let text = self.row_text_in(area, y);
            text.find(needle).map(|byte| (area.x + text[..byte].chars().count() as u16, y))
        })
    }

    fn find(&self, needle: &str) -> (u16, u16) {
        self.find_in(self.area(), needle).unwrap_or_else(|| panic!("{needle:?} is not on screen: {:#?}", self.rows()))
    }

    /// The cell of the `nth` character of `needle`.
    fn char_cell(&self, needle: &str, nth: u16) -> (u16, u16) {
        let (x, y) = self.find(needle);
        (x + nth, y)
    }

    fn mouse(&mut self, kind: MouseEventKind, (column, row): (u16, u16)) {
        self.app.state.pointer.remember_cell(column, row);
        handle_mouse_event(&mut self.app, crossterm::event::MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
        self.draw();
    }

    fn drag(&mut self, from: (u16, u16), to: (u16, u16)) {
        self.mouse(MouseEventKind::Down(MouseButton::Left), from);
        self.mouse(MouseEventKind::Drag(MouseButton::Left), (from.0 + 1, from.1));
        self.mouse(MouseEventKind::Drag(MouseButton::Left), to);
        self.mouse(MouseEventKind::Up(MouseButton::Left), to);
    }

    /// Select from the first to the last character of `needle`.
    fn select(&mut self, needle: &str) {
        let from = self.find(needle);
        let to = (from.0 + needle.chars().count() as u16 - 1, from.1);
        self.drag(from, to);
    }

    fn key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        handle_key_event(&mut self.app, crossterm::event::KeyEvent::new(code, modifiers)).unwrap();
        self.draw();
    }

    fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            self.key(KeyCode::Char(ch), KeyModifiers::NONE);
        }
    }

    fn menu_actions(&self) -> Vec<ContextAction> {
        self.app.state.context_menu.as_ref().map(|menu| menu.items.iter().map(|item| item.action).collect()).unwrap_or_default()
    }

    fn right_click(&mut self, at: (u16, u16)) {
        self.app.close_context_menu();
        self.mouse(MouseEventKind::Down(MouseButton::Right), at);
    }

    /// Click the open menu's item for `action`.
    fn choose(&mut self, action: ContextAction) {
        let menu = self.app.state.context_menu.as_ref().expect("a menu is open");
        let index = menu.items.iter().position(|item| item.action == action).unwrap_or_else(|| panic!("{action:?} not offered: {:?}", self.menu_actions()));
        let rect = menu.item_rects[index];
        self.mouse(MouseEventKind::Down(MouseButton::Left), (rect.x + 1, rect.y));
    }

    fn bg(&self, (x, y): (u16, u16)) -> ratatui::style::Color {
        self.terminal.backend().buffer()[(x, y)].bg
    }

    fn screen(&self) -> String {
        let buffer = self.terminal.backend().buffer();
        (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer[(x, y)].symbol()).collect::<String>()).collect::<Vec<_>>().join("\n")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

const NOTE: &str = "# Notes\n\nThe quick brown fox jumps\n\nSecond paragraph here\n\n```\ncode line\n```\n";

#[test]
fn the_highlight_key_writes_equals_around_a_note_selection_and_u_undoes_it() {
    let mut fixture = Fixture::new(NOTE, Pane::Note);
    fixture.select("quick brown");
    fixture.key(KeyCode::Char('m'), KeyModifiers::NONE);
    assert_eq!(fixture.file(), NOTE.replace("quick brown", "==quick brown=="), "saved at once, exact source");
    assert!(!fixture.app.content_has_selection(), "the selection is used up");
    let row = fixture.rows().into_iter().find(|row| row.contains("quick")).unwrap();
    assert!(row.contains("The quick brown fox") && !row.contains("=="), "markers are hidden: {row:?}");
    assert_eq!(fixture.bg(fixture.find("quick")), fixture.app.state.theme.highlight_bg(HighlightColor::Yellow));
    assert_ne!(fixture.bg(fixture.find("fox")), fixture.app.state.theme.highlight_bg(HighlightColor::Yellow), "only the highlighted text");
    fixture.key(KeyCode::Char('u'), KeyModifiers::NONE);
    assert_eq!(fixture.file(), NOTE, "u undoes the highlight");
    fixture.key(KeyCode::Char('r'), KeyModifiers::CONTROL);
    assert_eq!(fixture.file(), NOTE.replace("quick brown", "==quick brown=="), "Ctrl+R redoes it");
}

#[test]
fn a_selection_over_two_paragraphs_makes_one_highlight_each_with_the_comment_on_the_last() {
    let mut fixture = Fixture::new(NOTE, Pane::Note);
    let from = fixture.find("fox");
    let to = fixture.char_cell("Second", 5);
    fixture.drag(from, to);
    fixture.key(KeyCode::Char('C'), KeyModifiers::SHIFT);
    assert_eq!(fixture.app.state.dialog, DialogState::AnnotationComment);
    assert!(fixture.screen().contains("Highlight and comment"), "{}", fixture.screen());
    fixture.type_text("both");
    fixture.key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(fixture.app.state.dialog, DialogState::None);
    assert_eq!(fixture.file(), NOTE.replace("fox jumps", "==fox jumps==").replace("Second", "==Second==%%both%%"));
}

#[test]
fn the_comment_box_round_trips_multi_line_comments() {
    let mut fixture = Fixture::new(NOTE, Pane::Note);
    fixture.select("brown");
    fixture.key(KeyCode::Char('C'), KeyModifiers::SHIFT);
    fixture.type_text("first");
    fixture.key(KeyCode::Enter, KeyModifiers::ALT);
    fixture.type_text("second");
    fixture.key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(fixture.file(), NOTE.replace("brown", "==brown==%%first<br>second%%"));
    let row = fixture.rows().into_iter().find(|row| row.contains("brown")).unwrap();
    assert!(row.contains(&format!("brown{COMMENT_MARKER} fox")) && !row.contains("%%") && !row.contains("first"), "the comment is hidden behind a marker: {row:?}");
    // Edit comment… opens the box filled with the comment; Esc leaves it unchanged.
    fixture.right_click(fixture.find("brown"));
    fixture.choose(ContextAction::EditComment);
    assert_eq!(fixture.app.document.annotations.dialog.as_ref().map(|dialog| dialog.text.clone()).as_deref(), Some("first\nsecond"));
    fixture.type_text("!");
    fixture.key(KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(fixture.file(), NOTE.replace("brown", "==brown==%%first<br>second%%"), "Esc cancels");
    // Saving an emptied comment removes it but keeps the highlight.
    fixture.right_click(fixture.find("brown"));
    fixture.choose(ContextAction::EditComment);
    for _ in 0.."first\nsecond".chars().count() {
        fixture.key(KeyCode::Backspace, KeyModifiers::NONE);
    }
    fixture.key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(fixture.file(), NOTE.replace("brown", "==brown=="));
}

#[test]
fn hovering_or_clicking_the_marker_shows_the_comment_in_a_popover() {
    let mut fixture = Fixture::new(&NOTE.replace("brown", "==brown==%%a note about it%%"), Pane::Note);
    let marker = fixture.find(COMMENT_MARKER);
    assert!(matches!(fixture.app.state.regions.hit(marker.0, marker.1), Some(crate::ui::regions::Target::CommentMarker { editor: false })));
    assert_eq!(crate::ui::regions::pointer_shape_at(&fixture.app, marker.0, marker.1), crate::pointer::PointerShape::Pointer, "a hand over the marker");
    fixture.mouse(MouseEventKind::Moved, marker);
    assert!(fixture.screen().contains("a note about it"), "hover shows it: {}", fixture.screen());
    fixture.mouse(MouseEventKind::Moved, fixture.find("Second"));
    assert!(fixture.app.document.annotations.popover.is_none(), "a hover popover goes when the pointer leaves");
    fixture.mouse(MouseEventKind::Down(MouseButton::Left), marker);
    fixture.mouse(MouseEventKind::Up(MouseButton::Left), marker);
    assert!(fixture.app.document.annotations.popover.as_ref().is_some_and(|popover| popover.pinned), "a click pins it");
    fixture.mouse(MouseEventKind::Moved, fixture.find("Second"));
    assert!(fixture.screen().contains("a note about it"), "a pinned popover stays");
    fixture.key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(fixture.app.document.annotations.popover.is_none(), "Esc closes it");
    fixture.mouse(MouseEventKind::Down(MouseButton::Left), marker);
    fixture.mouse(MouseEventKind::Up(MouseButton::Left), marker);
    fixture.mouse(MouseEventKind::Down(MouseButton::Left), fixture.find("Second"));
    assert!(fixture.app.document.annotations.popover.is_none(), "a click outside closes it");
}

#[test]
fn the_menu_recolours_copies_and_removes_a_highlight() {
    let mut fixture = Fixture::new(&NOTE.replace("brown", "==brown==%%why%%"), Pane::Note);
    let word = fixture.find("brown");
    fixture.right_click(word);
    assert_eq!(&fixture.menu_actions()[..4], [ContextAction::EditComment, ContextAction::ChangeColor, ContextAction::CopyComment, ContextAction::RemoveHighlight]);
    fixture.choose(ContextAction::CopyComment);
    assert_eq!(fixture.app.clipboard().get_text().unwrap().as_deref(), Some("why"));
    fixture.right_click(word);
    fixture.choose(ContextAction::ChangeColor);
    assert_eq!(fixture.menu_actions(), HighlightColor::ALL.map(ContextAction::PickColor), "the colour choices open beside the menu");
    fixture.choose(ContextAction::PickColor(HighlightColor::Green));
    assert_eq!(fixture.file(), NOTE.replace("brown", "<mark style=\"background:#a8e6a1\">brown</mark>%%why%%"));
    assert_eq!(fixture.bg(fixture.find("brown")), fixture.app.state.theme.highlight_bg(HighlightColor::Green));
    fixture.right_click(fixture.find("brown"));
    fixture.choose(ContextAction::RemoveHighlight);
    assert_eq!(fixture.file(), NOTE, "markers and comment removed, text kept");
}

#[test]
fn highlight_items_are_offered_only_over_highlightable_selections() {
    let mut fixture = Fixture::new(NOTE, Pane::Note);
    fixture.right_click(fixture.find("quick"));
    assert!(!fixture.menu_actions().contains(&ContextAction::Highlight), "no selection: {:?}", fixture.menu_actions());
    fixture.app.close_context_menu();
    fixture.select("code line");
    fixture.right_click(fixture.find("code line"));
    assert!(fixture.menu_actions().contains(&ContextAction::CopySelection) && !fixture.menu_actions().contains(&ContextAction::Highlight), "code is not highlightable: {:?}", fixture.menu_actions());
    fixture.app.close_context_menu();
    fixture.select("brown fox");
    fixture.right_click(fixture.find("brown"));
    assert_eq!(&fixture.menu_actions()[..4], [ContextAction::CopySelection, ContextAction::Highlight, ContextAction::HighlightColor, ContextAction::HighlightAndComment]);
    fixture.choose(ContextAction::HighlightColor);
    fixture.choose(ContextAction::PickColor(HighlightColor::Purple));
    assert_eq!(fixture.file(), NOTE.replace("brown fox", "<mark style=\"background:#d0b0ff\">brown fox</mark>"));
}

#[test]
fn the_highlights_list_shows_every_highlight_in_order_and_jumps_to_it() {
    let note = "# Notes\n\nfirst ==alpha== here\n\n## Later\n\nthen <mark style=\"background:#9ccfff\">beta</mark>%%about beta%% too\n";
    let mut fixture = Fixture::new(note, Pane::Note);
    fixture.key(KeyCode::Char('A'), KeyModifiers::SHIFT);
    assert!(fixture.app.annotation_list_shown());
    let outline = fixture.app.state.outline_area;
    let alpha = fixture.find_in(outline, "alpha").expect("alpha listed");
    let beta = fixture.find_in(outline, "beta").expect("beta listed");
    assert!(alpha.1 < beta.1, "document order");
    let beta_row = fixture.row_text_in(outline, beta.1);
    assert!(beta_row.contains(COMMENT_MARKER) && beta_row.contains("about"), "the comment is shown: {beta_row:?}");
    assert!(fixture.screen().contains("Highlights (2)"));
    assert!(matches!(fixture.app.state.regions.hit(beta.0, beta.1), Some(crate::ui::regions::Target::AnnotationRow(1))));
    fixture.mouse(MouseEventKind::Down(MouseButton::Left), beta);
    let item = fixture.app.document.content_cursor;
    assert_eq!(fixture.app.document.content_items[item].source_line(), 6, "the click jumps to beta's line");
    // Keyboard: focus the list, move up, Enter.
    fixture.app.state.focus = Focus::Outline;
    fixture.key(KeyCode::Char('k'), KeyModifiers::NONE);
    fixture.key(KeyCode::Enter, KeyModifiers::NONE);
    let item = fixture.app.document.content_cursor;
    assert_eq!((fixture.app.document.content_items[item].source_line(), fixture.app.state.focus), (2, Focus::Content));
    fixture.key(KeyCode::Char('A'), KeyModifiers::SHIFT);
    assert!(!fixture.app.annotation_list_shown() && fixture.screen().contains("Outline"), "toggles back to the outline");
}

#[test]
fn highlighting_a_live_editor_selection_is_one_undoable_edit() {
    let note = "Intro line\n\nSome **bold** text here\n\nlast line\n";
    let mut fixture = Fixture::new(note, Pane::Live);
    let (from, to) = (fixture.find("bold"), fixture.char_cell("text", 3));
    fixture.drag(from, to);
    fixture.right_click(fixture.find("bold"));
    fixture.choose(ContextAction::Highlight);
    assert_eq!(fixture.app.editor.text(), note.replace("**bold** text", "==**bold** text==").trim_end_matches('\n'), "the source gets the markers, bold kept inside");
    assert_eq!(fixture.file(), note, "the editor saves as usual, not at once");
    // The block holding the cursor shows source; with the cursor elsewhere the highlight is drawn rendered.
    fixture.app.editor.set_cursor(4, 0);
    fixture.draw();
    let rows = fixture.rows();
    assert!(rows.iter().any(|row| row.contains("Some bold text here")), "rendered without markers: {rows:#?}");
    fixture.key(KeyCode::Char('z'), KeyModifiers::CONTROL);
    assert_eq!(fixture.app.editor.text(), note.trim_end_matches('\n'), "Ctrl+Z restores");
    // F7 highlights, F8 on the highlight opens its comment box.
    let (from, to) = (fixture.find("Intro"), fixture.char_cell("Intro", 4));
    fixture.drag(from, to);
    fixture.key(KeyCode::F(7), KeyModifiers::NONE);
    assert!(fixture.app.editor.text().starts_with("==Intro== line"), "{}", fixture.app.editor.text());
    fixture.app.editor.set_cursor(0, 3);
    fixture.key(KeyCode::F(8), KeyModifiers::NONE);
    assert_eq!(fixture.app.state.dialog, DialogState::AnnotationComment);
    fixture.type_text("hi");
    fixture.key(KeyCode::Enter, KeyModifiers::NONE);
    assert!(fixture.app.editor.text().starts_with("==Intro==%%hi%% line"), "{}", fixture.app.editor.text());
}

#[test]
fn the_live_editor_shows_markers_that_open_the_popover() {
    let note = "top line\n\nsee ==this==%%live note%% here\n\nend\n";
    let mut fixture = Fixture::new(note, Pane::Live);
    let rows = fixture.rows();
    assert!(rows.iter().any(|row| row.contains(&format!("see this{COMMENT_MARKER} here"))), "{rows:#?}");
    let marker = fixture.find(COMMENT_MARKER);
    assert!(matches!(fixture.app.state.regions.hit(marker.0, marker.1), Some(crate::ui::regions::Target::CommentMarker { editor: true })));
    fixture.mouse(MouseEventKind::Down(MouseButton::Left), marker);
    assert!(fixture.screen().contains("live note"), "{}", fixture.screen());
}

#[test]
fn the_raw_editor_dims_markers_and_colours_highlighted_text() {
    let note = "see ==this==%%note%% here\n";
    let mut fixture = Fixture::new(note, Pane::Raw);
    fixture.app.editor.update_markdown_highlights();
    fixture.draw();
    let markers = fixture.find("==this");
    let text = fixture.char_cell("==this", 2);
    let comment = fixture.find("%%note");
    let buffer = fixture.terminal.backend().buffer();
    assert!(buffer[markers].modifier.contains(ratatui::style::Modifier::DIM), "markers are dim");
    assert!(buffer[comment].modifier.contains(ratatui::style::Modifier::DIM), "the comment is dim");
    assert_eq!(buffer[text].bg, fixture.app.state.theme.highlight_bg(HighlightColor::Yellow), "highlighted text is on its colour");
}

#[test]
fn highlights_render_in_headings_lists_tasks_quotes_and_tables() {
    let note = "# A ==big== title\n\n## Sub ==head==%%h%%\n\n- item ==listed== x\n- [ ] task ==done== y\n\n> quote ==said== z\n\n| a | b |\n|---|---|\n| ==cell== | plain |\n";
    let mut fixture = Fixture::new(note, Pane::Note);
    let yellow = fixture.app.state.theme.highlight_bg(HighlightColor::Yellow);
    let rows = fixture.rows();
    assert!(rows.iter().all(|row| !row.contains("==") && !row.contains("%%")), "no markers anywhere: {rows:#?}");
    for word in ["BIG", "head", "listed", "done", "said", "cell"] {
        assert_eq!(fixture.bg(fixture.find(word)), yellow, "{word} is highlighted: {rows:#?}");
    }
    assert!(rows.iter().any(|row| row.contains(&format!("Sub head{COMMENT_MARKER}"))), "a heading's comment marker: {rows:#?}");
    let (x, y) = fixture.find("plain");
    assert_ne!(fixture.bg((x, y)), yellow);
    // Selecting inside a heading and a table cell highlights there too.
    fixture.select("Sub");
    fixture.key(KeyCode::Char('m'), KeyModifiers::NONE);
    assert!(fixture.file().contains("## ==Sub== ==head==%%h%%"), "{}", fixture.file());
    fixture.select("plain");
    fixture.key(KeyCode::Char('m'), KeyModifiers::NONE);
    assert!(fixture.file().contains("| ==cell== | ==plain== |"), "{}", fixture.file());
}

#[test]
fn live_rendered_blocks_draw_the_highlight_colour() {
    let note = "top line\n\nsee <mark style=\"background:#ffadd2\">pink</mark> here\n\nend\n";
    let fixture = Fixture::new(note, Pane::Live);
    assert_eq!(fixture.bg(fixture.find("pink")), fixture.app.state.theme.highlight_bg(HighlightColor::Pink));
    assert!(fixture.rows().iter().any(|row| row.contains("see pink here")));
}

#[test]
fn selecting_across_a_drawn_highlight_maps_through_its_hidden_markers() {
    let mut fixture = Fixture::new(&NOTE.replace("quick", "==quick==%%q%%"), Pane::Note);
    fixture.select("brown fox");
    fixture.key(KeyCode::Char('y'), KeyModifiers::NONE);
    assert_eq!(fixture.app.clipboard().get_text().unwrap().as_deref(), Some("brown fox"), "the copied source starts after the hidden comment");
    let from = fixture.find("quick");
    let to = fixture.char_cell("brown", 4);
    fixture.drag(from, to);
    fixture.key(KeyCode::Char('m'), KeyModifiers::NONE);
    assert_eq!(fixture.file(), NOTE.replace("quick brown", "==quick brown==%%q%%"), "the old highlight is merged, its comment kept");
}
