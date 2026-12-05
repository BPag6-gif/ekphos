//! The menu bar: what it draws, how the keyboard and the pointer drive it, and that its items do what their keys do.
use super::*;
use crate::app::{AppDependencies, MenuAction, MENUS};
use crate::config::Config;
use crate::core::docx::test_support::{docx, para};
use crate::ui::regions::Target;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

const ALPHA: &str = "# Alpha\n\nSome prose line here.\n\n- [ ] a task\n\n## Section\n\nBody under section\n";

struct Fixture {
    app: App,
    root: PathBuf,
    terminal: Terminal<TestBackend>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Fixture {
    fn new() -> Self {
        Self::sized(110, 32, true)
    }

    fn sized(width: u16, height: u16, menu_bar: bool) -> Self {
        let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ekphos-menubar-{}-{id}", std::process::id()));
        let vault = root.join("vault");
        std::fs::create_dir_all(vault.join("Docs")).unwrap();
        std::fs::write(vault.join("Alpha.md"), ALPHA).unwrap();
        std::fs::write(vault.join("Beta.md"), "# Beta\n\nBeta body").unwrap();
        std::fs::write(vault.join("Docs/Inner.md"), "# Inner\n").unwrap();
        std::fs::write(vault.join("Report.docx"), docx(&para("Revenue grew."))).unwrap();
        let mut config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, ..Default::default() };
        config.ui.menu_bar = menu_bar;
        let dependencies = AppDependencies::headless(root.join("config"), root.join("cache"));
        let mut app = App::new_injected(config, vault.clone(), None, dependencies);
        app.state.show_welcome = false;
        app.state.show_changelog = false;
        app.state.dialog = DialogState::None;
        assert!(app.select_note_by_path(&vault.join("Alpha.md")));
        let mut fixture = Self { app, root, terminal: Terminal::new(TestBackend::new(width, height)).unwrap() };
        fixture.draw();
        fixture
    }

    fn draw(&mut self) {
        let app = &mut self.app;
        self.terminal.draw(|frame| crate::ui::render(frame, app)).unwrap();
    }

    fn row_text(&self, y: u16) -> String {
        let buffer = self.terminal.backend().buffer();
        (0..buffer.area.width).map(|x| buffer[(x, y)].symbol().to_string()).collect()
    }

    fn screen(&self) -> String {
        (0..self.terminal.backend().buffer().area.height).map(|y| self.row_text(y)).collect::<Vec<_>>().join("\n")
    }

    /// Press `code`; returns whether the app asked to quit.
    fn press(&mut self, code: KeyCode, modifiers: KeyModifiers) -> bool {
        let quit = handle_key_event(&mut self.app, crossterm::event::KeyEvent::new(code, modifiers)).unwrap();
        self.draw();
        quit
    }

    fn key(&mut self, code: KeyCode) {
        self.press(code, KeyModifiers::NONE);
    }

    fn mouse(&mut self, kind: MouseEventKind, column: u16, row: u16) {
        self.app.state.pointer.remember_cell(column, row);
        handle_mouse_event(&mut self.app, crossterm::event::MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
        self.draw();
    }

    fn click(&mut self, column: u16, row: u16) {
        self.mouse(MouseEventKind::Down(MouseButton::Left), column, row);
        self.mouse(MouseEventKind::Up(MouseButton::Left), column, row);
    }

    fn hover(&mut self, column: u16, row: u16) {
        self.mouse(MouseEventKind::Moved, column, row);
    }

    fn title(&self, menu: usize) -> Rect {
        self.app.state.menu_bar.title_rects[menu]
    }

    fn open_menu(&self) -> Option<usize> {
        self.app.state.menu_bar.open.as_ref().map(|open| open.menu)
    }

    fn levels(&self) -> usize {
        self.app.state.menu_bar.open.as_ref().map_or(0, |open| open.levels.len())
    }

    /// The labels of the rows of the deepest open level.
    fn rows(&self) -> Vec<(String, bool)> {
        self.app.open_menu_rows().into_iter().map(|row| (row.row.label, row.row.enabled)).collect()
    }

    fn selected_label(&self) -> Option<String> {
        let open = self.app.state.menu_bar.open.as_ref()?;
        let selected = open.levels.last()?.selected?;
        self.app.open_menu_rows().get(selected).map(|row| row.row.label.clone())
    }

    /// The rect of the row labelled `label` in level `level`.
    fn row_rect(&self, level: usize, label: &str) -> Rect {
        let open = self.app.state.menu_bar.open.as_ref().expect("a menu is open");
        let path: Vec<usize> = open.levels[..level].iter().filter_map(|level| level.selected).collect();
        let index = self.app.menu_rows_at(open.menu, &path).iter().position(|row| row.row.label == label).unwrap_or_else(|| panic!("no row {label:?}"));
        open.levels[level].rects.iter().find(|(row, _)| *row == index).map(|(_, rect)| *rect).unwrap_or_else(|| panic!("row {label:?} is not on screen"))
    }

    fn open(&mut self, menu: usize) {
        let letter = MENUS[menu].mnemonic;
        self.press(KeyCode::Char(letter), KeyModifiers::ALT);
        assert_eq!(self.open_menu(), Some(menu));
    }

    /// Open `menu` and choose the item with mnemonic `letter`.
    fn choose(&mut self, menu: usize, letter: char) {
        self.open(menu);
        self.key(KeyCode::Char(letter));
    }
}

#[test]
fn the_bar_draws_every_title_in_the_top_row_and_the_panes_start_below_it() {
    let fixture = Fixture::new();
    let top = fixture.row_text(0);
    let mut from = 0;
    for definition in MENUS {
        let at = top[from..].find(definition.title).unwrap_or_else(|| panic!("{} missing from {top:?}", definition.title));
        from += at + definition.title.len();
    }
    assert_eq!(fixture.app.state.sidebar_area.y, 1, "the file tree starts under the bar");
    assert_eq!(fixture.app.state.outline_area.y, 1);
    assert!(fixture.app.state.content_area.y >= 1);
    assert_eq!(fixture.terminal.backend().buffer()[(1, 0)].modifier.contains(ratatui::style::Modifier::UNDERLINED), true, "the mnemonic of File is underlined");
}

#[test]
fn f10_opens_file_with_its_first_item_highlighted() {
    let mut fixture = Fixture::new();
    fixture.key(KeyCode::F(10));
    assert_eq!(fixture.open_menu(), Some(0));
    assert_eq!(fixture.selected_label().as_deref(), Some("New Note"));
    assert!(fixture.screen().contains("New Folder"), "the dropdown is drawn:\n{}", fixture.screen());
    fixture.key(KeyCode::F(10));
    assert_eq!(fixture.open_menu(), None, "F10 again closes it");
}

#[test]
fn left_and_right_move_between_menus_and_wrap() {
    let mut fixture = Fixture::new();
    fixture.key(KeyCode::F(10));
    fixture.key(KeyCode::Left);
    assert_eq!(fixture.open_menu(), Some(MENUS.len() - 1), "Left from File wraps to Help");
    fixture.key(KeyCode::Right);
    assert_eq!(fixture.open_menu(), Some(0), "Right from Help wraps to File");
    fixture.key(KeyCode::Right);
    assert_eq!(fixture.open_menu(), Some(1));
    fixture.key(KeyCode::Tab);
    assert_eq!(fixture.open_menu(), Some(2));
}

#[test]
fn up_and_down_skip_separators_and_disabled_items_and_wrap() {
    let mut fixture = Fixture::new();
    fixture.key(KeyCode::F(10));
    let rows = fixture.rows();
    let disabled: Vec<&str> = rows.iter().filter(|(label, enabled)| !enabled && !label.is_empty()).map(|(label, _)| label.as_str()).collect();
    assert!(disabled.contains(&"Save") && disabled.contains(&"Paste"), "viewing a note: Save and Paste are off: {disabled:?}");
    let first = fixture.selected_label().unwrap();
    let mut visited = vec![first.clone()];
    loop {
        fixture.key(KeyCode::Down);
        visited.push(fixture.selected_label().unwrap());
        assert!(visited.len() <= rows.len() + 1, "Down never comes back round: {visited:?}");
        if visited.last() == Some(&first) {
            break;
        }
    }
    for label in &visited {
        assert!(!label.is_empty() && !disabled.contains(&label.as_str()), "landed on {label:?}: {visited:?}");
    }
    assert!(visited.contains(&"Quit".to_string()), "{visited:?}");
    fixture.key(KeyCode::Up);
    assert_eq!(fixture.selected_label().as_deref(), Some("Quit"), "Up from the first item wraps to the last");
    fixture.key(KeyCode::Up);
    assert_eq!(fixture.selected_label().as_deref(), Some("Settings…"), "the separator above Quit is skipped");
    fixture.key(KeyCode::Home);
    assert_eq!(fixture.selected_label().as_deref(), Some("New Note"));
    fixture.key(KeyCode::End);
    assert_eq!(fixture.selected_label().as_deref(), Some("Quit"));
}

#[test]
fn enter_runs_the_same_command_as_the_key() {
    // New note: the menu item and the `n` key open the same dialog.
    let mut by_key = Fixture::new();
    by_key.key(KeyCode::Char('n'));
    let expected = by_key.app.state.dialog;
    assert_eq!(expected, DialogState::CreateDocument(crate::vault::VaultFileKind::Markdown));
    let mut by_menu = Fixture::new();
    by_menu.key(KeyCode::F(10));
    by_menu.key(KeyCode::Enter);
    assert_eq!(by_menu.app.state.dialog, expected);
    assert_eq!(by_menu.open_menu(), None, "choosing an item closes the menu");

    // Toggle the sidebar.
    let mut fixture = Fixture::new();
    let shown = !fixture.app.state.sidebar_collapsed;
    fixture.choose(2, 's');
    assert_eq!(!fixture.app.state.sidebar_collapsed, !shown);
    fixture.choose(2, 's');
    assert_eq!(!fixture.app.state.sidebar_collapsed, shown);

    // Mode switch: View -> Edit -> View.
    let mut fixture = Fixture::new();
    fixture.choose(2, 'e');
    assert_eq!(fixture.app.editor.mode, Mode::Edit);
    fixture.open(2);
    assert!(fixture.app.open_menu_rows().iter().any(|row| row.row.label == "Edit" && row.row.checked == Some(true)), "Edit is the ticked mode");
    fixture.key(KeyCode::Char('v'));
    assert_eq!(fixture.app.editor.mode, Mode::Normal);

    // Help.
    let mut fixture = Fixture::new();
    fixture.choose(4, 'k');
    assert_eq!(fixture.app.state.dialog, DialogState::Help);
    fixture.key(KeyCode::Esc);
    fixture.choose(4, 'a');
    assert_eq!(fixture.app.state.dialog, DialogState::About);

    // Quit.
    let mut fixture = Fixture::new();
    fixture.open(0);
    assert!(fixture.press(KeyCode::Char('q'), KeyModifiers::NONE), "Quit asks the loop to end");
}

#[test]
fn a_menu_row_reads_its_shortcut_from_the_live_keymap() {
    let mut fixture = Fixture::new();
    let hint = |fixture: &Fixture, label: &str| fixture.app.menu_rows_at(2, &[]).into_iter().find(|row| row.row.label == label).and_then(|row| row.row.hint);
    assert_eq!(hint(&fixture, "Sidebar").as_deref(), Some("Ctrl+b"));
    let rebound = crate::keybindings::KeybindingsConfig([("toggle_sidebar".to_string(), vec!["ctrl+j".to_string()])].into_iter().collect());
    fixture.app.state.keymap = crate::keybindings::Keymap::from_config(&rebound).unwrap();
    assert_eq!(hint(&fixture, "Sidebar").as_deref(), Some("Ctrl+j"), "rebinding updates the menu");
    fixture.open(2);
    assert!(fixture.screen().contains("Ctrl+j"), "and the drawn dropdown:\n{}", fixture.screen());
    let unbound = crate::keybindings::KeybindingsConfig([("toggle_sidebar".to_string(), Vec::new())].into_iter().collect());
    fixture.app.state.keymap = crate::keybindings::Keymap::from_config(&unbound).unwrap();
    assert_eq!(hint(&fixture, "Sidebar"), None, "an unbound command shows no hint");
}

#[test]
fn f10_follows_a_rebinding() {
    let mut fixture = Fixture::new();
    let rebound = crate::keybindings::KeybindingsConfig([("open_menu_bar".to_string(), vec!["f9".to_string()])].into_iter().collect());
    fixture.app.state.keymap = crate::keybindings::Keymap::from_config(&rebound).unwrap();
    fixture.key(KeyCode::F(10));
    assert_eq!(fixture.open_menu(), None);
    fixture.key(KeyCode::F(9));
    assert_eq!(fixture.open_menu(), Some(0));
}

#[test]
fn save_is_disabled_for_a_word_document_and_in_the_note_view_but_works_in_the_editor() {
    let mut fixture = Fixture::new();
    let vault = fixture.root.join("vault");
    assert!(fixture.app.select_note_by_path(&vault.join("Report.docx")));
    fixture.draw();
    fixture.open(0);
    assert!(fixture.rows().contains(&("Save".to_string(), false)), "{:?}", fixture.rows());
    fixture.key(KeyCode::Char('s'));
    assert_eq!(fixture.open_menu(), Some(0), "a disabled item's mnemonic does nothing");
    fixture.key(KeyCode::Esc);
    // A Markdown note being edited can be saved.
    assert!(fixture.app.select_note_by_path(&vault.join("Alpha.md")));
    fixture.choose(2, 'e');
    assert_eq!(fixture.app.editor.mode, Mode::Edit);
    fixture.open(0);
    assert!(fixture.rows().contains(&("Save".to_string(), true)), "{:?}", fixture.rows());
    fixture.key(KeyCode::Char('s'));
    assert_eq!(fixture.open_menu(), None);
    assert!(fixture.app.state.toast.as_ref().is_some_and(|toast| toast.message == "Saved"));
}

#[test]
fn editing_items_are_off_until_there_is_something_to_edit() {
    let mut fixture = Fixture::new();
    fixture.open(1);
    let state = |fixture: &Fixture, label: &str| fixture.rows().into_iter().find(|(name, _)| name == label).map(|(_, enabled)| enabled).unwrap();
    for label in ["Cut", "Paste", "Select All", "Highlight", "Comment…", "Remove Highlight"] {
        assert!(!state(&fixture, label), "{label} is off in the note view");
    }
    assert!(state(&fixture, "Find in Note…") && state(&fixture, "Search Notes…"));
    fixture.key(KeyCode::Esc);
    fixture.choose(2, 'e');
    fixture.open(1);
    assert!(state(&fixture, "Select All"), "editing: Select All is on");
    assert!(!state(&fixture, "Cut"), "but Cut needs a selection");
}

#[test]
fn the_mouse_opens_switches_hovers_chooses_and_closes() {
    let mut fixture = Fixture::new();
    let edit = fixture.title(1);
    fixture.click(edit.x + 1, edit.y);
    assert_eq!(fixture.open_menu(), Some(1), "a click on a title opens it");
    let view = fixture.title(2);
    fixture.hover(view.x + 1, view.y);
    assert_eq!(fixture.open_menu(), Some(2), "hovering another title switches to it");
    let outline_row = fixture.row_rect(0, "Outline");
    fixture.hover(outline_row.x + 2, outline_row.y);
    assert_eq!(fixture.selected_label().as_deref(), Some("Outline"), "hovering an item highlights it");
    let collapsed = fixture.app.state.outline_collapsed;
    fixture.click(outline_row.x + 2, outline_row.y);
    assert_eq!(fixture.open_menu(), None, "a click on an item runs it and closes the menu");
    assert_ne!(fixture.app.state.outline_collapsed, collapsed);
    // Click the title again to close.
    fixture.click(view.x + 1, view.y);
    assert_eq!(fixture.open_menu(), Some(2));
    fixture.click(view.x + 1, view.y);
    assert_eq!(fixture.open_menu(), None, "a second click on the same title closes it");
    // A click outside closes the menu and does not reach what is underneath.
    fixture.click(view.x + 1, view.y);
    let selected = fixture.app.vault.selected_sidebar_index;
    let target = fixture.app.state.regions.iter().find_map(|(rect, target)| matches!(target, Target::SidebarItem(index) if *index != selected).then_some(rect)).unwrap();
    fixture.click(target.x + 2, target.y);
    assert_eq!(fixture.open_menu(), None, "a click outside closes");
    assert_eq!(fixture.app.vault.selected_sidebar_index, selected, "and is not also a click on the row beneath");
    // Clicking a disabled item keeps the menu open.
    fixture.click(edit.x + 1, edit.y);
    let paste = fixture.row_rect(0, "Paste");
    fixture.click(paste.x + 2, paste.y);
    assert_eq!(fixture.open_menu(), Some(1));
    fixture.click(0, 0);
    // The titles use the hand pointer.
    assert_eq!(crate::ui::regions::pointer_shape_at(&fixture.app, fixture.title(0).x, 0), crate::pointer::PointerShape::Pointer);
}

#[test]
fn a_submenu_opens_with_right_and_with_the_pointer() {
    let mut fixture = Fixture::new();
    fixture.open(2);
    while fixture.selected_label().as_deref() != Some("Theme") {
        fixture.key(KeyCode::Down);
    }
    fixture.key(KeyCode::Right);
    assert_eq!(fixture.levels(), 2, "Right on a submenu row opens it");
    let current = fixture.app.state.config.theme.clone();
    assert!(fixture.app.open_menu_rows().iter().any(|row| row.row.label == current && row.row.checked == Some(true)), "the current theme is ticked");
    fixture.key(KeyCode::Left);
    assert_eq!(fixture.levels(), 1, "Left closes the submenu, not the menu");
    assert_eq!(fixture.open_menu(), Some(2));
    // The same by hover.
    fixture.key(KeyCode::Home);
    let theme = fixture.row_rect(0, "Theme");
    fixture.hover(theme.x + 2, theme.y);
    assert_eq!(fixture.levels(), 2, "hovering a submenu row opens it");
    let options = fixture.row_rect(0, "Options");
    fixture.hover(options.x + 2, options.y);
    assert_eq!(fixture.levels(), 2, "and moving to another submenu row swaps it");
    assert!(fixture.rows().iter().any(|(label, _)| label == "Big headings"));
    let plain = fixture.row_rect(0, "Word Wrap");
    fixture.hover(plain.x + 2, plain.y);
    assert_eq!(fixture.levels(), 1, "hovering a plain row closes the submenu");
    // Choosing from a submenu: the second theme.
    fixture.hover(theme.x + 2, theme.y);
    let names = crate::app::theme_names(&fixture.app.dependencies.config_dir);
    let other = names.iter().find(|name| **name != current).unwrap().clone();
    let rect = fixture.row_rect(1, &other);
    fixture.click(rect.x + 2, rect.y);
    assert_eq!(fixture.open_menu(), None);
    assert_eq!(fixture.app.state.config.theme, other);
}

#[test]
fn a_mnemonic_chooses_inside_a_submenu() {
    let mut fixture = Fixture::new();
    fixture.open(2);
    fixture.key(KeyCode::Char('m'));
    assert_eq!(fixture.levels(), 2, "the mnemonic of a submenu row opens it");
    fixture.key(KeyCode::Char('v'));
    assert_eq!(fixture.app.state.config.editor.mode, EditingMode::Vim);
    assert_eq!(fixture.open_menu(), None);
}

#[test]
fn closing_a_menu_leaves_pane_focus_alone() {
    for focus in [Focus::Sidebar, Focus::Content, Focus::Outline] {
        let mut fixture = Fixture::new();
        fixture.app.state.focus = focus;
        fixture.key(KeyCode::F(10));
        fixture.key(KeyCode::Down);
        fixture.key(KeyCode::Right);
        fixture.key(KeyCode::Esc);
        assert_eq!(fixture.open_menu(), None);
        assert_eq!(fixture.app.state.focus, focus, "Esc restores focus");
        fixture.open(2);
        fixture.click(0, fixture.terminal.backend().buffer().area.height - 1);
        assert_eq!(fixture.app.state.focus, focus, "a click outside restores focus");
    }
    let mut fixture = Fixture::new();
    fixture.app.state.focus = Focus::Content;
    let selected = fixture.app.document.content_cursor;
    fixture.key(KeyCode::F(10));
    fixture.key(KeyCode::Char('j'));
    assert_eq!(fixture.app.document.content_cursor, selected, "keys go to the menu, not to the pane beneath");
}

#[test]
fn menu_bar_false_hides_the_bar_and_restores_the_old_layout() {
    let mut off = Fixture::sized(110, 32, false);
    let on = Fixture::new();
    assert!(!off.row_text(0).contains("File"), "{:?}", off.row_text(0));
    assert_eq!(off.app.state.sidebar_area.y, 0);
    assert_eq!(on.app.state.sidebar_area.y, 1);
    assert_eq!(off.app.state.sidebar_area.height, on.app.state.sidebar_area.height + 1);
    assert_eq!(off.app.state.content_area.y + 1, on.app.state.content_area.y);
    off.key(KeyCode::F(10));
    assert_eq!(off.open_menu(), None, "no bar, no menu");
    off.press(KeyCode::Char('f'), KeyModifiers::ALT);
    assert_eq!(off.open_menu(), None);
    off.click(1, 0);
    assert_eq!(off.open_menu(), None);
}

#[test]
fn zen_mode_hides_the_bar() {
    let mut fixture = Fixture::new();
    fixture.app.toggle_zen_mode();
    fixture.draw();
    assert!(!fixture.row_text(0).contains("File"));
    fixture.key(KeyCode::F(10));
    assert_eq!(fixture.open_menu(), None);
    fixture.app.toggle_zen_mode();
    fixture.draw();
    assert!(fixture.row_text(0).contains("File"));
}

#[test]
fn clicks_still_land_on_the_right_row_with_the_bar_shown() {
    let mut fixture = Fixture::new();
    // Sidebar: the row drawn at a screen row is the row that click selects.
    let beta = (0..fixture.app.vault.sidebar_items.len()).find(|index| fixture.app.sidebar_row_path(*index).is_some_and(|(path, _)| path.ends_with("Beta.md"))).unwrap();
    let rect = fixture.app.state.regions.area_of(&Target::SidebarItem(beta)).unwrap();
    assert!(fixture.row_text(rect.y).contains("Beta"), "the row region sits on the line that shows Beta: {:?}", fixture.row_text(rect.y));
    fixture.click(rect.x + 3, rect.y);
    assert_eq!(fixture.app.vault.selected_sidebar_index, beta);
    // Outline: back on Alpha, the second heading row.
    let alpha = (0..fixture.app.vault.sidebar_items.len()).find(|index| fixture.app.sidebar_row_path(*index).is_some_and(|(path, _)| path.ends_with("Alpha.md"))).unwrap();
    let rect = fixture.app.state.regions.area_of(&Target::SidebarItem(alpha)).unwrap();
    fixture.click(rect.x + 3, rect.y);
    let heading = fixture.app.state.regions.area_of(&Target::OutlineItem(1)).unwrap();
    assert!(fixture.row_text(heading.y).contains("Section"), "{:?}", fixture.row_text(heading.y));
    fixture.click(heading.x + 3, heading.y);
    assert_eq!(fixture.app.document.outline_state.selected(), Some(1));
    // Content: a click on the prose line puts the cursor on it.
    let (index, item) = fixture.app.state.content_item_rects.iter().copied().find(|(_, rect)| fixture.row_text(rect.y).contains("Some prose line here.")).expect("the prose line is drawn");
    fixture.click(item.x + 3, item.y);
    assert_eq!(fixture.app.document.content_cursor, index);
    assert_eq!(fixture.app.state.focus, Focus::Content);
}

#[test]
fn a_dropdown_is_pulled_back_inside_the_screen() {
    // Narrow: the last title's menu would run off the right edge.
    let mut fixture = Fixture::sized(40, 30, true);
    fixture.open(4);
    let area = fixture.app.state.menu_bar.open.as_ref().unwrap().levels[0].area;
    assert!(area.right() <= 40 && area.x > 0, "Help is shifted left to fit: {area:?}");
    assert!(area.width >= "Keyboard Shortcuts".len() as u16);
    assert!(fixture.screen().contains("Keyboard Shortcuts"));
    // A submenu with no room on the right opens on the left.
    fixture.key(KeyCode::Esc);
    fixture.open(2);
    while fixture.selected_label().as_deref() != Some("Theme") {
        fixture.key(KeyCode::Down);
    }
    fixture.key(KeyCode::Right);
    let open = fixture.app.state.menu_bar.open.as_ref().unwrap();
    assert!(open.levels[1].area.right() <= 40, "{:?}", open.levels[1].area);
}

#[test]
fn a_dropdown_taller_than_the_screen_scrolls() {
    let mut fixture = Fixture::sized(60, 9, true);
    fixture.open(0);
    let area = fixture.app.state.menu_bar.open.as_ref().unwrap().levels[0].area;
    assert!(area.bottom() <= 9, "{area:?}");
    assert!(fixture.screen().contains('▼'), "more rows below are signalled:\n{}", fixture.screen());
    fixture.key(KeyCode::End);
    assert_eq!(fixture.selected_label().as_deref(), Some("Quit"));
    let open = fixture.app.state.menu_bar.open.as_ref().unwrap();
    assert!(open.levels[0].scroll > 0, "the popup scrolled to keep Quit visible");
    assert!(fixture.screen().contains("Quit") && fixture.screen().contains('▲'), "{}", fixture.screen());
    // The wheel scrolls too.
    fixture.key(KeyCode::Home);
    let area = fixture.app.state.menu_bar.open.as_ref().unwrap().levels[0].area;
    fixture.mouse(MouseEventKind::ScrollDown, area.x + 2, area.y + 2);
    assert!(fixture.app.state.menu_bar.open.as_ref().unwrap().levels[0].scroll > 0);
    // Choosing a scrolled row by pointer picks the row drawn there.
    fixture.hover(area.x + 2, area.y + 1);
    let label = fixture.selected_label().unwrap();
    assert!(fixture.screen().contains(&label));
}

#[test]
fn alt_letters_and_option_composed_letters_open_menus() {
    let mut fixture = Fixture::new();
    fixture.press(KeyCode::Char('e'), KeyModifiers::ALT);
    assert_eq!(fixture.open_menu(), Some(1));
    fixture.press(KeyCode::Char('g'), KeyModifiers::ALT);
    assert_eq!(fixture.open_menu(), Some(3), "Alt+letter jumps between open menus");
    fixture.key(KeyCode::Esc);
    for (composed, menu) in [('ƒ', 0), ('√', 2), ('©', 3), ('˙', 4)] {
        fixture.key(KeyCode::Char(composed));
        assert_eq!(fixture.open_menu(), Some(menu), "{composed:?}");
        fixture.key(KeyCode::Esc);
    }
    // While editing, composed characters are text, not menus.
    fixture.choose(2, 'e');
    fixture.key(KeyCode::Char('©'));
    assert_eq!(fixture.open_menu(), None);
    assert!(fixture.app.editor.text().contains('©'));
}

#[test]
fn a_menu_is_not_opened_over_a_dialog_or_a_text_field() {
    let mut fixture = Fixture::new();
    fixture.app.state.dialog = DialogState::CreateFolder;
    fixture.key(KeyCode::F(10));
    assert_eq!(fixture.open_menu(), None);
    fixture.app.state.dialog = DialogState::None;
    fixture.key(KeyCode::Char('/'));
    assert!(fixture.app.search.search_active);
    fixture.key(KeyCode::F(10));
    assert_eq!(fixture.open_menu(), None, "typing in a field keeps F10 out of the menu");
}

#[test]
fn view_and_go_items_reflect_state() {
    let mut fixture = Fixture::new();
    let tick = |fixture: &Fixture, label: &str| fixture.app.menu_rows_at(2, &[]).into_iter().find(|row| row.row.label == label).and_then(|row| row.row.checked);
    assert_eq!(tick(&fixture, "View"), Some(true));
    assert_eq!(tick(&fixture, "Edit"), Some(false));
    assert_eq!(tick(&fixture, "Sidebar"), Some(true));
    fixture.app.toggle_sidebar_collapsed();
    assert_eq!(tick(&fixture, "Sidebar"), Some(false));
    // Go: Next/Previous Note walk the notes.
    let first = fixture.app.vault.selected_sidebar_index;
    fixture.choose(3, 'n');
    assert_ne!(fixture.app.vault.selected_sidebar_index, first);
    assert!(matches!(fixture.app.vault.sidebar_items[fixture.app.vault.selected_sidebar_index].kind, SidebarItemKind::Note { .. }));
    fixture.choose(3, 'p');
    assert_eq!(fixture.app.vault.selected_sidebar_index, first);
    // Back is off until there is history.
    fixture.open(3);
    assert!(fixture.rows().contains(&("Back".to_string(), false)), "{:?}", fixture.rows());
}

#[test]
fn highlight_items_work_on_a_selection() {
    let mut fixture = Fixture::new();
    fixture.choose(2, 'e');
    fixture.app.editor.select_all();
    fixture.open(1);
    assert!(fixture.rows().contains(&("Highlight".to_string(), true)), "{:?}", fixture.rows());
    fixture.key(KeyCode::Char('h'));
    assert!(fixture.app.editor.text().contains("=="), "{}", fixture.app.editor.text());
    fixture.open(1);
    assert!(fixture.rows().contains(&("Remove Highlight".to_string(), false)) || fixture.rows().contains(&("Remove Highlight".to_string(), true)));
}

#[test]
fn a_menu_action_is_a_command_or_a_dedicated_action() {
    // Every row of every menu resolves, and a row never has both an action and a submenu.
    let fixture = Fixture::new();
    for menu in 0..MENUS.len() {
        for row in fixture.app.menu_rows_at(menu, &[]) {
            assert!(row.row.kind == crate::ui::dropdown::RowKind::Separator || row.action.is_some() != row.submenu.is_some(), "{}", row.row.label);
            if let Some(mnemonic) = row.mnemonic {
                assert!(row.row.label.to_lowercase().contains(mnemonic), "{:?} has no letter {mnemonic}", row.row.label);
            }
        }
        // Mnemonics are unique inside one menu.
        let letters: Vec<char> = fixture.app.menu_rows_at(menu, &[]).iter().filter_map(|row| row.mnemonic).map(|letter| letter.to_ascii_lowercase()).collect();
        let mut sorted = letters.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), letters.len(), "duplicate mnemonic in {}: {letters:?}", MENUS[menu].title);
    }
    let _ = MenuAction::About;
}

#[test]
fn clicking_quit_with_the_mouse_ends_the_loop() {
    let mut fixture = Fixture::new();
    fixture.open(0);
    let quit = fixture.row_rect(0, "Quit");
    fixture.click(quit.x + 2, quit.y);
    assert!(fixture.app.state.menu_bar.quit_requested);
}

#[test]
fn the_ui_config_section_defaults_on_and_round_trips() {
    let config: Config = toml::from_str("[ui]\nmenu_bar = false\n").unwrap();
    assert!(!config.ui.menu_bar);
    let config: Config = toml::from_str("").unwrap();
    assert!(config.ui.menu_bar, "the bar is on by default");
    assert!(!toml::to_string(&config).unwrap().contains("[ui]"), "the default is not written out");
}
