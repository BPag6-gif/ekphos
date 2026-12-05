//! Mouse and keys for the file tree toolbar row and its directory drop-down.
use super::*;
use crate::app::ToolbarAction;

/// Mouse over the toolbar row or its drop-down. Hover follows `Moved`; buttons act on a left button *release*
/// (`Up`), and the matching press is swallowed so the sidebar row underneath never also reacts. While the drop-down
/// is open it owns every click: a row swaps the root, the trigger or anywhere outside closes it. Returns true when
/// the event was consumed.
pub(super) fn handle_toolbar_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) -> bool {
    if !app.toolbar_active() {
        app.state.toolbar.hovered = None;
        if app.state.toolbar.dropdown_open {
            app.close_dir_dropdown();
        }
        return false;
    }
    let (column, row) = (mouse.column, mouse.row);
    let over = app.state.toolbar.action_at(column, row);
    let open = app.state.toolbar.dropdown_open;
    let row_under = app.state.toolbar.dropdown_row_at(column, row);
    let in_dropdown = app.state.toolbar.dropdown_contains(column, row);
    match mouse.kind {
        MouseEventKind::Moved => {
            app.state.toolbar.hovered = if in_dropdown { None } else { over };
            if let Some(index) = row_under {
                app.state.toolbar.dropdown_selected = index;
            }
            in_dropdown
        }
        MouseEventKind::Down(MouseButton::Left) => {
            if open {
                return true;
            }
            if over.is_some() {
                app.state.focus = Focus::Sidebar;
                return true;
            }
            false
        }
        MouseEventKind::Down(_) if open => {
            app.close_dir_dropdown();
            true
        }
        MouseEventKind::Up(MouseButton::Left) => {
            if open {
                if let Some(index) = row_under {
                    app.dir_dropdown_activate(index);
                } else if over == Some(ToolbarAction::DirectorySwitcher) || !in_dropdown {
                    app.close_dir_dropdown();
                }
                return true;
            }
            match over {
                Some(action) => {
                    app.run_toolbar_action(action);
                    true
                }
                None => false,
            }
        }
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp if open => {
            app.dir_dropdown_move(if matches!(mouse.kind, MouseEventKind::ScrollDown) { 1 } else { -1 });
            true
        }
        _ => false,
    }
}

/// Keys while the directory drop-down is open: Up/Down (or k/j) move, Enter swaps the root, Esc closes. Any other
/// key closes the drop-down and then runs as usual (returns false).
pub(super) fn handle_dir_dropdown_key(app: &mut App, key: crossterm::event::KeyEvent) -> bool {
    if !app.toolbar_active() {
        app.close_dir_dropdown();
        return false;
    }
    let plain = !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER);
    match key.code {
        KeyCode::Esc => app.close_dir_dropdown(),
        KeyCode::Up => app.dir_dropdown_move(-1),
        KeyCode::Down => app.dir_dropdown_move(1),
        KeyCode::Char('k') if plain => app.dir_dropdown_move(-1),
        KeyCode::Char('j') if plain => app.dir_dropdown_move(1),
        KeyCode::Enter => app.dir_dropdown_activate(app.state.toolbar.dropdown_selected),
        _ => {
            app.close_dir_dropdown();
            return false;
        }
    }
    app.state.keymap.reset_pending();
    true
}

/// Keys while the keyboard is on the toolbar row: Left/Right (h/l) move between items, Enter/Space activate the
/// item like a click, Down (j) goes back to the first list item, Esc back to the list. Up (k) does nothing. Any
/// other key runs as usual (Tab then moves to the next pane, which clears the toolbar focus). Returns true when
/// the key was consumed.
pub(super) fn handle_toolbar_key(app: &mut App, key: crossterm::event::KeyEvent) -> bool {
    if app.state.focus != Focus::Sidebar {
        app.leave_toolbar_focus();
        return false;
    }
    if !app.toolbar_active() {
        return false;
    }
    let Some(focused) = app.state.toolbar.keyboard_focus else { return false };
    if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) {
        return false;
    }
    match key.code {
        KeyCode::Left | KeyCode::Char('h') => app.toolbar_focus_move(-1),
        KeyCode::Right | KeyCode::Char('l') => app.toolbar_focus_move(1),
        KeyCode::Up | KeyCode::Char('k') => {}
        KeyCode::Down | KeyCode::Char('j') => {
            if !app.vault.sidebar_items.is_empty() {
                app.leave_toolbar_focus();
            }
        }
        KeyCode::Esc => app.leave_toolbar_focus(),
        KeyCode::Enter | KeyCode::Char(' ') => app.run_toolbar_action(focused),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppDependencies, DialogState, DirEntryKind, SidebarItemKind};
    use crate::config::{Config, GeneralConfig};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

    struct Fixture {
        app: App,
        root: PathBuf,
        terminal: ratatui::Terminal<ratatui::backend::TestBackend>,
    }

    impl Fixture {
        fn new() -> Self {
            Self::with(false)
        }

        fn with(developer_mode: bool) -> Self {
            let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("ekphos-toolbar-{}-{id}", std::process::id()));
            let vault = root.join("vault");
            fs::create_dir_all(vault.join("Sub")).unwrap();
            fs::create_dir_all(root.join("other")).unwrap();
            fs::write(vault.join("Alpha.md"), "# Alpha\n\nAlpha body").unwrap();
            fs::write(vault.join("Beta.md"), "# Beta\n\nBeta body").unwrap();
            fs::write(vault.join("Sub").join("Inner.md"), "# Inner\n").unwrap();
            fs::write(root.join("other").join("Other.md"), "# Other\n").unwrap();
            let config = Config { general: GeneralConfig { welcome_shown: false, check_updates: false, developer_mode, ..Default::default() }, ..Default::default() };
            let dependencies = AppDependencies::headless(root.join("config"), root.join("cache"));
            let mut app = App::new_injected(config, vault, None, dependencies);
            app.state.show_welcome = false;
            app.state.show_changelog = false;
            app.state.dialog = DialogState::None;
            let terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
            let mut fixture = Self { app, root, terminal };
            fixture.draw();
            fixture
        }

        fn draw(&mut self) {
            self.terminal.draw(|frame| crate::ui::render(frame, &mut self.app)).unwrap();
        }

        fn mouse(&mut self, kind: MouseEventKind, column: u16, row: u16) {
            handle_mouse_event(&mut self.app, crossterm::event::MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
            self.draw();
        }

        fn click(&mut self, rect: Rect) {
            self.mouse(MouseEventKind::Down(MouseButton::Left), rect.x, rect.y);
            self.mouse(MouseEventKind::Up(MouseButton::Left), rect.x, rect.y);
        }

        fn key(&mut self, code: KeyCode) {
            handle_key_event(&mut self.app, crossterm::event::KeyEvent::new(code, KeyModifiers::NONE)).unwrap();
            self.draw();
        }

        fn rect(&self, action: ToolbarAction) -> Rect {
            self.app.state.toolbar.rect_of(action).unwrap_or_else(|| panic!("{action:?} was not drawn"))
        }

        fn entry_row(&self, name: &str) -> Rect {
            let toolbar = &self.app.state.toolbar;
            let (rect, _) = toolbar.dropdown_rows.iter().find(|(_, index)| toolbar.dropdown_entries[*index].name == name).unwrap_or_else(|| panic!("no drop-down row {name}: {:?}", toolbar.dropdown_entries));
            *rect
        }

        fn config_on_disk(&self) -> Config {
            Config::load_from_dir(&self.root.join("config"))
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn render_records_a_rect_for_every_item_on_one_row_under_the_title() {
        let fixture = Fixture::new();
        let area = fixture.app.state.sidebar_area;
        let toolbar = &fixture.app.state.toolbar;
        assert_eq!(toolbar.rects.iter().map(|(_, action)| *action).collect::<Vec<_>>(), [ToolbarAction::DirectorySwitcher, ToolbarAction::NewFile, ToolbarAction::NewFolder, ToolbarAction::ToggleSidebar]);
        assert!(toolbar.rects.iter().all(|(rect, _)| rect.y == area.y + 1 && rect.height == 1 && rect.x >= area.x && rect.right() <= area.right()));
        let [switcher, file, folder, collapse] = [ToolbarAction::DirectorySwitcher, ToolbarAction::NewFile, ToolbarAction::NewFolder, ToolbarAction::ToggleSidebar].map(|action| fixture.rect(action));
        assert!(switcher.width > 3 && switcher.right() <= file.x, "the switcher takes the free width on the left");
        assert_eq!((file.width, folder.width, collapse.width), (3, 3, 3), "fixed-width icon buttons");
        assert!(file.right() <= folder.x && folder.right() <= collapse.x);
        assert!(!toolbar.dropdown_open && !toolbar.sidebar_collapsed && toolbar.hovered.is_none());
        let buffer = fixture.terminal.backend().buffer();
        let row: String = (area.x..area.right()).map(|x| buffer[(x, area.y + 1)].symbol().to_string()).collect();
        assert!(row.contains("Files") && row.contains(crate::ui::icons::CARET_DOWN), "{row}");
    }

    /// Redraw the fixture on a `width` x 30 terminal.
    fn resize(fixture: &mut Fixture, width: u16) {
        fixture.terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 30)).unwrap();
        fixture.draw();
    }

    fn row_text(fixture: &Fixture, y: u16) -> String {
        let buffer = fixture.terminal.backend().buffer();
        let area = fixture.app.state.sidebar_area;
        (area.x..area.right()).map(|x| buffer[(x, y)].symbol().to_string()).collect()
    }

    #[test]
    fn the_switcher_reads_file_tree_in_bold_and_opens_the_dropdown_when_clicked() {
        let mut fixture = Fixture::new();
        resize(&mut fixture, 140);
        let area = fixture.app.state.sidebar_area;
        let row = row_text(&fixture, area.y + 1);
        assert!(row.contains(&format!("{} File Tree", crate::ui::icons::CARET_DOWN)), "{row}");
        assert!(!row.contains("vault"), "the directory name is not shown: {row}");
        let switcher = fixture.rect(ToolbarAction::DirectorySwitcher);
        let buffer = fixture.terminal.backend().buffer();
        let file = (switcher.x..switcher.right()).find(|x| buffer[(*x, switcher.y)].symbol() == "F").expect("an F");
        assert!(buffer[(file, switcher.y)].modifier.contains(ratatui::style::Modifier::BOLD), "title is bold");
        assert!(!fixture.app.state.toolbar.dropdown_open);
        fixture.click(switcher);
        assert!(fixture.app.state.toolbar.dropdown_open);
        assert_eq!(fixture.app.state.toolbar.dropdown_entries.first().map(|entry| entry.name.as_str()), Some("vault"), "the current root is still named in the drop-down");
        fixture.key(KeyCode::Esc);
        fixture.click(Rect::new(file, switcher.y, 1, 1));
        assert!(fixture.app.state.toolbar.dropdown_open, "clicking the label itself opens it");
    }

    #[test]
    fn the_switcher_label_shrinks_to_files_then_the_caret_alone() {
        use crate::ui::toolbar::switcher_label;
        assert_eq!((switcher_label(40), switcher_label(12), switcher_label(11)), ("File Tree", "File Tree", "Files"));
        assert_eq!((switcher_label(8), switcher_label(7), switcher_label(3), switcher_label(0)), ("Files", "", "", ""));
        let mut fixture = Fixture::new();
        for width in [80, 140] {
            resize(&mut fixture, width);
            let area = fixture.app.state.sidebar_area;
            assert!(fixture.rect(ToolbarAction::DirectorySwitcher).width >= 3);
            assert!(row_text(&fixture, area.y + 1).contains(crate::ui::icons::CARET_DOWN));
        }
    }

    #[test]
    fn the_sidebar_has_no_notes_title_and_a_full_width_divider_under_the_toolbar() {
        let mut fixture = Fixture::new();
        fixture.app.state.focus = Focus::Content;
        resize(&mut fixture, 140);
        let area = fixture.app.state.sidebar_area;
        assert!(!row_text(&fixture, area.y).contains("Notes"), "{}", row_text(&fixture, area.y));
        let divider_y = crate::ui::sidebar::sidebar_divider_row(area);
        assert_eq!(divider_y, fixture.rect(ToolbarAction::NewFile).y + 1);
        let buffer = fixture.terminal.backend().buffer();
        let theme = fixture.app.state.theme.clone();
        // Inside the panel's border (outlined style): the whole inner width is the line, in the unfocused border colour.
        for x in area.x + 1..area.right() - 1 {
            let cell = &buffer[(x, divider_y)];
            assert_eq!((cell.symbol(), cell.fg), ("─", theme.border), "x={x}");
        }
        // The list starts right under it.
        let first = fixture.app.state.regions.area_of(&crate::ui::regions::Target::SidebarItem(fixture.app.vault.sidebar_scroll)).expect("first list row registered");
        assert_eq!(first.y, divider_y + 1);
        assert!(!row_text(&fixture, first.y).contains('─'));
    }

    #[test]
    fn the_divider_takes_the_focus_accent_when_the_sidebar_is_focused() {
        let mut fixture = Fixture::new();
        fixture.app.state.focus = Focus::Sidebar;
        fixture.draw();
        let area = fixture.app.state.sidebar_area;
        let divider_y = crate::ui::sidebar::sidebar_divider_row(area);
        let buffer = fixture.terminal.backend().buffer();
        assert_eq!(buffer[(area.x + 3, divider_y)].fg, fixture.app.state.theme.primary);
        fixture.app.state.focus = Focus::Content;
        fixture.draw();
        assert_eq!(fixture.terminal.backend().buffer()[(area.x + 3, divider_y)].fg, fixture.app.state.theme.border);
    }

    #[test]
    fn context_menu_key_anchors_on_the_selected_row_below_the_divider() {
        let mut fixture = Fixture::new();
        fixture.app.state.focus = Focus::Sidebar;
        let area = fixture.app.state.sidebar_area;
        let (_, (_, y)) = fixture.app.context_target_for_focus().expect("sidebar target");
        let index = fixture.app.vault.selected_sidebar_index;
        assert_eq!(y, crate::ui::sidebar::sidebar_list_top(area) + (index - fixture.app.vault.sidebar_scroll) as u16);
    }

    #[test]
    fn developer_mode_adds_a_same_width_new_design_button_left_of_collapse() {
        let fixture = Fixture::with(true);
        let design = fixture.rect(ToolbarAction::NewDesign);
        let collapse = fixture.rect(ToolbarAction::ToggleSidebar);
        assert_eq!(design.width, collapse.width);
        assert_eq!(design.right(), collapse.x);
        assert!(fixture.rect(ToolbarAction::NewFolder).right() <= design.x);
    }

    #[test]
    fn moved_sets_the_hover_and_highlights_the_item_subtly() {
        let mut fixture = Fixture::new();
        let folder = fixture.rect(ToolbarAction::NewFolder);
        fixture.mouse(MouseEventKind::Moved, folder.x + 1, folder.y);
        assert_eq!(fixture.app.state.toolbar.hovered, Some(ToolbarAction::NewFolder));
        let selection = fixture.app.state.theme.selection;
        assert_eq!(fixture.terminal.backend().buffer()[(folder.x + 1, folder.y)].bg, selection);
        let file = fixture.rect(ToolbarAction::NewFile);
        assert_ne!(fixture.terminal.backend().buffer()[(file.x + 1, file.y)].bg, selection);
        fixture.mouse(MouseEventKind::Moved, file.x, file.y);
        assert_eq!(fixture.app.state.toolbar.hovered, Some(ToolbarAction::NewFile));
        let area = fixture.app.state.content_area;
        fixture.mouse(MouseEventKind::Moved, area.x + 2, area.y + 2);
        assert_eq!(fixture.app.state.toolbar.hovered, None);
    }

    #[test]
    fn toolbar_items_are_hand_cursor_regions() {
        let fixture = Fixture::new();
        for rect in fixture.app.state.toolbar.rects.iter().map(|(rect, _)| *rect) {
            assert_eq!(crate::ui::regions::pointer_shape_at(&fixture.app, rect.x, rect.y), crate::pointer::PointerShape::Pointer);
        }
    }

    #[test]
    fn up_on_new_file_and_new_folder_opens_their_dialogs_and_down_alone_does_nothing() {
        let mut fixture = Fixture::new();
        let file = fixture.rect(ToolbarAction::NewFile);
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), file.x, file.y);
        assert_eq!(fixture.app.state.dialog, DialogState::None, "buttons act on release");
        fixture.mouse(MouseEventKind::Up(MouseButton::Left), file.x, file.y);
        assert_eq!(fixture.app.state.dialog, DialogState::CreateDocument(crate::vault::VaultFileKind::Markdown));
        fixture.app.state.dialog = DialogState::None;
        let folder = fixture.rect(ToolbarAction::NewFolder);
        fixture.click(folder);
        assert_eq!(fixture.app.state.dialog, DialogState::CreateFolder);
    }

    #[test]
    fn new_design_button_opens_the_design_dialog() {
        let mut fixture = Fixture::with(true);
        let design = fixture.rect(ToolbarAction::NewDesign);
        fixture.click(design);
        assert_eq!(fixture.app.state.dialog, DialogState::CreateDocument(crate::vault::VaultFileKind::Design));
    }

    #[test]
    fn pressing_a_toolbar_button_does_not_activate_the_sidebar_row_beneath() {
        let mut fixture = Fixture::new();
        let selected = fixture.app.vault.selected_sidebar_index;
        let folders: Vec<bool> = fixture.app.vault.sidebar_items.iter().map(|item| matches!(&item.kind, SidebarItemKind::Folder(folder) if folder.expanded)).collect();
        let collapse = fixture.rect(ToolbarAction::ToggleSidebar);
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), collapse.x, collapse.y);
        assert_eq!(fixture.app.vault.selected_sidebar_index, selected);
        assert_eq!(fixture.app.state.focus, Focus::Sidebar);
        let after: Vec<bool> = fixture.app.vault.sidebar_items.iter().map(|item| matches!(&item.kind, SidebarItemKind::Folder(folder) if folder.expanded)).collect();
        assert_eq!(folders, after);
    }

    #[test]
    fn collapse_toggles_persists_and_the_rail_keeps_an_expand_button() {
        let mut fixture = Fixture::new();
        let collapse = fixture.rect(ToolbarAction::ToggleSidebar);
        fixture.click(collapse);
        assert!(fixture.app.state.sidebar_collapsed && fixture.app.state.toolbar.sidebar_collapsed);
        assert!(fixture.app.state.config.sidebar_collapsed, "mirrored into the config");
        assert!(fixture.config_on_disk().sidebar_collapsed, "and persisted");
        assert_eq!(fixture.app.state.sidebar_area, Rect::default(), "the list is gone");
        assert_eq!(fixture.app.state.toolbar.rects.len(), 1, "only the expand button remains");
        let expand = fixture.rect(ToolbarAction::ToggleSidebar);
        let buffer = fixture.terminal.backend().buffer();
        assert!(buffer[(expand.x + 1, expand.y)].symbol().contains(crate::ui::icons::SIDEBAR_EXPAND));
        assert_eq!(crate::ui::regions::pointer_shape_at(&fixture.app, expand.x, expand.y), crate::pointer::PointerShape::Pointer);
        assert_eq!(fixture.app.state.regions.hit(expand.x, expand.y), Some(&crate::ui::regions::Target::Toolbar(ToolbarAction::ToggleSidebar)));
        fixture.click(expand);
        assert!(!fixture.app.state.sidebar_collapsed && !fixture.app.state.toolbar.sidebar_collapsed);
        assert!(!fixture.config_on_disk().sidebar_collapsed);
        assert!(fixture.app.state.sidebar_area.width > 10, "the sidebar is back");
        assert!(fixture.app.state.toolbar.rect_of(ToolbarAction::NewFile).is_some());
    }

    #[test]
    fn the_expand_button_on_a_width_minimized_rail_restores_the_width() {
        let mut fixture = Fixture::new();
        fixture.app.state.config.general.sidebar_width_percent = 2;
        fixture.draw();
        assert!(fixture.app.is_sidebar_minimized() && !fixture.app.state.sidebar_collapsed);
        let expand = fixture.rect(ToolbarAction::ToggleSidebar);
        fixture.click(expand);
        assert!(!fixture.app.is_sidebar_minimized() && !fixture.app.state.sidebar_collapsed);
        assert!(fixture.app.state.toolbar.rect_of(ToolbarAction::NewFile).is_some());
    }

    #[test]
    fn list_rows_start_under_the_toolbar_and_clicks_still_select_the_right_row() {
        let mut fixture = Fixture::new();
        let area = fixture.app.state.sidebar_area;
        assert_eq!(crate::ui::sidebar::sidebar_list_top(area), fixture.rect(ToolbarAction::NewFile).y + 2, "toolbar row, divider row, then the list");
        let beta = fixture.app.vault.sidebar_items.iter().position(|item| matches!(item.kind, SidebarItemKind::Note { note_id } if fixture.app.vault.notes.iter().any(|note| note.id == note_id && note.title == "Beta"))).unwrap();
        let row = fixture.app.state.regions.area_of(&crate::ui::regions::Target::SidebarItem(beta)).expect("Beta row registered");
        assert_eq!(row.y, crate::ui::sidebar::sidebar_list_top(area) + (beta - fixture.app.vault.sidebar_scroll) as u16);
        let buffer = fixture.terminal.backend().buffer();
        let text: String = (row.x..row.right()).map(|x| buffer[(x, row.y)].symbol().to_string()).collect();
        assert!(text.contains("Beta"), "the registered row is the drawn row: {text:?}");
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), row.x + 3, row.y);
        assert_eq!(fixture.app.vault.selected_sidebar_index, beta);
        assert_eq!(fixture.app.current_note().map(|note| note.title.clone()).as_deref(), Some("Beta"));
        fixture.mouse(MouseEventKind::Down(MouseButton::Right), row.x + 3, row.y);
        assert!(matches!(fixture.app.state.context_menu.as_ref().map(|menu| &menu.target), Some(crate::app::ContextTarget::SidebarNote { index, .. }) if *index == beta));
    }

    #[test]
    fn dropdown_opens_anchored_under_the_trigger_and_lists_current_recents_and_subfolders() {
        let mut fixture = Fixture::new();
        let other = fixture.root.join("other");
        fixture.app.state.config.remember_dir(&other.to_string_lossy());
        fixture.app.state.config.remember_dir(&fixture.root.join("gone").to_string_lossy());
        let switcher = fixture.rect(ToolbarAction::DirectorySwitcher);
        fixture.click(switcher);
        let toolbar = &fixture.app.state.toolbar;
        assert!(toolbar.dropdown_open);
        assert_eq!((toolbar.dropdown_area.x, toolbar.dropdown_area.y), (switcher.x, switcher.y + 1));
        let entries: Vec<(DirEntryKind, &str)> = toolbar.dropdown_entries.iter().map(|entry| (entry.kind, entry.name.as_str())).collect();
        assert_eq!(entries, [(DirEntryKind::Current, "vault"), (DirEntryKind::Recent, "other"), (DirEntryKind::Separator, ""), (DirEntryKind::Subfolder, "Sub")], "non-existent recents are skipped");
        assert_eq!(toolbar.dropdown_rows.len(), 3, "the separator is not a row you can pick");
        let buffer = fixture.terminal.backend().buffer();
        let drawn: String = (0..30).flat_map(|y| (0..100).map(move |x| (x, y))).filter(|(x, y)| toolbar.dropdown_area.contains(ratatui::layout::Position::new(*x, *y))).map(|(x, y)| buffer[(x, y)].symbol().to_string()).collect();
        assert!(drawn.contains("other") && drawn.contains("Sub") && drawn.contains("─"), "{drawn}");
        fixture.click(switcher);
        assert!(!fixture.app.state.toolbar.dropdown_open, "the trigger toggles it closed");
        assert_eq!(fixture.app.state.toolbar.dropdown_area, Rect::default());
    }

    #[test]
    fn up_on_a_dropdown_row_swaps_the_root_and_reloads_the_vault() {
        let mut fixture = Fixture::new();
        let switcher = fixture.rect(ToolbarAction::DirectorySwitcher);
        fixture.click(switcher);
        let sub = fixture.entry_row("Sub");
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), sub.x + 2, sub.y);
        assert_eq!(fixture.app.state.config.notes_path(), fixture.root.join("vault"), "not before the release");
        fixture.mouse(MouseEventKind::Up(MouseButton::Left), sub.x + 2, sub.y);
        let sub_dir = fixture.root.join("vault").join("Sub");
        assert_eq!(fixture.app.state.config.notes_path(), sub_dir);
        assert!(!fixture.app.state.toolbar.dropdown_open);
        assert!(fixture.app.vault.notes.iter().any(|note| note.title == "Inner") && !fixture.app.vault.notes.iter().any(|note| note.title == "Alpha"), "the vault was reloaded from the new root");
        assert_eq!(fixture.app.vault.selected_sidebar_index, fixture.app.vault.sidebar_items.iter().position(|item| matches!(item.kind, SidebarItemKind::Note { .. })).unwrap_or(0));
        let saved = fixture.config_on_disk();
        assert_eq!(saved.notes_path(), sub_dir, "persisted");
        assert_eq!(saved.recent_dirs.first().map(String::as_str), Some(&*sub_dir.to_string_lossy()));
        let buffer = fixture.terminal.backend().buffer();
        let area = fixture.app.state.sidebar_area;
        let row: String = (area.x..area.right()).map(|x| buffer[(x, area.y + 1)].symbol().to_string()).collect();
        assert!(row.contains("Files") || row.contains("File Tree"), "the trigger keeps its title: {row}");
        fixture.click(fixture.rect(ToolbarAction::DirectorySwitcher));
        assert_eq!(fixture.app.state.toolbar.dropdown_entries.first().map(|entry| (entry.kind, entry.name.as_str())), Some((DirEntryKind::Current, "Sub")), "the drop-down's first entry is the new root");
        fixture.key(KeyCode::Esc);
        // The previous root is now a recent one.
        fixture.click(fixture.rect(ToolbarAction::DirectorySwitcher));
        assert!(fixture.app.state.toolbar.dropdown_entries.iter().any(|entry| entry.kind == DirEntryKind::Recent && entry.name == "vault"));
    }

    #[test]
    fn up_outside_the_dropdown_closes_it_without_swapping_and_without_clicking_through() {
        let mut fixture = Fixture::new();
        let switcher = fixture.rect(ToolbarAction::DirectorySwitcher);
        fixture.click(switcher);
        let content = fixture.app.state.content_area;
        let selected = fixture.app.vault.selected_sidebar_index;
        fixture.click(Rect::new(content.x + 5, content.y + 5, 1, 1));
        assert!(!fixture.app.state.toolbar.dropdown_open);
        assert_eq!(fixture.app.state.config.notes_path(), fixture.root.join("vault"));
        assert_eq!(fixture.app.vault.selected_sidebar_index, selected);
        // A click on another toolbar button while it is open only closes it.
        fixture.click(switcher);
        let file = fixture.rect(ToolbarAction::NewFile);
        fixture.click(file);
        assert!(!fixture.app.state.toolbar.dropdown_open);
        assert_eq!(fixture.app.state.dialog, DialogState::None);
    }

    #[test]
    fn dropdown_keys_move_pick_and_close() {
        let mut fixture = Fixture::new();
        fixture.click(fixture.rect(ToolbarAction::DirectorySwitcher));
        fixture.key(KeyCode::Esc);
        assert!(!fixture.app.state.toolbar.dropdown_open, "Esc closes");
        fixture.click(fixture.rect(ToolbarAction::DirectorySwitcher));
        assert_eq!(fixture.app.state.toolbar.dropdown_selected, 0);
        fixture.key(KeyCode::Down);
        let toolbar = &fixture.app.state.toolbar;
        assert_eq!(toolbar.dropdown_entries[toolbar.dropdown_selected].name, "Sub", "Down skips the separator");
        fixture.key(KeyCode::Up);
        assert_eq!(fixture.app.state.toolbar.dropdown_selected, 0);
        fixture.key(KeyCode::Up);
        assert_eq!(fixture.app.state.toolbar.dropdown_entries[fixture.app.state.toolbar.dropdown_selected].name, "Sub", "Up wraps");
        fixture.key(KeyCode::Enter);
        assert!(!fixture.app.state.toolbar.dropdown_open);
        assert_eq!(fixture.app.state.config.notes_path(), fixture.root.join("vault").join("Sub"));
    }

    #[test]
    fn hovering_a_dropdown_row_highlights_it() {
        let mut fixture = Fixture::new();
        fixture.click(fixture.rect(ToolbarAction::DirectorySwitcher));
        let sub = fixture.entry_row("Sub");
        fixture.mouse(MouseEventKind::Moved, sub.x + 1, sub.y);
        let toolbar = &fixture.app.state.toolbar;
        assert_eq!(toolbar.dropdown_entries[toolbar.dropdown_selected].name, "Sub");
        assert_eq!(fixture.terminal.backend().buffer()[(sub.x + 1, sub.y)].bg, fixture.app.state.theme.selection);
    }

    #[test]
    fn dropdown_is_clamped_to_the_screen() {
        let mut fixture = Fixture::new();
        fixture.app.state.config.remember_dir(&fixture.root.join("other").to_string_lossy());
        fixture.terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(70, 6)).unwrap();
        fixture.draw();
        fixture.click(fixture.rect(ToolbarAction::DirectorySwitcher));
        let area = fixture.app.state.toolbar.dropdown_area;
        let screen = Rect::new(0, 0, 70, 6);
        assert!(area.width > 0 && area.height > 0 && screen.contains(ratatui::layout::Position::new(area.x, area.y)) && area.right() <= screen.right() && area.bottom() <= screen.bottom(), "{area:?}");
        assert!(area.height < fixture.app.state.toolbar.dropdown_entries.len() as u16 + 2, "height was clamped");
    }

    #[test]
    fn recent_dirs_are_deduped_capped_most_recent_first_and_skip_missing_paths() {
        let mut general = GeneralConfig::default();
        for index in 0..15 {
            assert!(general.remember_dir(&format!("/tmp/ekphos-recent-{index}")));
        }
        assert_eq!(general.recent_dirs.len(), GeneralConfig::MAX_RECENT_DIRS);
        assert_eq!(general.recent_dirs[0], "/tmp/ekphos-recent-14");
        assert!(!general.remember_dir("/tmp/ekphos-recent-14"), "already first");
        assert!(general.remember_dir("/tmp/ekphos-recent-10"));
        assert_eq!(general.recent_dirs[..2], ["/tmp/ekphos-recent-10", "/tmp/ekphos-recent-14"]);
        assert_eq!(general.recent_dirs.iter().filter(|dir| *dir == "/tmp/ekphos-recent-10").count(), 1);
        let entries = crate::app::dir_entries(&std::env::temp_dir(), &general.recent_dirs);
        assert!(entries.iter().all(|entry| entry.kind != DirEntryKind::Recent), "none of them exist");
    }

    #[test]
    fn switching_root_remembers_it_in_the_persisted_config() {
        let mut fixture = Fixture::new();
        let startup = fixture.root.join("vault").to_string_lossy().into_owned();
        assert_eq!(fixture.app.state.config.recent_dirs.first(), Some(&startup), "the startup root is remembered");
        fixture.app.switch_root(fixture.root.join("other"));
        fixture.app.switch_root(fixture.root.join("vault"));
        fixture.app.switch_root(fixture.root.join("other"));
        let saved = fixture.config_on_disk();
        assert_eq!(saved.recent_dirs, [fixture.root.join("other").to_string_lossy().into_owned(), startup]);
    }

    #[test]
    fn switching_to_a_missing_directory_is_refused() {
        let mut fixture = Fixture::new();
        fixture.app.switch_root(fixture.root.join("nope"));
        assert_eq!(fixture.app.state.config.notes_path(), fixture.root.join("vault"));
        assert!(fixture.app.state.toast.is_some());
    }

    // ---- keyboard focus on the toolbar ----

    fn focused(fixture: &Fixture) -> Option<ToolbarAction> {
        fixture.app.state.toolbar.keyboard_focus
    }

    fn at_top(fixture: &mut Fixture) {
        fixture.app.state.focus = Focus::Sidebar;
        fixture.app.vault.selected_sidebar_index = 0;
        fixture.draw();
    }

    #[test]
    fn up_at_the_top_of_the_list_enters_the_toolbar_on_the_file_tree_item() {
        let mut fixture = Fixture::new();
        at_top(&mut fixture);
        fixture.key(KeyCode::Down);
        assert_eq!(fixture.app.vault.selected_sidebar_index, 1);
        fixture.key(KeyCode::Up);
        assert_eq!(focused(&fixture), None, "Up from the second item only moves the list");
        assert_eq!(fixture.app.vault.selected_sidebar_index, 0);
        fixture.key(KeyCode::Up);
        assert_eq!(focused(&fixture), Some(ToolbarAction::DirectorySwitcher));
        assert_eq!(fixture.app.vault.selected_sidebar_index, 0, "the list selection did not wrap");
        let switcher = fixture.rect(ToolbarAction::DirectorySwitcher);
        assert_eq!(fixture.terminal.backend().buffer()[(switcher.x + 1, switcher.y)].bg, fixture.app.state.theme.selection, "drawn like a hover");
    }

    #[test]
    fn k_enters_the_toolbar_too_and_a_held_key_does_not() {
        let mut fixture = Fixture::new();
        at_top(&mut fixture);
        fixture.app.state.key_is_repeat = true;
        fixture.key(KeyCode::Up);
        assert_eq!(focused(&fixture), None, "a held Up stops at the top");
        fixture.app.state.key_is_repeat = false;
        fixture.key(KeyCode::Char('k'));
        assert_eq!(focused(&fixture), Some(ToolbarAction::DirectorySwitcher));
    }

    #[test]
    fn the_list_selection_highlight_is_hidden_while_the_toolbar_has_focus() {
        let mut fixture = Fixture::new();
        at_top(&mut fixture);
        let list = fixture.app.state.sidebar_area;
        // The default eilmeldung tree style draws the selected row as a bar in the row's accent colour.
        let theme = fixture.app.state.theme.clone();
        let bars = [theme.sidebar.item, theme.sidebar.folder, theme.sidebar.folder_expanded];
        let any_selected = |fixture: &Fixture| (list.x..list.right()).any(|x| (list.y..list.bottom()).any(|y| bars.contains(&fixture.terminal.backend().buffer()[(x, y)].bg) && y > list.y + 1));
        assert!(any_selected(&fixture), "the selected row is highlighted normally");
        fixture.key(KeyCode::Up);
        assert!(!any_selected(&fixture), "no list row is highlighted while the toolbar has the keyboard");
        fixture.key(KeyCode::Down);
        assert!(any_selected(&fixture), "and it is back after returning");
    }

    #[test]
    fn left_and_right_walk_the_items_in_visual_order_and_stop_at_the_ends() {
        let mut fixture = Fixture::with(true);
        at_top(&mut fixture);
        fixture.key(KeyCode::Up);
        fixture.key(KeyCode::Left);
        assert_eq!(focused(&fixture), Some(ToolbarAction::DirectorySwitcher));
        let mut seen = vec![focused(&fixture).unwrap()];
        for _ in 0..6 {
            fixture.key(KeyCode::Right);
            seen.push(focused(&fixture).unwrap());
        }
        assert_eq!(seen, [ToolbarAction::DirectorySwitcher, ToolbarAction::NewFile, ToolbarAction::NewFolder, ToolbarAction::NewDesign, ToolbarAction::ToggleSidebar, ToolbarAction::ToggleSidebar, ToolbarAction::ToggleSidebar]);
        fixture.key(KeyCode::Char('h'));
        assert_eq!(focused(&fixture), Some(ToolbarAction::NewDesign));
        fixture.key(KeyCode::Char('l'));
        assert_eq!(focused(&fixture), Some(ToolbarAction::ToggleSidebar));
        let collapse = fixture.rect(ToolbarAction::ToggleSidebar);
        assert_eq!(fixture.terminal.backend().buffer()[(collapse.x + 1, collapse.y)].bg, fixture.app.state.theme.selection);
        let file = fixture.rect(ToolbarAction::NewFile);
        assert_ne!(fixture.terminal.backend().buffer()[(file.x + 1, file.y)].bg, fixture.app.state.theme.selection);
    }

    #[test]
    fn enter_on_each_item_does_what_a_click_does() {
        let cases = [
            (ToolbarAction::NewFile, DialogState::CreateDocument(crate::vault::VaultFileKind::Markdown)),
            (ToolbarAction::NewFolder, DialogState::CreateFolder),
            (ToolbarAction::NewDesign, DialogState::CreateDocument(crate::vault::VaultFileKind::Design)),
        ];
        for (action, dialog) in cases {
            let mut fixture = Fixture::with(true);
            at_top(&mut fixture);
            fixture.key(KeyCode::Up);
            while focused(&fixture) != Some(action) {
                fixture.key(KeyCode::Right);
            }
            fixture.key(KeyCode::Enter);
            assert_eq!(fixture.app.state.dialog, dialog, "{action:?}");
        }
        let mut fixture = Fixture::new();
        at_top(&mut fixture);
        fixture.key(KeyCode::Up);
        fixture.key(KeyCode::Enter);
        assert!(fixture.app.state.toolbar.dropdown_open, "Enter on File Tree opens the drop-down");
        fixture.key(KeyCode::Down);
        fixture.key(KeyCode::Esc);
        assert!(!fixture.app.state.toolbar.dropdown_open && focused(&fixture).is_some(), "Esc closes the drop-down first");
        fixture.key(KeyCode::Char(' '));
        assert!(fixture.app.state.toolbar.dropdown_open, "Space also activates");
        fixture.key(KeyCode::Down);
        fixture.key(KeyCode::Enter);
        assert!(!fixture.app.state.toolbar.dropdown_open);
        assert_eq!(fixture.app.state.config.notes_path(), fixture.root.join("vault").join("Sub"), "the drop-down row was picked by the keyboard");
        let mut fixture = Fixture::new();
        at_top(&mut fixture);
        fixture.key(KeyCode::Up);
        fixture.key(KeyCode::Right);
        fixture.key(KeyCode::Right);
        fixture.key(KeyCode::Right);
        assert_eq!(focused(&fixture), Some(ToolbarAction::ToggleSidebar));
        fixture.key(KeyCode::Enter);
        assert!(fixture.app.state.sidebar_collapsed, "Enter on collapse collapses");
    }

    #[test]
    fn right_arrow_closes_an_open_dropdown_and_moves_on() {
        let mut fixture = Fixture::new();
        at_top(&mut fixture);
        fixture.key(KeyCode::Up);
        fixture.key(KeyCode::Enter);
        fixture.key(KeyCode::Right);
        assert!(!fixture.app.state.toolbar.dropdown_open);
        assert_eq!(focused(&fixture), Some(ToolbarAction::NewFile));
    }

    #[test]
    fn down_and_escape_return_to_the_list() {
        let mut fixture = Fixture::new();
        at_top(&mut fixture);
        fixture.key(KeyCode::Up);
        fixture.key(KeyCode::Right);
        fixture.key(KeyCode::Down);
        assert_eq!(focused(&fixture), None);
        assert_eq!(fixture.app.vault.selected_sidebar_index, 0);
        fixture.key(KeyCode::Down);
        assert_eq!(fixture.app.vault.selected_sidebar_index, 1, "the list moves again");
        fixture.key(KeyCode::Up);
        fixture.key(KeyCode::Up);
        assert!(focused(&fixture).is_some());
        fixture.key(KeyCode::Char('j'));
        assert_eq!(focused(&fixture), None);
        fixture.key(KeyCode::Up);
        assert!(focused(&fixture).is_some());
        fixture.key(KeyCode::Esc);
        assert_eq!(focused(&fixture), None);
        assert_eq!(fixture.app.state.focus, Focus::Sidebar);
    }

    #[test]
    fn with_an_empty_list_up_still_enters_and_up_down_do_nothing_harmful() {
        let mut fixture = Fixture::new();
        fixture.app.vault.sidebar_items.clear();
        at_top(&mut fixture);
        fixture.key(KeyCode::Up);
        assert_eq!(focused(&fixture), Some(ToolbarAction::DirectorySwitcher));
        fixture.key(KeyCode::Down);
        assert_eq!(focused(&fixture), Some(ToolbarAction::DirectorySwitcher), "Down stays: there is no list item to go to");
        fixture.key(KeyCode::Up);
        fixture.key(KeyCode::Char('k'));
        fixture.key(KeyCode::Char('j'));
        assert_eq!(focused(&fixture), Some(ToolbarAction::DirectorySwitcher));
        fixture.key(KeyCode::Right);
        assert_eq!(focused(&fixture), Some(ToolbarAction::NewFile));
        fixture.key(KeyCode::Esc);
        assert_eq!(focused(&fixture), None);
    }

    #[test]
    fn the_collapsed_rail_expand_button_is_keyboard_focusable() {
        let mut fixture = Fixture::new();
        fixture.app.toggle_sidebar_collapsed();
        at_top(&mut fixture);
        assert_eq!(fixture.app.state.toolbar.rects.len(), 1);
        fixture.key(KeyCode::Up);
        assert_eq!(focused(&fixture), Some(ToolbarAction::ToggleSidebar));
        let expand = fixture.rect(ToolbarAction::ToggleSidebar);
        assert_eq!(fixture.terminal.backend().buffer()[(expand.x + 1, expand.y)].bg, fixture.app.state.theme.selection);
        fixture.key(KeyCode::Right);
        assert_eq!(focused(&fixture), Some(ToolbarAction::ToggleSidebar), "it is the only item");
        fixture.key(KeyCode::Enter);
        assert!(!fixture.app.state.sidebar_collapsed, "Enter expands");
        assert!(fixture.app.state.toolbar.rect_of(ToolbarAction::NewFile).is_some());
        assert_eq!(focused(&fixture), Some(ToolbarAction::ToggleSidebar), "the focus stays on the (now collapse) button");
    }

    #[test]
    fn moving_to_another_pane_or_clicking_elsewhere_clears_the_toolbar_focus() {
        let mut fixture = Fixture::new();
        at_top(&mut fixture);
        fixture.key(KeyCode::Up);
        fixture.key(KeyCode::Tab);
        assert_eq!(fixture.app.state.focus, Focus::Content);
        assert_eq!(focused(&fixture), None);
        assert_eq!(fixture.app.toolbar_keyboard_focus(), None);
        fixture.app.state.focus = Focus::Sidebar;
        fixture.key(KeyCode::Up);
        let mut fixture = Fixture::new();
        at_top(&mut fixture);
        fixture.key(KeyCode::Up);
        assert!(focused(&fixture).is_some());
        let area = fixture.app.state.content_area;
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), area.x + 2, area.y + 2);
        assert_eq!(focused(&fixture), None);
        fixture.mouse(MouseEventKind::Up(MouseButton::Left), area.x + 2, area.y + 2);
        // A stale focus is also ignored (and dropped on the next key) once another pane has the keyboard.
        fixture.app.state.toolbar.keyboard_focus = Some(ToolbarAction::NewFile);
        fixture.app.state.focus = Focus::Content;
        assert_eq!(fixture.app.toolbar_keyboard_focus(), None);
        fixture.key(KeyCode::Right);
        assert_eq!(focused(&fixture), None);
    }

    #[test]
    fn list_commands_do_not_act_on_the_hidden_selection_while_the_toolbar_has_focus() {
        let mut fixture = Fixture::new();
        at_top(&mut fixture);
        fixture.key(KeyCode::Up);
        fixture.key(KeyCode::Char('d'));
        fixture.key(KeyCode::Char('G'));
        assert_eq!(fixture.app.state.dialog, DialogState::None, "no delete confirmation for an item the user cannot see selected");
        assert_eq!(fixture.app.vault.selected_sidebar_index, 0);
    }
}
