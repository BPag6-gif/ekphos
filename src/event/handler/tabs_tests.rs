//! Document tabs: opening, preview replacement, pinning, restoring each tab's view, keys, mouse, overflow,
//! context items, persistence and the menu.
use super::*;
use crate::app::{AppDependencies, ContextAction, MenuAction, MENUS};
use crate::core::docx::test_support::{docx_with, para, xml_part};
use crate::ui::regions::Target;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

fn long_note(title: &str) -> String {
    let mut text = format!("# {title}\n\n");
    for line in 0..80 {
        text.push_str(&format!("Line {line} of {title}.\n\n"));
    }
    text
}

struct TabsApp {
    app: App,
    root: PathBuf,
    terminal: Terminal<TestBackend>,
}

impl Drop for TabsApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl TabsApp {
    fn new() -> Self {
        Self::with_width(130)
    }

    fn with_width(width: u16) -> Self {
        Self::build(width, true)
    }

    fn build(width: u16, tabs: bool) -> Self {
        let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ekphos-tabs-{}-{id}", std::process::id()));
        let vault = root.join("vault");
        std::fs::create_dir_all(vault.join("Docs")).unwrap();
        std::fs::create_dir_all(vault.join("Other")).unwrap();
        for name in ["Alpha", "Beta", "Gamma", "Delta"] {
            std::fs::write(vault.join(format!("{name}.md")), long_note(name)).unwrap();
        }
        std::fs::write(vault.join("Docs/Index.md"), "# Docs index\n").unwrap();
        std::fs::write(vault.join("Other/Index.md"), "# Other index\n").unwrap();
        std::fs::write(vault.join("Data.xlsx"), crate::sheet::test_support::tall_xlsx(3)).unwrap();
        let body = format!("<w:p><w:r><w:t>Quarterly report</w:t></w:r></w:p>{}", para("Revenue grew."));
        std::fs::write(vault.join("Report.docx"), docx_with(&body, &[("word/styles.xml", xml_part("styles", ""))])).unwrap();
        let mut config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, ..Default::default() };
        config.ui.tabs = tabs;
        let dependencies = AppDependencies::headless(root.join("config"), root.join("cache"));
        let mut app = App::new_injected(config, vault.clone(), None, dependencies);
        app.state.show_welcome = false;
        app.state.show_changelog = false;
        app.state.dialog = DialogState::None;
        assert!(app.select_note_by_path(&vault.join("Alpha.md")));
        let mut fixture = Self { app, root, terminal: Terminal::new(TestBackend::new(width, 34)).unwrap() };
        fixture.draw();
        fixture
    }

    fn vault(&self) -> PathBuf {
        self.root.join("vault")
    }

    fn draw(&mut self) {
        let app = &mut self.app;
        self.terminal.draw(|frame| crate::ui::render(frame, app)).unwrap();
    }

    fn screen_row(&self, y: u16) -> String {
        let buffer = self.terminal.backend().buffer();
        (0..buffer.area.width).map(|x| buffer[(x, y)].symbol().to_string()).collect()
    }

    fn mouse_with(&mut self, kind: MouseEventKind, column: u16, row: u16, modifiers: KeyModifiers) {
        self.app.state.pointer.remember_cell(column, row);
        handle_mouse_event(&mut self.app, crossterm::event::MouseEvent { kind, column, row, modifiers });
        self.draw();
    }

    fn mouse(&mut self, kind: MouseEventKind, column: u16, row: u16) {
        self.mouse_with(kind, column, row, KeyModifiers::NONE);
    }

    fn click(&mut self, column: u16, row: u16) {
        self.mouse(MouseEventKind::Down(MouseButton::Left), column, row);
        self.mouse(MouseEventKind::Up(MouseButton::Left), column, row);
    }

    fn press(&mut self, code: KeyCode, modifiers: KeyModifiers) -> bool {
        let quit = handle_key_event(&mut self.app, crossterm::event::KeyEvent::new(code, modifiers)).unwrap();
        self.draw();
        quit
    }

    fn key(&mut self, code: KeyCode) {
        self.press(code, KeyModifiers::NONE);
    }

    fn rect_of(&self, target: Target) -> Rect {
        self.app.state.regions.area_of(&target).unwrap_or_else(|| panic!("{target:?} is not registered"))
    }

    /// The cell of a sidebar row of file `name`.
    fn tree_cell(&self, name: &str) -> (u16, u16) {
        let index = (0..self.app.vault.sidebar_items.len()).find(|index| self.app.sidebar_row_path(*index).is_some_and(|(path, _)| path.file_name().is_some_and(|file| file == name))).unwrap_or_else(|| panic!("no sidebar row {name}"));
        let rect = self.rect_of(Target::SidebarItem(index));
        (rect.x + 4, rect.y)
    }

    /// Single-click `name` in the file tree.
    fn open(&mut self, name: &str) {
        let (x, y) = self.tree_cell(name);
        self.click(x, y);
    }

    fn titles(&self) -> Vec<String> {
        (0..self.app.state.tabs.tabs.len()).map(|index| self.app.tab_title(index)).collect()
    }

    fn open_path(&self) -> Option<PathBuf> {
        self.app.current_note().and_then(|note| note.file_path.clone())
    }

    fn active_title(&self) -> String {
        self.app.tab_title(self.app.state.tabs.active)
    }

    /// A cell in the middle of tab `index`'s drawn rect.
    fn tab_cell(&self, index: usize) -> (u16, u16) {
        let rect = self.rect_of(Target::Tab(index));
        (rect.x + 2, rect.y)
    }

    /// Open `path` (inside the vault) in a tab of its own, the way a middle-click on its row does.
    fn open_in_new_tab(&mut self, path: PathBuf) {
        self.app.state.tabs.new_tab_requested = true;
        assert!(self.app.select_note_by_path(&path));
        self.app.tabs_reconcile();
        self.draw();
    }

    fn middle_click_file(&mut self, name: &str) {
        let (x, y) = self.tree_cell(name);
        self.mouse(MouseEventKind::Down(MouseButton::Middle), x, y);
    }

    fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            self.key(KeyCode::Char(ch));
        }
    }

    fn row_has(&self, y: u16, needle: &str) -> bool {
        self.screen_row(y).contains(needle)
    }

    /// The tab bar's row of the screen.
    fn bar_row(&self) -> String {
        self.screen_row(self.app.state.tabs.bar.y)
    }

    fn menu_action(&self, menu: usize, label: &str) -> MenuAction {
        self.app.menu_rows_at(menu, &[]).into_iter().find(|row| row.row.label == label).and_then(|row| row.action).unwrap_or_else(|| panic!("no menu item {label}"))
    }

    fn wait_for_sheet(&mut self) {
        let started = std::time::Instant::now();
        while self.app.structured.sheet.workbook.is_none() && started.elapsed() < std::time::Duration::from_secs(5) {
            self.app.poll_sheet_load();
            std::thread::yield_now();
        }
        assert!(self.app.structured.sheet.workbook.is_some(), "the spreadsheet did not load");
        self.draw();
    }

    fn next_tab_keys(&mut self) {
        self.press(KeyCode::PageDown, KeyModifiers::CONTROL);
    }

    fn previous_tab_keys(&mut self) {
        self.press(KeyCode::PageUp, KeyModifiers::CONTROL);
    }
}

const SHIFT: KeyModifiers = KeyModifiers::SHIFT;

// ---- opening, previews, pinning, de-duplication ---------------------------------------------------------

#[test]
fn the_first_document_gets_a_preview_tab_and_a_single_click_replaces_it() {
    let mut f = TabsApp::new();
    assert_eq!(f.titles(), ["Alpha"]);
    assert!(f.app.state.tabs.tabs[0].preview, "the opening document is a preview");
    f.open("Beta.md");
    assert_eq!(f.titles(), ["Beta"], "a single click navigates the preview tab");
    f.open("Gamma.md");
    assert_eq!(f.titles(), ["Gamma"]);
    assert_eq!(f.open_path().unwrap(), f.vault().join("Gamma.md"));
}

#[test]
fn a_double_click_keeps_the_tab_and_the_next_click_opens_another() {
    let mut f = TabsApp::new();
    let (x, y) = f.tree_cell("Beta.md");
    f.click(x, y);
    f.click(x, y);
    assert!(!f.app.state.tabs.tabs[0].preview, "a double click makes the tab permanent");
    f.open("Gamma.md");
    assert_eq!(f.titles(), ["Beta", "Gamma"]);
    assert_eq!(f.app.state.tabs.active, 1);
    assert!(f.app.state.tabs.tabs[1].preview);
    f.open("Delta.md");
    assert_eq!(f.titles(), ["Beta", "Delta"], "the new preview tab is the one replaced");
}

#[test]
fn editing_a_preview_tab_makes_it_permanent() {
    let mut f = TabsApp::new();
    assert!(f.app.state.tabs.tabs[0].preview);
    f.key(KeyCode::Char('e'));
    assert_eq!(f.app.editor.mode, Mode::Edit);
    assert!(!f.app.state.tabs.tabs[0].preview);
}

#[test]
fn middle_click_and_ctrl_click_open_a_tab_of_their_own() {
    let mut f = TabsApp::new();
    f.middle_click_file("Beta.md");
    assert_eq!(f.titles(), ["Alpha", "Beta"]);
    assert_eq!(f.app.state.tabs.active, 1);
    assert!(!f.app.state.tabs.tabs[1].preview, "an explicitly opened tab is permanent");
    let (x, y) = f.tree_cell("Gamma.md");
    f.mouse_with(MouseEventKind::Down(MouseButton::Left), x, y, KeyModifiers::CONTROL);
    assert_eq!(f.titles(), ["Alpha", "Beta", "Gamma"]);
    assert_eq!(f.open_path().unwrap(), f.vault().join("Gamma.md"));
}

#[test]
fn opening_an_open_file_focuses_its_tab() {
    let mut f = TabsApp::new();
    f.middle_click_file("Beta.md");
    f.middle_click_file("Gamma.md");
    assert_eq!(f.titles(), ["Alpha", "Beta", "Gamma"]);
    f.open("Beta.md");
    assert_eq!(f.titles(), ["Alpha", "Beta", "Gamma"], "no duplicate tab");
    assert_eq!(f.app.state.tabs.active, 1);
    assert_eq!(f.open_path().unwrap(), f.vault().join("Beta.md"));
}

#[test]
fn a_pinned_tab_is_never_replaced_and_pinned_tabs_gather_on_the_left() {
    let mut f = TabsApp::new();
    f.open("Beta.md");
    f.key(KeyCode::Char('g'));
    f.key(KeyCode::Char('p'));
    assert!(f.app.state.tabs.tabs[0].pinned);
    assert!(!f.app.state.tabs.tabs[0].preview, "pinning makes it permanent");
    f.open("Gamma.md");
    assert_eq!(f.titles(), ["Beta", "Gamma"], "the pinned tab stays and a new one opens");
    f.middle_click_file("Delta.md");
    assert_eq!(f.titles(), ["Beta", "Gamma", "Delta"]);
    f.app.tab_toggle_pin(2);
    assert_eq!(f.titles(), ["Beta", "Delta", "Gamma"], "a pinned tab joins the pinned ones");
    assert_eq!(f.app.state.tabs.active, 1, "the active tab is followed to its new place");
    f.app.tab_toggle_pin(0);
    assert_eq!(f.titles(), ["Delta", "Beta", "Gamma"], "an unpinned tab leaves the pinned group");
}

#[test]
fn duplicate_titles_get_their_folder() {
    let mut f = TabsApp::new();
    f.open_in_new_tab(f.vault().join("Docs/Index.md"));
    f.open_in_new_tab(f.vault().join("Other/Index.md"));
    assert_eq!(f.titles(), ["Alpha", "Docs/Index", "Other/Index"]);
    f.app.tab_close(1);
    assert_eq!(f.titles(), ["Alpha", "Index"], "alone, a title needs no folder");
}

// ---- each tab remembers how it was left -------------------------------------------------------------------

#[test]
fn a_tab_keeps_its_scroll_cursor_selection_and_folds() {
    let mut f = TabsApp::new();
    f.app.document.content_cursor = 12;
    f.app.document.content_scroll_offset = 9;
    f.app.document.content_selection = Some(crate::app::ContentSelection { anchor: (2, 0), head: (2, 6), generation: f.app.document.document_generation, exact: true });
    f.app.document.heading_fold_states.insert(0, true);
    f.middle_click_file("Beta.md");
    assert_eq!(f.app.document.content_cursor, 0, "a new document starts at the top");
    assert!(f.app.document.content_scroll_offset <= 1);
    assert!(!f.app.content_has_selection(), "the selection belongs to Alpha");
    f.app.document.content_cursor = 3;
    f.app.document.content_scroll_offset = 2;
    f.app.tab_activate(0);
    assert_eq!(f.active_title(), "Alpha");
    assert_eq!((f.app.document.content_cursor, f.app.document.content_scroll_offset), (12, 9));
    assert_eq!(f.app.document.content_selection.map(|selection| (selection.anchor, selection.head)), Some(((2, 0), (2, 6))));
    assert_eq!(f.app.document.content_selection.unwrap().generation, f.app.document.document_generation, "the restored selection belongs to the reloaded document");
    assert_eq!(f.app.document.heading_fold_states.get(&0), Some(&true));
    f.app.tab_activate(1);
    assert_eq!((f.app.document.content_cursor, f.app.document.content_scroll_offset), (3, 2));
    assert!(!f.app.content_has_selection());
    assert!(f.app.document.heading_fold_states.is_empty(), "Beta has no folds");
}

#[test]
fn a_tab_in_edit_mode_keeps_its_buffer_and_undo_history() {
    let mut f = TabsApp::new();
    f.middle_click_file("Beta.md");
    f.previous_tab_keys();
    assert_eq!(f.active_title(), "Alpha");
    f.key(KeyCode::Char('e'));
    assert_eq!(f.app.editor.mode, Mode::Edit);
    f.type_text("XY");
    assert!(f.app.editor.text().starts_with("XY# Alpha"));
    // Leaving for the next tab (a key that works in the editor) takes the edit session along.
    f.next_tab_keys();
    assert_eq!(f.active_title(), "Beta");
    assert_eq!(f.app.editor.mode, Mode::Normal, "Beta is shown, not edited");
    assert!(f.app.state.tabs.tabs[0].modified, "Alpha has unsaved changes");
    assert!(f.row_has(f.app.state.tabs.bar.y, crate::ui::icons::TAB_MODIFIED), "the dot is drawn: {}", f.bar_row());
    assert_eq!(std::fs::read_to_string(f.vault().join("Alpha.md")).unwrap(), long_note("Alpha"), "nothing was written");
    f.previous_tab_keys();
    assert_eq!(f.active_title(), "Alpha");
    assert_eq!(f.app.editor.mode, Mode::Edit, "the tab is back in the editor");
    assert!(f.app.editor.text().starts_with("XY# Alpha"));
    assert_eq!(f.app.editor.cursor(), (0, 2), "with its cursor");
    f.press(KeyCode::Char('z'), KeyModifiers::CONTROL);
    assert!(f.app.editor.text().starts_with("# Alpha"), "and its undo history: {:?}", &f.app.editor.text()[..12]);
}

#[test]
fn a_spreadsheet_tab_keeps_its_cell_cursor() {
    let mut f = TabsApp::new();
    f.middle_click_file("Data.xlsx");
    f.wait_for_sheet();
    f.app.sheet_jump(2, 1, false);
    assert_eq!((f.app.structured.sheet.cursor().row, f.app.structured.sheet.cursor().column), (2, 1));
    f.app.tab_activate(0);
    assert_eq!(f.active_title(), "Alpha");
    f.app.tab_activate(1);
    f.wait_for_sheet();
    let cursor = f.app.structured.sheet.cursor();
    assert_eq!((cursor.row, cursor.column), (2, 1), "the cell cursor came back with the sheet");
    assert!(f.row_has(f.app.state.tabs.bar.y, crate::ui::icons::SHEET), "the tab carries the spreadsheet icon");
}

#[test]
fn a_word_tab_keeps_its_scroll_and_stays_read_only() {
    let mut f = TabsApp::new();
    f.middle_click_file("Report.docx");
    assert_eq!(f.titles(), ["Alpha", "Report"]);
    assert!(f.row_has(f.app.state.tabs.bar.y, crate::ui::icons::WORD), "{}", f.bar_row());
    assert!(f.app.is_read_only());
    f.app.document.content_cursor = 1;
    f.app.tab_activate(0);
    assert!(!f.app.is_read_only());
    f.app.tab_activate(1);
    assert_eq!(f.app.document.content_cursor, 1);
    f.key(KeyCode::Char('e'));
    assert_eq!(f.app.editor.mode, Mode::Normal, "a Word document still cannot be edited");
}

#[test]
fn a_canvas_tab_keeps_its_camera() {
    let mut f = TabsApp::new();
    std::fs::write(f.vault().join("Board.canvas"), r#"{"nodes":[{"id":"a","type":"text","text":"x","x":0,"y":0,"width":100,"height":50}],"edges":[]}"#).unwrap();
    f.app.reload_on_focus();
    f.draw();
    f.open_in_new_tab(f.vault().join("Board.canvas"));
    f.draw();
    f.app.structured.canvas.viewport_x = 321.0;
    f.app.structured.canvas.viewport_y = -7.0;
    f.app.structured.canvas.zoom = 1.5;
    f.app.tab_activate(0);
    f.app.tab_activate(1);
    assert_eq!((f.app.structured.canvas.viewport_x, f.app.structured.canvas.viewport_y, f.app.structured.canvas.zoom), (321.0, -7.0, 1.5));
}

// ---- keys -------------------------------------------------------------------------------------------------

#[test]
fn next_previous_and_go_to_keys() {
    let mut f = TabsApp::new();
    for name in ["Beta.md", "Gamma.md", "Delta.md"] {
        f.middle_click_file(name);
    }
    assert_eq!(f.titles(), ["Alpha", "Beta", "Gamma", "Delta"]);
    assert_eq!(f.app.state.tabs.active, 3);
    f.key(KeyCode::Char('g'));
    f.key(KeyCode::Char('t'));
    assert_eq!(f.app.state.tabs.active, 0, "gt wraps to the first tab");
    f.key(KeyCode::Char('g'));
    f.press(KeyCode::Char('T'), SHIFT);
    assert_eq!(f.app.state.tabs.active, 3, "gT goes back, wrapping");
    f.previous_tab_keys();
    assert_eq!(f.app.state.tabs.active, 2);
    f.next_tab_keys();
    f.next_tab_keys();
    assert_eq!(f.app.state.tabs.active, 0);
    f.press(KeyCode::Char('3'), KeyModifiers::ALT);
    assert_eq!(f.app.state.tabs.active, 2, "Alt+3");
    f.key(KeyCode::Char('g'));
    f.key(KeyCode::Char('1'));
    assert_eq!(f.app.state.tabs.active, 0, "g 1");
    f.press(KeyCode::Char('9'), KeyModifiers::ALT);
    assert_eq!(f.app.state.tabs.active, 3, "9 is the last tab");
}

#[test]
fn close_and_reopen_keys() {
    let mut f = TabsApp::new();
    f.middle_click_file("Beta.md");
    f.middle_click_file("Gamma.md");
    f.app.tab_activate(1);
    f.press(KeyCode::Char('w'), KeyModifiers::CONTROL);
    assert_eq!(f.titles(), ["Alpha", "Gamma"]);
    assert_eq!(f.active_title(), "Gamma", "the neighbour on the right takes over");
    f.press(KeyCode::Char('w'), KeyModifiers::CONTROL);
    assert_eq!(f.titles(), ["Alpha"], "the last tab on the right: the one on the left");
    f.press(KeyCode::Char('w'), KeyModifiers::CONTROL);
    assert_eq!(f.titles(), ["Alpha"], "the only tab is never closed");
    f.press(KeyCode::Char('t'), KeyModifiers::CONTROL | SHIFT);
    assert_eq!(f.titles(), ["Alpha", "Gamma"], "the tab closed last comes back first");
    assert_eq!(f.active_title(), "Gamma");
    f.key(KeyCode::Char('g'));
    f.key(KeyCode::Char('r'));
    assert_eq!(f.titles(), ["Alpha", "Beta", "Gamma"], "and then the one before, in its old place");
    f.key(KeyCode::Char('g'));
    f.key(KeyCode::Char('r'));
    assert_eq!(f.titles().len(), 3, "nothing more to reopen");
}

#[test]
fn a_reopened_tab_whose_file_is_gone_is_skipped() {
    let mut f = TabsApp::new();
    f.middle_click_file("Beta.md");
    f.app.tab_close(1);
    std::fs::remove_file(f.vault().join("Beta.md")).unwrap();
    f.app.reload_on_focus();
    assert!(!f.app.tab_reopen());
    assert_eq!(f.titles(), ["Alpha"]);
}

#[test]
fn tab_keys_are_configurable() {
    let mut f = TabsApp::new();
    f.middle_click_file("Beta.md");
    let mut config = f.app.state.config.clone();
    config.keybindings.0.insert("next_tab".into(), vec!["alt+n".into()]);
    f.app.state.keymap = crate::keybindings::Keymap::from_config(&config.keybindings).unwrap();
    f.press(KeyCode::Char('n'), KeyModifiers::ALT);
    assert_eq!(f.active_title(), "Alpha");
    assert_eq!(f.app.state.keymap.binding_label(crate::keybindings::AppCommand::NextTab), "Alt+n", "the default gt is rebound away");
}

#[test]
fn inside_a_spreadsheet_ctrl_page_down_still_switches_sheets_and_gt_switches_tabs() {
    let mut f = TabsApp::new();
    f.middle_click_file("Data.xlsx");
    f.wait_for_sheet();
    f.app.state.focus = Focus::Content;
    f.next_tab_keys();
    assert_eq!(f.active_title(), "Data", "the spreadsheet owns Ctrl+PageDown");
    f.key(KeyCode::Char('g'));
    f.key(KeyCode::Char('t'));
    assert_eq!(f.active_title(), "Alpha", "gt is free");
}

// ---- unsaved changes --------------------------------------------------------------------------------------

fn edited_alpha_in_the_background() -> TabsApp {
    let mut f = TabsApp::new();
    f.middle_click_file("Beta.md");
    f.previous_tab_keys();
    f.key(KeyCode::Char('e'));
    f.type_text("Q");
    f.next_tab_keys();
    assert!(f.app.state.tabs.tabs[0].modified);
    f
}

#[test]
fn closing_a_modified_tab_asks_and_discarding_closes_it() {
    let mut f = edited_alpha_in_the_background();
    assert!(!f.app.tab_close(0), "not closed yet");
    assert_eq!(f.app.state.dialog, DialogState::UnsavedChanges);
    assert_eq!(f.active_title(), "Alpha", "the tab with the changes is brought forward");
    f.key(KeyCode::Char('d'));
    assert_eq!(f.titles(), ["Beta"]);
    assert_eq!(f.app.state.dialog, DialogState::None);
    assert_eq!(std::fs::read_to_string(f.vault().join("Alpha.md")).unwrap(), long_note("Alpha"));
}

#[test]
fn closing_a_modified_tab_and_saving_writes_then_closes() {
    let mut f = edited_alpha_in_the_background();
    f.app.tab_close(0);
    f.key(KeyCode::Char('s'));
    assert_eq!(f.titles(), ["Beta"]);
    assert!(std::fs::read_to_string(f.vault().join("Alpha.md")).unwrap().starts_with("Q# Alpha"));
}

#[test]
fn keeping_editing_cancels_the_close() {
    let mut f = edited_alpha_in_the_background();
    f.app.tab_close(0);
    f.key(KeyCode::Esc);
    assert_eq!(f.titles(), ["Alpha", "Beta"]);
    assert_eq!(f.app.editor.mode, Mode::Edit);
    assert!(f.app.state.tabs.pending.is_none());
}

#[test]
fn quitting_with_a_modified_background_tab_asks_first() {
    let mut f = edited_alpha_in_the_background();
    assert!(!f.press(KeyCode::Char('q'), KeyModifiers::NONE), "the quit waits for the answer");
    assert_eq!(f.app.state.dialog, DialogState::UnsavedChanges);
    assert!(f.press(KeyCode::Char('d'), KeyModifiers::NONE), "discarding goes ahead with the quit");
}

#[test]
fn the_modified_dot_follows_the_edit_and_the_save() {
    let mut f = TabsApp::new();
    f.key(KeyCode::Char('e'));
    assert!(!f.app.state.tabs.tabs[0].modified);
    f.type_text("Z");
    f.draw();
    assert!(f.app.state.tabs.tabs[0].modified);
    assert!(f.row_has(f.app.state.tabs.bar.y, crate::ui::icons::TAB_MODIFIED));
    f.press(KeyCode::Char('s'), KeyModifiers::CONTROL);
    f.draw();
    assert!(!f.app.state.tabs.tabs[0].modified, "saved");
    assert!(!f.row_has(f.app.state.tabs.bar.y, crate::ui::icons::TAB_MODIFIED));
}

// ---- mouse ------------------------------------------------------------------------------------------------

fn three_tabs() -> TabsApp {
    let mut f = TabsApp::new();
    f.middle_click_file("Beta.md");
    f.middle_click_file("Gamma.md");
    assert_eq!(f.titles(), ["Alpha", "Beta", "Gamma"]);
    f
}

#[test]
fn clicking_a_tab_selects_it() {
    let mut f = three_tabs();
    let (x, y) = f.tab_cell(0);
    f.click(x, y);
    assert_eq!(f.active_title(), "Alpha");
    assert_eq!(f.open_path().unwrap(), f.vault().join("Alpha.md"));
    assert_eq!(f.app.state.focus, Focus::Content);
    let (x, y) = f.tab_cell(1);
    f.click(x, y);
    assert_eq!(f.active_title(), "Beta");
}

#[test]
fn the_close_button_closes_the_tab() {
    let mut f = three_tabs();
    let close = f.rect_of(Target::TabClose(2));
    f.click(close.x + 1, close.y);
    assert_eq!(f.titles(), ["Alpha", "Beta"]);
    assert_eq!(f.active_title(), "Beta");
    assert!(f.row_has(f.app.state.tabs.bar.y, crate::ui::icons::TAB_CLOSE), "the active tab shows its close button");
}

#[test]
fn an_inactive_tab_shows_its_close_button_only_under_the_pointer() {
    let mut f = three_tabs();
    let hit = f.app.state.tabs.hits[0].clone();
    let button_column = hit.close.unwrap().x + 1;
    assert_ne!(f.terminal.backend().buffer()[(button_column, hit.rect.y)].symbol(), crate::ui::icons::TAB_CLOSE);
    f.mouse(MouseEventKind::Moved, hit.rect.x + 2, hit.rect.y);
    assert_eq!(f.terminal.backend().buffer()[(button_column, hit.rect.y)].symbol(), crate::ui::icons::TAB_CLOSE);
    f.mouse(MouseEventKind::Moved, 0, 20);
    assert_ne!(f.terminal.backend().buffer()[(button_column, hit.rect.y)].symbol(), crate::ui::icons::TAB_CLOSE);
}

#[test]
fn middle_click_closes_a_tab_without_selecting_it() {
    let mut f = three_tabs();
    let (x, y) = f.tab_cell(1);
    f.mouse(MouseEventKind::Down(MouseButton::Middle), x, y);
    assert_eq!(f.titles(), ["Alpha", "Gamma"]);
    assert_eq!(f.active_title(), "Gamma", "the active tab stays");
    assert_eq!(f.open_path().unwrap(), f.vault().join("Gamma.md"));
}

#[test]
fn middle_click_leaves_a_pinned_tab_and_its_pin_unpins_it() {
    let mut f = three_tabs();
    f.app.tab_toggle_pin(0);
    f.draw();
    let (x, y) = f.tab_cell(0);
    f.mouse(MouseEventKind::Down(MouseButton::Middle), x, y);
    assert_eq!(f.titles().len(), 3, "a pinned tab does not close by accident");
    assert!(f.row_has(f.app.state.tabs.bar.y, crate::ui::icons::TAB_PIN));
    let pin = f.rect_of(Target::TabClose(0));
    f.click(pin.x + 1, pin.y);
    assert!(!f.app.state.tabs.tabs[0].pinned);
}

#[test]
fn dragging_a_tab_reorders_the_tabs() {
    let mut f = three_tabs();
    let (x0, y) = f.tab_cell(0);
    let (x2, _) = f.tab_cell(2);
    f.mouse(MouseEventKind::Down(MouseButton::Left), x0, y);
    assert_eq!(f.app.state.tabs.drag, Some(0));
    f.mouse(MouseEventKind::Drag(MouseButton::Left), x2, y);
    assert_eq!(f.titles(), ["Beta", "Gamma", "Alpha"]);
    assert_eq!(f.active_title(), "Alpha", "the dragged tab is the active one and stays so");
    f.mouse(MouseEventKind::Up(MouseButton::Left), x2, y);
    assert_eq!(f.app.state.tabs.drag, None);
    assert_eq!(f.app.state.tabs.active, 2);
    assert_eq!(f.open_path().unwrap(), f.vault().join("Alpha.md"), "the document is the one dragged");
}

#[test]
fn a_dragged_tab_cannot_leave_its_pinned_or_unpinned_group() {
    let mut f = three_tabs();
    f.app.tab_toggle_pin(0);
    f.draw();
    let (x1, y) = f.tab_cell(1);
    let (x0, _) = f.tab_cell(0);
    f.mouse(MouseEventKind::Down(MouseButton::Left), x1, y);
    f.mouse(MouseEventKind::Drag(MouseButton::Left), x0, y);
    f.mouse(MouseEventKind::Up(MouseButton::Left), x0, y);
    assert_eq!(f.titles(), ["Alpha", "Beta", "Gamma"], "Beta stays right of the pinned Alpha");
}

#[test]
fn the_wheel_over_the_tab_bar_scrolls_it_through_row_viewport() {
    let mut f = TabsApp::with_width(70);
    for name in ["Beta.md", "Gamma.md", "Delta.md"] {
        f.middle_click_file(name);
    }
    f.open_in_new_tab(f.vault().join("Docs/Index.md"));
    f.open_in_new_tab(f.vault().join("Other/Index.md"));
    assert!(f.app.state.tabs.scroll_left.is_some() && f.app.state.tabs.scroll_right.is_some(), "the tabs overflow: {}", f.bar_row());
    let calls = crate::ui::row_viewport::tests::wheel_calls();
    let before = f.app.state.tabs.viewport;
    let bar = f.app.state.tabs.bar;
    for _ in 0..3 {
        f.mouse(MouseEventKind::ScrollUp, bar.x + bar.width / 2, bar.y);
    }
    assert!(f.app.state.tabs.viewport < before, "scrolled left: {before:?} -> {:?}", f.app.state.tabs.viewport);
    assert!(crate::ui::row_viewport::tests::wheel_calls() > calls, "the wheel went through row_viewport::apply_wheel");
    let scrolled = f.app.state.tabs.viewport;
    f.mouse(MouseEventKind::ScrollDown, bar.x + bar.width / 2, bar.y);
    assert!(f.app.state.tabs.viewport > scrolled);
    assert_eq!(f.app.state.tabs.active, 5, "wheeling does not change the active tab");
}

// ---- overflow ---------------------------------------------------------------------------------------------

#[test]
fn the_active_tab_is_kept_in_view_when_the_tabs_overflow() {
    let mut f = TabsApp::with_width(70);
    for name in ["Beta.md", "Gamma.md", "Delta.md"] {
        f.middle_click_file(name);
    }
    f.open_in_new_tab(f.vault().join("Docs/Index.md"));
    f.open_in_new_tab(f.vault().join("Other/Index.md"));
    let bar = f.app.state.tabs.bar;
    let visible = |f: &TabsApp, index: usize| f.app.state.tabs.hits.iter().find(|hit| hit.index == index).is_some_and(|hit| hit.rect.x >= bar.x + 2 && hit.rect.right() <= bar.right() - 2);
    assert!(visible(&f, 5), "the new active tab is shown whole: {:?}", f.app.state.tabs.hits);
    assert!(!visible(&f, 0), "and the first one has scrolled out");
    f.app.tab_activate(0);
    f.draw();
    assert!(visible(&f, 0), "going to the first tab scrolls back");
    assert_eq!(f.app.state.tabs.viewport, crate::ui::row_viewport::RowViewport::default());
    for index in 0..6 {
        f.app.tab_activate(index);
        f.draw();
        assert!(visible(&f, index), "tab {index} is visible when active");
    }
    let hit = f.app.state.tabs.hits.last().unwrap().clone();
    assert!(hit.rect.right() <= bar.right() - 2, "nothing is drawn under the right arrow");
}

#[test]
fn the_scroll_arrows_move_hidden_tabs_into_view() {
    let mut f = TabsApp::with_width(70);
    for name in ["Beta.md", "Gamma.md", "Delta.md"] {
        f.middle_click_file(name);
    }
    f.open_in_new_tab(f.vault().join("Docs/Index.md"));
    assert!(f.row_has(f.app.state.tabs.bar.y, crate::ui::icons::TAB_SCROLL_LEFT));
    let left = f.rect_of(Target::TabScroll(-1));
    let before = f.app.state.tabs.viewport;
    f.click(left.x, left.y);
    assert!(f.app.state.tabs.viewport < before);
}

#[test]
fn everything_that_fits_is_not_scrolled_and_has_no_arrows() {
    let f = three_tabs();
    assert!(f.app.state.tabs.scroll_left.is_none() && f.app.state.tabs.scroll_right.is_none());
    assert!(!f.row_has(f.app.state.tabs.bar.y, crate::ui::icons::TAB_SCROLL_LEFT));
}

// ---- context menu -----------------------------------------------------------------------------------------

fn right_click_tab(f: &mut TabsApp, index: usize) {
    let (x, y) = f.tab_cell(index);
    f.mouse(MouseEventKind::Down(MouseButton::Right), x, y);
}

fn menu_labels(f: &TabsApp) -> Vec<&'static str> {
    f.app.state.context_menu.as_ref().map(|menu| menu.items.iter().map(|item| item.label).collect()).unwrap_or_default()
}

#[test]
fn right_clicking_a_tab_offers_its_items() {
    let mut f = three_tabs();
    right_click_tab(&mut f, 1);
    assert_eq!(menu_labels(&f), ["Close", "Close Others", "Close to the Right", "Pin", "Copy Path", "Reveal in File Tree"]);
    assert_eq!(f.app.state.tabs.active, 2, "right-clicking does not switch tabs");
    f.key(KeyCode::Esc);
    f.app.tab_toggle_pin(2);
    f.draw();
    right_click_tab(&mut f, 0);
    assert_eq!(menu_labels(&f)[3], "Unpin");
    f.key(KeyCode::Esc);
    // The last tab has nothing to its right; a lone tab has nothing to close.
    right_click_tab(&mut f, 2);
    assert!(!menu_labels(&f).contains(&"Close to the Right"));
}

fn run_menu(f: &mut TabsApp, menu: usize, label: &str) {
    let action = f.menu_action(menu, label);
    run_menu_action(&mut f.app, action);
    f.draw();
}

fn run_tab_item(f: &mut TabsApp, index: usize, action: ContextAction) {
    let target = f.app.tab_context_target(index).unwrap();
    run_context_action(&mut f.app, target, action);
    f.draw();
}

#[test]
fn context_close_others_and_to_the_right() {
    let mut f = three_tabs();
    f.middle_click_file("Delta.md");
    f.app.tab_toggle_pin(0);
    run_tab_item(&mut f, 2, ContextAction::TabCloseRight);
    assert_eq!(f.titles(), ["Alpha", "Beta", "Gamma"]);
    assert_eq!(f.active_title(), "Gamma");
    run_tab_item(&mut f, 2, ContextAction::TabCloseOthers);
    assert_eq!(f.titles(), ["Alpha", "Gamma"], "the pinned tab survives Close Others");
    run_tab_item(&mut f, 1, ContextAction::TabClose);
    assert_eq!(f.titles(), ["Alpha"]);
}

#[test]
fn context_close_others_keeps_tabs_with_unsaved_changes() {
    let mut f = edited_alpha_in_the_background();
    f.middle_click_file("Gamma.md");
    run_tab_item(&mut f, 2, ContextAction::TabCloseOthers);
    assert_eq!(f.titles(), ["Alpha", "Gamma"], "Alpha has unsaved changes and stays");
}

#[test]
fn context_pin_copy_path_and_reveal() {
    let mut f = three_tabs();
    run_tab_item(&mut f, 2, ContextAction::TabTogglePin);
    assert!(f.app.state.tabs.tabs[0].pinned, "the pinned tab moved to the left");
    run_tab_item(&mut f, 1, ContextAction::TabCopyPath);
    assert_eq!(f.app.clipboard().get_text().unwrap().unwrap(), f.vault().join("Alpha.md").to_string_lossy());
    f.app.state.focus = Focus::Content;
    run_tab_item(&mut f, 2, ContextAction::TabReveal);
    assert_eq!(f.app.state.focus, Focus::Sidebar);
    let row = f.app.vault.selected_sidebar_index;
    assert_eq!(f.app.sidebar_row_path(row).unwrap().0, f.vault().join("Beta.md"), "the tab's file is selected in the tree");
    assert_eq!(f.active_title(), "Gamma", "without opening it");
}

#[test]
fn reveal_expands_the_folders_above_the_file() {
    let mut f = TabsApp::new();
    f.open_in_new_tab(f.vault().join("Docs/Index.md"));
    f.open("Beta.md");
    run_tab_item(&mut f, 1, ContextAction::TabReveal);
    let row = f.app.vault.selected_sidebar_index;
    assert_eq!(f.app.sidebar_row_path(row).unwrap().0, f.vault().join("Docs/Index.md"));
}

// ---- persistence ------------------------------------------------------------------------------------------

fn restart(f: &TabsApp) -> App {
    let mut config = f.app.state.config.clone();
    config.ui.tabs = true;
    let dependencies = AppDependencies::headless(f.root.join("config"), f.root.join("cache"));
    let mut app = App::new_injected(config, f.vault(), None, dependencies);
    app.state.show_welcome = false;
    app.state.show_changelog = false;
    app.state.dialog = DialogState::None;
    app
}

#[test]
fn the_open_tabs_and_the_active_one_survive_a_restart() {
    let mut f = three_tabs();
    f.middle_click_file("Delta.md");
    f.app.tab_toggle_pin(1);
    f.app.tab_activate(2);
    f.app.save_last_opened_note_to_cache();
    let titles = f.titles();
    let active = f.app.state.tabs.active;
    let app = restart(&f);
    let restored: Vec<String> = (0..app.state.tabs.tabs.len()).map(|index| app.tab_title(index)).collect();
    assert_eq!(restored, titles);
    assert_eq!(app.state.tabs.active, active);
    assert!(app.state.tabs.tabs[0].pinned && !app.state.tabs.tabs[1].pinned);
    assert_eq!(app.current_note().unwrap().title, f.active_title());
}

#[test]
fn a_missing_file_is_dropped_from_the_restored_tabs_without_a_word() {
    let f = three_tabs();
    f.app.save_last_opened_note_to_cache();
    std::fs::remove_file(f.vault().join("Beta.md")).unwrap();
    let app = restart(&f);
    let restored: Vec<String> = (0..app.state.tabs.tabs.len()).map(|index| app.tab_title(index)).collect();
    assert_eq!(restored, ["Alpha", "Gamma"]);
    assert!(app.state.toast.is_none() && app.state.status_message.is_none(), "no error is shown");
}

#[test]
fn tabs_of_another_folder_are_not_restored() {
    let f = three_tabs();
    f.app.save_last_opened_note_to_cache();
    let mut app = {
        let mut config = f.app.state.config.clone();
        let other = f.root.join("other-vault");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("Solo.md"), "# Solo\n").unwrap();
        config.ui.tabs = true;
        App::new_injected(config, other, None, AppDependencies::headless(f.root.join("config"), f.root.join("cache")))
    };
    app.tabs_reconcile();
    assert_eq!(app.state.tabs.tabs.len(), 1);
    assert_eq!(app.tab_title(0), "Solo");
}

#[test]
fn a_corrupt_state_file_is_ignored() {
    let f = TabsApp::new();
    std::fs::create_dir_all(f.root.join("cache")).unwrap();
    std::fs::write(f.root.join("cache/tabs.json"), "{ not json").unwrap();
    let app = restart(&f);
    assert_eq!(app.state.tabs.tabs.len(), 1);
}

// ---- the setting, the layout and the frame ----------------------------------------------------------------

#[test]
fn with_tabs_off_the_layout_and_the_keys_are_as_before() {
    let on = TabsApp::new();
    let mut off = TabsApp::build(130, false);
    assert!(off.app.state.tabs.tabs.is_empty() && off.app.state.tabs.hits.is_empty());
    assert_eq!(off.app.state.tabs.bar, Rect::default());
    assert_eq!(on.app.state.content_area.y, off.app.state.content_area.y + 1, "the bar took one row");
    assert_eq!(on.app.state.content_area.height + 1, off.app.state.content_area.height);
    assert_eq!(off.app.state.regions.iter().filter(|(_, target)| matches!(target, Target::Tab(_) | Target::TabBar)).count(), 0);
    assert!(!off.row_has(1, crate::ui::icons::TAB_CAP_LEFT));
    off.open("Beta.md");
    off.press(KeyCode::Char('w'), KeyModifiers::CONTROL);
    assert!(off.app.state.tabs.tabs.is_empty(), "no tab is ever tracked");
    assert_eq!(off.app.current_note().unwrap().title, "Beta");
    assert!(!crate::event::app_command_available(&off.app, crate::keybindings::AppCommand::NextTab));
    off.app.tabs_write();
    assert!(!off.root.join("cache/tabs.json").exists(), "and nothing is saved");
}

#[test]
fn zen_mode_hides_the_bar_and_gives_the_row_back() {
    let mut f = three_tabs();
    let with = f.app.state.content_area.height;
    f.press(KeyCode::Char('z'), KeyModifiers::CONTROL);
    assert!(f.app.state.zen_mode);
    assert_eq!(f.app.state.tabs.hits.len(), 0);
    assert!(f.app.state.content_area.height >= with, "the content has the row back");
    f.press(KeyCode::Char('z'), KeyModifiers::CONTROL);
    assert!(!f.app.state.tabs.hits.is_empty());
}

#[test]
fn the_bar_draws_every_tab_with_icon_title_and_rounded_ends() {
    let mut f = three_tabs();
    let row = f.bar_row();
    for needle in ["Alpha", "Beta", "Gamma", crate::ui::icons::NOTE, crate::ui::icons::TAB_CAP_LEFT, crate::ui::icons::TAB_CAP_RIGHT] {
        assert!(row.contains(needle), "{needle:?} in {row:?}");
    }
    // The active tab alone shows a close button, and previews are italic.
    assert_eq!(row.matches(crate::ui::icons::TAB_CLOSE).count(), 1);
    f.open("Delta.md");
    let preview = f.app.state.tabs.hits.last().unwrap().rect;
    let italic = f.terminal.backend().buffer()[(preview.x + 4, preview.y)].modifier.contains(ratatui::style::Modifier::ITALIC);
    assert!(italic, "a preview tab's title is italic");
}

#[test]
fn the_active_tab_is_accented_and_the_others_are_dim() {
    let f = three_tabs();
    let buffer = f.terminal.backend().buffer();
    let bg = |index: usize| buffer[(f.app.state.tabs.hits[index].rect.x + 2, f.app.state.tabs.bar.y)].bg;
    assert_ne!(bg(2), bg(0), "active and inactive pills differ");
    assert_eq!(bg(0), bg(1));
}

#[test]
fn switching_tabs_clears_the_previous_documents_graphics() {
    let mut f = TabsApp::new();
    f.app.state.big_text_supported = true;
    std::fs::write(f.vault().join("Alpha.md"), "# Big title\n\nbody\n").unwrap();
    std::fs::write(f.vault().join("Beta.md"), "plain text only\n").unwrap();
    f.app.reload_on_focus();
    f.middle_click_file("Beta.md");
    f.app.tab_activate(0);
    let mut terminal = Terminal::new(TestBackend::new(130, 34)).unwrap();
    let skipped = |terminal: &mut Terminal<TestBackend>, app: &mut App| {
        let frame = terminal.draw(|frame| crate::ui::render(frame, app)).unwrap();
        frame.buffer.content().iter().filter(|cell| cell.diff_option == ratatui::buffer::CellDiffOption::Skip).count()
    };
    assert!(skipped(&mut terminal, &mut f.app) > 0, "the big heading of Alpha is drawn");
    f.app.state.needs_full_clear = false;
    f.app.tab_activate(1);
    assert!(f.app.state.needs_full_clear, "the screen is redrawn in full");
    assert!(f.app.images.image_states.is_empty());
    assert_eq!(skipped(&mut terminal, &mut f.app), 0, "nothing of Alpha's heading is left on screen");
}

// ---- menus ------------------------------------------------------------------------------------------------

#[test]
fn the_menus_hold_the_tab_commands() {
    let mut f = three_tabs();
    let file = f.app.menu_rows_at(0, &[]);
    assert!(file.iter().any(|row| row.row.label == "Close Tab" && row.row.enabled));
    let go: Vec<String> = f.app.menu_rows_at(3, &[]).into_iter().map(|row| row.row.label).collect();
    for label in ["Next Tab", "Previous Tab", "Reopen Closed Tab", "Open Tabs"] {
        assert!(go.iter().any(|row| row == label), "{label} in {go:?}");
    }
    let view: Vec<String> = f.app.menu_rows_at(2, &[]).into_iter().map(|row| row.row.label).collect();
    assert!(view.iter().any(|row| row == "Pin Tab"));
    // Reopen has nothing to do yet.
    assert!(!f.app.menu_rows_at(3, &[]).into_iter().find(|row| row.row.label == "Reopen Closed Tab").unwrap().row.enabled);
    assert_eq!(f.app.state.menu_bar.open.is_some(), false);
    let _ = &mut f;
}

#[test]
fn menu_items_run_the_tab_commands() {
    let mut f = three_tabs();
    run_menu(&mut f, 3, "Previous Tab");
    assert_eq!(f.active_title(), "Beta");
    run_menu(&mut f, 3, "Next Tab");
    assert_eq!(f.active_title(), "Gamma");
    run_menu(&mut f, 2, "Pin Tab");
    assert!(f.app.state.tabs.tabs[0].pinned, "Gamma is pinned and moved to the front");
    let open_tabs = f.app.menu_rows_at(3, &[]).iter().position(|row| row.row.label == "Open Tabs").unwrap();
    let list = f.app.menu_rows_at(3, &[open_tabs]);
    let labels: Vec<_> = list.iter().map(|row| (row.row.label.clone(), row.row.checked)).collect();
    assert_eq!(labels, [("Gamma".to_string(), Some(true)), ("Alpha".to_string(), Some(false)), ("Beta".to_string(), Some(false))]);
    run_menu_action(&mut f.app, list[2].action.unwrap());
    assert_eq!(f.active_title(), "Beta");
    run_menu(&mut f, 0, "Close Tab");
    assert_eq!(f.titles(), ["Gamma", "Alpha"]);
    run_menu(&mut f, 3, "Reopen Closed Tab");
    assert_eq!(f.titles().len(), 3);
    assert_eq!(f.active_title(), "Beta");
}

#[test]
fn the_menus_work_from_the_keyboard_too() {
    let mut f = three_tabs();
    f.press(KeyCode::Char('g'), KeyModifiers::ALT);
    assert_eq!(f.app.state.menu_bar.open.as_ref().map(|open| open.menu), Some(3));
    f.key(KeyCode::Char('e'));
    assert_eq!(f.active_title(), "Beta", "Alt+G, then the mnemonic of Previous Tab");
    let _ = MENUS.len();
}

#[test]
fn deleting_the_open_note_replaces_its_preview_tab() {
    let mut f = TabsApp::new();
    f.open("Beta.md");
    std::fs::remove_file(f.vault().join("Beta.md")).unwrap();
    f.app.reload_on_focus();
    f.app.tabs_reconcile();
    assert_eq!(f.titles().len(), 1);
    assert_ne!(f.titles(), ["Beta"], "the deleted document has no tab");
}

#[test]
fn closing_the_active_tab_while_editing_without_changes_leaves_the_editor() {
    let mut f = three_tabs();
    f.app.tab_activate(1);
    f.key(KeyCode::Char('e'));
    assert_eq!(f.app.editor.mode, Mode::Edit);
    let close = f.rect_of(Target::TabClose(1));
    f.click(close.x + 1, close.y);
    assert_eq!(f.titles(), ["Alpha", "Gamma"]);
    assert_eq!(f.app.editor.mode, Mode::Normal);
    assert_eq!(f.active_title(), "Gamma");
    assert_eq!(f.app.state.dialog, DialogState::None);
}

#[test]
fn a_pane_too_short_has_no_room_for_the_bar() {
    let mut f = TabsApp::new();
    f.terminal = Terminal::new(TestBackend::new(130, 6)).unwrap();
    f.draw();
    assert!(f.app.state.tabs.hits.is_empty(), "too short for a bar");
    assert_eq!(f.app.state.tabs.bar, Rect::default());
}

#[test]
fn focus_lost_clears_the_hovered_tab() {
    let mut f = three_tabs();
    let (x, y) = f.tab_cell(0);
    f.mouse(MouseEventKind::Moved, x, y);
    assert_eq!(f.app.state.tabs.hover, Some(0));
    f.mouse(MouseEventKind::Moved, x, y + 10);
    assert_eq!(f.app.state.tabs.hover, None);
}

#[test]
fn renaming_a_document_keeps_its_tab() {
    let mut f = three_tabs();
    f.app.tab_toggle_pin(1);
    let row = (0..f.app.vault.sidebar_items.len()).find(|index| f.app.sidebar_row_path(*index).is_some_and(|(path, _)| path.ends_with("Beta.md"))).unwrap();
    f.app.vault.selected_sidebar_index = row;
    assert!(f.app.rename_note("Omega"));
    f.app.tabs_reconcile();
    f.draw();
    let mut titles = f.titles();
    titles.sort();
    assert_eq!(titles, ["Alpha", "Gamma", "Omega"], "no tab was lost or duplicated");
    assert!(f.app.state.tabs.tabs.iter().any(|tab| tab.pinned && tab.path.ends_with("Omega.md")), "the pin went with it");
}

#[test]
fn hovering_the_bar_clears_the_hover_of_the_pane_below() {
    let mut f = three_tabs();
    f.app.state.mouse_hover_item = Some(3);
    let (x, y) = f.tab_cell(0);
    f.mouse(MouseEventKind::Moved, x, y);
    assert_eq!(f.app.state.mouse_hover_item, None);
}

#[test]
fn with_tabs_off_the_menus_have_no_tab_items() {
    let off = TabsApp::build(130, false);
    for (menu, labels) in [(0, vec!["Close Tab"]), (2, vec!["Pin Tab"]), (3, vec!["Next Tab", "Previous Tab", "Reopen Closed Tab", "Open Tabs"])] {
        let rows: Vec<String> = off.app.menu_rows_at(menu, &[]).into_iter().map(|row| row.row.label).collect();
        for label in labels {
            assert!(!rows.iter().any(|row| row == label), "{label} hidden in {rows:?}");
        }
    }
}
