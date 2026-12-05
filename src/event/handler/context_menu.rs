//! Opening, driving and running the app-wide context menu (see `app::state::context_menu` for what each target
//! offers). Mouse: right-click opens at the pointer; hovering highlights; a click runs the item or, outside the
//! menu, closes it. Keyboard: the menu key (or Shift+F10) opens it for the focused row; arrows/j/k move, Enter or
//! Space runs, Esc closes.
use super::*;
use crate::app::{ContextAction, ContextTarget};

/// Whether `key` asks for the context menu of the focused item.
pub(super) fn is_context_menu_key(key: crossterm::event::KeyEvent) -> bool {
    key.code == KeyCode::Menu || (key.code == KeyCode::F(10) && key.modifiers == KeyModifiers::SHIFT)
}

/// Whether the menu key may open a menu right now: no modal on top and no text being typed elsewhere.
pub(super) fn context_menu_key_allowed(app: &App) -> bool {
    app.state.dialog == DialogState::None
        && !app.state.show_welcome
        && !app.state.show_changelog
        && matches!(app.search.search_picker, SearchPickerState::Closed)
        && !app.search.search_active
        && !app.search.buffer_search.active
        && !app.canvas_editor_active()
        && !app.canvas_overlay_active()
        && app.state.footer.settings_menu.is_none()
}

/// Open the menu of the focused row (sidebar item, outline heading, note item) or of the editor.
pub(super) fn open_context_menu_for_focus(app: &mut App) -> bool {
    let Some((target, anchor)) = app.context_target_for_focus() else {
        return false;
    };
    prepare_target(app, &target);
    app.open_context_menu(anchor, target)
}

/// Open the menu for whatever is under the pointer at `(column, row)`. Returns whether a menu opened.
pub(super) fn open_context_menu_at_pointer(app: &mut App, column: u16, row: u16) -> bool {
    let Some(target) = app.context_target_at(column, row) else {
        return false;
    };
    prepare_target(app, &target);
    app.open_context_menu((column, row), target)
}

/// Selection side effects of opening a menu on `target`, so the thing it is about is the one highlighted and the
/// row commands (rename, delete, cut, ...) act on it.
fn prepare_target(app: &mut App, target: &ContextTarget) {
    match target {
        ContextTarget::SidebarNote { index, .. } | ContextTarget::SidebarFolder { index, .. } => app.select_sidebar_row(*index),
        ContextTarget::SidebarBlank { .. } => app.state.focus = Focus::Sidebar,
        ContextTarget::OutlineItem { index, .. } => {
            app.document.outline_state.select(Some(*index));
            app.state.focus = Focus::Outline;
        }
        ContextTarget::ContentLink { item, .. } | ContextTarget::ContentWiki { item, .. } | ContextTarget::ContentImage { item, .. } | ContextTarget::ContentDiagram { item } | ContextTarget::ContentTask { item } | ContextTarget::ContentFold { item, .. } | ContextTarget::ContentProse { item } | ContextTarget::ContentLine { item } => {
            app.state.focus = Focus::Content;
            if app.is_content_item_visible(*item) {
                app.document.content_cursor = *item;
                app.document.selected_link_index = 0;
            }
        }
        ContextTarget::ContentSelected(inner) | ContextTarget::Annotatable { inner, .. } => prepare_target(app, inner),
        ContextTarget::SheetCells { row, column } => {
            app.state.focus = Focus::Content;
            // A right-click inside the selected cells keeps them; elsewhere it selects the cell under the pointer.
            if !app.structured.sheet.cursor().range().contains(*row, *column) || app.structured.sheet.cursor().range().is_single() {
                app.sheet_clear_selection();
                app.sheet_jump(*row, *column, false);
            }
        }
        ContextTarget::Editor { .. } | ContextTarget::HighlightColors { .. } | ContextTarget::Tab { .. } => {}
    }
}

/// Mouse events while a context menu is open. Returns true when the event was consumed; a right-click outside the
/// menu closes it and returns false so it can open a menu at the new spot.
pub(super) fn handle_context_menu_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) -> bool {
    let Some(menu) = app.state.context_menu.as_ref() else {
        return false;
    };
    let over = menu.item_at(mouse.column, mouse.row);
    let inside = menu.area.contains(ratatui::layout::Position::new(mouse.column, mouse.row));
    match mouse.kind {
        MouseEventKind::Moved => {
            if let (Some(index), Some(menu)) = (over, app.state.context_menu.as_mut()) {
                menu.selected = index;
            }
            true
        }
        MouseEventKind::Down(MouseButton::Left) => {
            run_menu_item(app, over);
            true
        }
        MouseEventKind::Down(MouseButton::Right) => {
            app.close_context_menu();
            if !inside {
                crate::ui::regions::build(app, app.state.screen_area);
            }
            inside
        }
        MouseEventKind::Down(_) => {
            app.close_context_menu();
            true
        }
        _ => true,
    }
}

/// Keys while a context menu is open: it is modal, so every key is consumed.
pub(super) fn handle_context_menu_key(app: &mut App, key: crossterm::event::KeyEvent) {
    app.state.keymap.reset_pending();
    let plain = !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER);
    let selected = app.state.context_menu.as_ref().map(|menu| menu.selected);
    match key.code {
        KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') if plain => app.close_context_menu(),
        KeyCode::Up | KeyCode::Char('k') if plain => {
            if let Some(menu) = app.state.context_menu.as_mut() {
                menu.move_selection(-1);
            }
        }
        KeyCode::Down | KeyCode::Char('j') if plain => {
            if let Some(menu) = app.state.context_menu.as_mut() {
                menu.move_selection(1);
            }
        }
        KeyCode::Home => {
            if let Some(menu) = app.state.context_menu.as_mut() {
                menu.selected = 0;
            }
        }
        KeyCode::End => {
            if let Some(menu) = app.state.context_menu.as_mut() {
                menu.selected = menu.items.len().saturating_sub(1);
            }
        }
        KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Right | KeyCode::Char('l') if plain => run_menu_item(app, selected),
        _ => {}
    }
}

/// Close the menu and run the item at `index` (nothing runs when `index` is `None`).
pub(super) fn run_menu_item(app: &mut App, index: Option<usize>) {
    let Some(menu) = app.state.context_menu.take() else {
        return;
    };
    let Some(item) = index.and_then(|index| menu.items.get(index)) else { return };
    // "Highlight colour ›" / "Change colour ›" open the colour choices beside the item, like a submenu.
    let colours = match (&item.action, &menu.target) {
        (ContextAction::HighlightColor, _) => Some(None),
        (ContextAction::ChangeColor, target) => Some(annotation_of(target)),
        _ => None,
    };
    if let Some(annotation) = colours {
        let row = index.and_then(|index| menu.item_rects.get(index)).map_or(menu.anchor.1, |rect| rect.y);
        app.open_context_menu((menu.area.right(), row), ContextTarget::HighlightColors { annotation });
        return;
    }
    run_context_action(app, menu.target, item.action);
}

/// The highlight a (possibly wrapped) target is about.
fn annotation_of(target: &ContextTarget) -> Option<crate::app::AnnotationRef> {
    match target {
        ContextTarget::Annotatable { annotation, .. } => annotation.map(|facts| facts.annotation),
        ContextTarget::ContentSelected(inner) => annotation_of(inner),
        ContextTarget::HighlightColors { annotation } => *annotation,
        _ => None,
    }
}

fn selected_sidebar_row(target: &ContextTarget) -> Option<usize> {
    match target {
        ContextTarget::SidebarNote { index, .. } | ContextTarget::SidebarFolder { index, .. } => Some(*index),
        _ => None,
    }
}

/// Run a tab context-menu item on tab `index`.
fn run_tab_action(app: &mut App, index: usize, action: ContextAction) {
    use ContextAction as A;
    match action {
        A::TabClose => {
            app.tab_close(index);
        }
        A::TabCloseOthers => app.tab_close_others(index),
        A::TabCloseRight => app.tab_close_right(index),
        A::TabTogglePin => app.tab_toggle_pin(index),
        A::TabCopyPath => app.tab_copy_path(index),
        A::TabReveal => app.tab_reveal_in_tree(index),
        _ => {}
    }
    update_cursor_style(app);
}

/// Run `action` against `target`.
pub(super) fn run_context_action(app: &mut App, target: ContextTarget, action: ContextAction) {
    use ContextAction as A;
    if let ContextTarget::ContentSelected(inner) = target {
        if action == A::CopySelection {
            if !app.copy_content_selection() {
                app.show_error_toast("Nothing is selected".to_string());
            }
        } else {
            run_context_action(app, *inner, action);
        }
        return;
    }
    if let ContextTarget::Tab { index, .. } = target {
        run_tab_action(app, index, action);
        return;
    }
    if let ContextTarget::HighlightColors { annotation } = target {
        if let ContextAction::PickColor(color) = action {
            match annotation {
                Some(annotation) => {
                    app.set_annotation_color(annotation, color);
                }
                None => {
                    app.highlight_current_selection(color, None);
                }
            }
        }
        return;
    }
    if let ContextTarget::Annotatable { inner, annotation, .. } = target {
        let annotation = annotation.map(|facts| facts.annotation);
        match (action, annotation) {
            (A::Highlight, _) => {
                app.highlight_current_selection(crate::app::HighlightColor::Yellow, None);
            }
            (A::HighlightAndComment, _) => {
                app.open_comment_for_selection(crate::app::HighlightColor::Yellow);
            }
            (A::EditComment, Some(annotation)) => {
                app.open_comment_for(annotation);
            }
            (A::RemoveHighlight, Some(annotation)) => {
                app.remove_annotation(annotation);
            }
            (A::CopyComment, Some(annotation)) => app.copy_annotation_comment(annotation),
            (A::EditComment | A::RemoveHighlight | A::CopyComment | A::HighlightColor | A::ChangeColor | A::PickColor(_), _) => {}
            _ => run_context_action(app, *inner, action),
        }
        return;
    }
    if let Some(index) = selected_sidebar_row(&target) {
        if app.vault.selected_sidebar_index != index {
            app.select_sidebar_row(index);
        }
    }
    match action {
        A::Open => app.handle_sidebar_enter(),
        A::OpenInEditor => {
            app.handle_sidebar_enter();
            execute_app_command(app, AppCommand::EditNote);
        }
        A::Rename => {
            execute_app_command(app, AppCommand::RenameItem);
        }
        A::Delete => {
            execute_app_command(app, AppCommand::DeleteItem);
        }
        A::Duplicate => {
            if let Err(error) = app.duplicate_selected_note() {
                app.show_error_toast(error);
            }
        }
        A::Cut => {
            app.cut_selected_item();
        }
        A::Paste => {
            let destination = match &target {
                ContextTarget::SidebarFolder { index, .. } => app.sidebar_row_path(*index).map(|(path, _)| path),
                _ => None,
            }
            .unwrap_or_else(|| app.state.config.notes_path());
            if let Err(error) = app.paste_cut_item_into(destination) {
                app.state.status_message = Some(format!("Move failed: {error}"));
            }
        }
        A::CopyPath => match &target {
            ContextTarget::ContentImage { path, .. } => {
                let text = app.image_path_for_copy(path);
                app.copy_text_to_clipboard(&text, "the path");
            }
            _ => {
                if let Some((path, _)) = selected_sidebar_row(&target).and_then(|index| app.sidebar_row_path(index)) {
                    app.copy_text_to_clipboard(&path.to_string_lossy(), "the path");
                }
            }
        },
        A::Reveal => {
            if let Some((path, _)) = selected_sidebar_row(&target).and_then(|index| app.sidebar_row_path(index)) {
                app.reveal_in_file_manager(&path);
            }
        }
        A::Properties => {
            if let Some((path, _)) = selected_sidebar_row(&target).and_then(|index| app.sidebar_row_path(index)) {
                app.open_properties(&path);
            }
        }
        A::NewNote | A::NewFolder | A::NewDesign => {
            let folder = match &target {
                ContextTarget::SidebarFolder { index, .. } => app.sidebar_row_path(*index).map(|(path, _)| path),
                _ => None,
            };
            let create = match action {
                A::NewNote => crate::app::SidebarAction::NewFile,
                A::NewFolder => crate::app::SidebarAction::NewFolder,
                _ => crate::app::SidebarAction::NewDesign,
            };
            app.open_create_dialog_in(create, folder);
        }
        A::OpenLink => match target {
            ContextTarget::ContentLink { url, .. } | ContextTarget::Editor { link: Some(url), .. } => app.open_link(&url),
            ContextTarget::ContentWiki { target, heading, .. } => {
                app.navigate_to_wiki_link_with_heading(&target, heading.as_deref());
            }
            _ => {}
        },
        A::CopyLink => match target {
            ContextTarget::ContentLink { url, .. } => app.copy_text_to_clipboard(&url, "the link"),
            ContextTarget::ContentWiki { target, heading, .. } => {
                let link = match heading {
                    Some(heading) => format!("[[{target}#{heading}]]"),
                    None => format!("[[{target}]]"),
                };
                app.copy_text_to_clipboard(&link, "the link");
            }
            _ => {}
        },
        A::CreateNote => {
            if let ContextTarget::ContentWiki { target, .. } = target {
                app.editor.pending_wiki_target = Some(target);
                app.state.dialog = DialogState::CreateWikiNote;
            }
        }
        A::OpenImage => {
            if let ContextTarget::ContentImage { path, .. } = target {
                app.open_path_or_url(&path);
            }
        }
        A::OpenDiagram => {
            if let ContextTarget::ContentDiagram { item } = target {
                app.open_diagram_viewer(item);
            }
        }
        A::CopyDiagramSource => {
            if let ContextTarget::ContentDiagram { item } = target {
                if let Some(source) = app.diagram_source_at(item) {
                    app.copy_text_to_clipboard(&source, "the diagram source");
                }
            }
        }
        A::ToggleTask => {
            if let ContextTarget::ContentTask { item } = target {
                app.toggle_task_at(item);
            }
        }
        A::ToggleFold => match target {
            ContextTarget::ContentFold { item, .. } => toggle_fold_at(app, item),
            ContextTarget::OutlineItem { index, .. } => {
                if let Some(line) = app.document.outline.get(index).map(|item| item.line) {
                    toggle_fold_at(app, line);
                }
            }
            _ => {}
        },
        A::EditHere => {
            if let ContextTarget::ContentProse { item } = target {
                app.document.content_cursor = item;
                app.document.selected_link_index = 0;
                execute_app_command(app, AppCommand::EditNote);
            }
        }
        A::CopyLine => {
            if let ContextTarget::ContentProse { item } | ContextTarget::ContentLine { item } = target {
                if let Some(text) = app.content_item_text(item) {
                    app.copy_text_to_clipboard(&text, "the line");
                }
            }
        }
        A::CopyCells => {
            app.sheet_copy();
        }
        A::GoToHeading => {
            if let ContextTarget::OutlineItem { index, .. } = target {
                app.document.outline_state.select(Some(index));
                app.jump_to_outline();
            }
        }
        A::EditorCut | A::EditorCopy | A::EditorPaste | A::EditorSelectAll => run_editor_action(app, action),
        A::CopySelection | A::Highlight | A::HighlightColor | A::HighlightAndComment | A::EditComment | A::ChangeColor | A::RemoveHighlight | A::CopyComment | A::PickColor(_) => {}
        A::TabClose | A::TabCloseOthers | A::TabCloseRight | A::TabTogglePin | A::TabCopyPath | A::TabReveal => {}
    }
}

/// Fold or unfold the heading, foldable callout or `<details>` block at content item `item`.
fn toggle_fold_at(app: &mut App, item: usize) {
    if app.item_is_details_at(item) {
        app.toggle_details_at(item);
    } else if app.is_callout_foldable_at(item) {
        app.toggle_callout_fold_at(item);
    } else if app.is_heading_at(item) {
        app.toggle_heading_fold_at(item);
    }
}

/// Cut, copy, paste or select-all in the editor, in whichever editing mode is active.
pub(super) fn run_editor_action(app: &mut App, action: ContextAction) {
    if app.state.config.editor.mode == EditingMode::Helix {
        match action {
            ContextAction::EditorCopy => {
                app.editor.helix.selected_register = Some('+');
                yank(app);
            }
            ContextAction::EditorCut => {
                app.editor.helix.selected_register = Some('+');
                yank(app);
                app.editor.helix_replace(&[String::new()], crate::editor::HelixRangeMode::Selection);
            }
            ContextAction::EditorPaste => paste_into_editor(app, None),
            _ => helix_select_all(app),
        }
        app.update_editor_block();
        return;
    }
    match action {
        ContextAction::EditorCopy => {
            app.editor.copy();
            app.editor.cancel_selection();
            if app.state.config.editor.mode == EditingMode::Vim {
                app.editor.vim.mode = VimMode::Normal;
                update_cursor_style(app);
            }
        }
        ContextAction::EditorCut => {
            app.editor.cut();
            if app.state.config.editor.mode == EditingMode::Vim {
                app.editor.vim.mode = VimMode::Normal;
                update_cursor_style(app);
            }
        }
        ContextAction::EditorPaste => paste_into_editor(app, None),
        _ => {
            app.editor.select_all();
            if app.state.config.editor.mode == EditingMode::Vim {
                app.editor.vim.mode = VimMode::Visual;
                update_cursor_style(app);
            }
        }
    }
    app.update_editor_block();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::AppDependencies;
    use crate::config::Config;
    use crate::pointer::{PointerShape, PointerState};
    use crate::ui::regions::Target;
    use ratatui::{backend::TestBackend, layout::Rect, Terminal};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

    const ALPHA: &str = "# Alpha\n\nSome prose line here.\n\n- [ ] a task\n\nA [link](https://example.com) and [[Beta]] and [[Missing]].\n\n## Section\n\nBody under section\n";

    struct Fixture {
        app: App,
        root: PathBuf,
        terminal: Terminal<TestBackend>,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    impl Fixture {
        fn new() -> Self {
            let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("ekphos-ctxmenu-{}-{id}", std::process::id()));
            let vault = root.join("vault");
            fs::create_dir_all(vault.join("Docs")).unwrap();
            fs::write(vault.join("Alpha.md"), ALPHA).unwrap();
            fs::write(vault.join("Beta.md"), "# Beta\n\nBeta body").unwrap();
            fs::write(vault.join("Docs/Inner.md"), "# Inner\n").unwrap();
            fs::write(vault.join("Board.canvas"), r#"{"nodes":[],"edges":[]}"#).unwrap();
            let config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, ..Default::default() };
            let dependencies = AppDependencies::headless(root.join("config"), root.join("cache"));
            let mut app = App::new_injected(config, vault.clone(), None, dependencies);
            app.state.show_welcome = false;
            app.state.show_changelog = false;
            app.state.dialog = DialogState::None;
            assert!(app.select_note_by_path(&vault.join("Alpha.md")));
            let mut fixture = Self { app, root, terminal: Terminal::new(TestBackend::new(110, 32)).unwrap() };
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

        fn mouse(&mut self, kind: MouseEventKind, column: u16, row: u16) {
            self.app.state.pointer.remember_cell(column, row);
            handle_mouse_event(&mut self.app, crossterm::event::MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
            self.draw();
        }

        fn left_click(&mut self, column: u16, row: u16) {
            self.mouse(MouseEventKind::Down(MouseButton::Left), column, row);
            self.mouse(MouseEventKind::Up(MouseButton::Left), column, row);
        }

        fn right_click(&mut self, column: u16, row: u16) {
            self.mouse(MouseEventKind::Down(MouseButton::Right), column, row);
        }

        fn key(&mut self, code: KeyCode) {
            handle_key_event(&mut self.app, crossterm::event::KeyEvent::new(code, KeyModifiers::NONE)).unwrap();
            self.draw();
        }

        /// The rect of the first region registered as `target`.
        fn rect_of(&self, target: Target) -> Rect {
            self.app.state.regions.area_of(&target).unwrap_or_else(|| panic!("{target:?} is not registered"))
        }

        fn sidebar_row(&self, file_name: &str) -> (u16, u16) {
            let index = (0..self.app.vault.sidebar_items.len()).find(|index| self.app.sidebar_row_path(*index).is_some_and(|(path, _)| path.file_name().is_some_and(|name| name == file_name))).unwrap_or_else(|| panic!("no sidebar row {file_name}"));
            let rect = self.rect_of(Target::SidebarItem(index));
            (rect.x + 3, rect.y)
        }

        /// Screen position of the first occurrence of `needle` inside `area`, read from the drawn frame.
        fn find_text(&self, area: Rect, needle: &str) -> (u16, u16) {
            let buffer = self.terminal.backend().buffer();
            for y in area.y..area.bottom() {
                let row: String = (area.x..area.right()).map(|x| buffer[(x, y)].symbol().to_string()).collect();
                if let Some(byte) = row.find(needle) {
                    return (area.x + row[..byte].chars().count() as u16, y);
                }
            }
            panic!("{needle:?} not drawn in {area:?}");
        }

        fn menu_actions(&self) -> Vec<ContextAction> {
            self.app.state.context_menu.as_ref().map(|menu| menu.items.iter().map(|item| item.action).collect()).unwrap_or_default()
        }

        /// Right-click `(column, row)`, click the item for `action`.
        fn choose(&mut self, column: u16, row: u16, action: ContextAction) {
            self.right_click(column, row);
            let menu = self.app.state.context_menu.as_ref().expect("a menu opened");
            let index = menu.items.iter().position(|item| item.action == action).unwrap_or_else(|| panic!("{action:?} not offered: {:?}", self.menu_actions()));
            let rect = menu.item_rects[index];
            self.left_click(rect.x + 1, rect.y);
        }
    }

    #[test]
    fn every_region_kind_registers_and_hit_tests() {
        let mut fixture = Fixture::new();
        let regions = &fixture.app.state.regions;
        for index in 0..fixture.app.vault.sidebar_items.len() {
            let rect = fixture.rect_of(Target::SidebarItem(index));
            assert_eq!(regions.hit(rect.x + 2, rect.y), Some(&Target::SidebarItem(index)));
        }
        for action in [crate::app::ToolbarAction::DirectorySwitcher, crate::app::ToolbarAction::NewFile, crate::app::ToolbarAction::NewFolder, crate::app::ToolbarAction::ToggleSidebar] {
            let rect = fixture.rect_of(Target::Toolbar(action));
            assert_eq!(regions.hit(rect.x, rect.y), Some(&Target::Toolbar(action)));
        }
        for button in crate::app::FooterButton::ALL {
            let rect = fixture.rect_of(Target::FooterButton(button));
            assert_eq!(regions.hit(rect.x, rect.y), Some(&Target::FooterButton(button)));
        }
        assert!(!fixture.app.document.outline.is_empty());
        for index in 0..fixture.app.document.outline.len() {
            let rect = fixture.rect_of(Target::OutlineItem(index));
            assert_eq!(regions.hit(rect.x + 1, rect.y), Some(&Target::OutlineItem(index)));
        }
        assert!(!fixture.app.state.content_item_rects.is_empty());
        for (index, rect) in &fixture.app.state.content_item_rects {
            assert_eq!(regions.hit(rect.x + 1, rect.y), Some(&Target::ContentItem(*index)));
        }
        let sidebar = fixture.app.state.sidebar_area;
        assert_eq!(regions.hit(sidebar.x + 2, sidebar.bottom() - 2), Some(&Target::SidebarBlank), "below the last row");
        let content = fixture.app.state.content_area;
        assert_eq!(regions.hit(content.x + 2, content.bottom() - 2), Some(&Target::ContentBlank));
        assert_eq!(regions.hit(500, 500), None);

        // A modal hides everything beneath it.
        let (column, row) = fixture.sidebar_row("Beta.md");
        let footer = fixture.rect_of(Target::FooterButton(crate::app::FooterButton::Settings));
        fixture.app.state.dialog = DialogState::DeleteConfirm;
        fixture.draw();
        assert_eq!(fixture.app.state.regions.hit(column, row), Some(&Target::Backdrop));
        assert_eq!(fixture.app.state.regions.hit(footer.x, footer.y), Some(&Target::Backdrop));
        fixture.app.state.dialog = DialogState::None;

        // The settings drop-up registers its rows, but footer buttons stay reachable under it.
        fixture.app.open_settings_menu();
        fixture.draw();
        let row0 = fixture.rect_of(Target::SettingsRow(0));
        assert_eq!(fixture.app.state.regions.hit(row0.x, row0.y), Some(&Target::SettingsRow(0)));
        assert_eq!(fixture.app.state.regions.hit(column, row), Some(&Target::Backdrop));
        let footer = fixture.rect_of(Target::FooterButton(crate::app::FooterButton::Themes));
        assert_eq!(fixture.app.state.regions.hit(footer.x, footer.y), Some(&Target::FooterButton(crate::app::FooterButton::Themes)));
        fixture.app.close_settings_menu();

        // Pickers.
        fixture.app.open_theme_selector();
        fixture.draw();
        let selected = fixture.app.state.theme_picker.as_ref().unwrap().selected;
        let theme_row = fixture.rect_of(Target::ThemeRow(selected));
        assert_eq!(fixture.app.state.regions.hit(theme_row.x + 3, theme_row.y), Some(&Target::ThemeRow(selected)));
        fixture.app.cancel_theme_selection();
        fixture.app.open_search_picker();
        fixture.app.search_picker_push_char('a');
        fixture.draw();
        assert!(fixture.app.state.regions.area_of(&Target::SearchPicker).is_some());
        let result_rows = fixture.app.search_picker_visible_rows();
        assert!(!result_rows.is_empty(), "the file picker lists the vault's notes");
        for (index, rect) in &result_rows {
            assert_eq!(fixture.app.state.regions.hit(rect.x + 1, rect.y), Some(&Target::SearchPickerRow(*index)));
        }
        fixture.app.close_search_picker();

        // Properties dialog and its OK button.
        let beta = fixture.vault().join("Beta.md");
        fixture.app.open_properties(&beta);
        fixture.draw();
        let ok = fixture.rect_of(Target::PropertiesClose);
        assert_eq!(fixture.app.state.regions.hit(ok.x, ok.y), Some(&Target::PropertiesClose));
        fixture.app.close_properties();

        // Task view rows, changelog links and canvas rects register from the geometry their views record.
        fixture.app.state.dialog = DialogState::TaskView;
        fixture.app.tasks.filter_hits = vec![(crate::app::TaskFilterKind::Due, Rect::new(2, 2, 6, 1))];
        fixture.app.tasks.row_hits = vec![crate::app::TaskRowHit { position: 0, row: Rect::new(2, 5, 40, 1), checkbox: Rect::new(3, 5, 3, 1) }];
        crate::ui::regions::build(&mut fixture.app, Rect::new(0, 0, 110, 32));
        let regions = &fixture.app.state.regions;
        assert_eq!(regions.hit(3, 2), Some(&Target::TaskFilter(crate::app::TaskFilterKind::Due)));
        assert_eq!(regions.hit(10, 5), Some(&Target::TaskRow(0)));
        assert_eq!(regions.hit(4, 5), Some(&Target::TaskCheckbox(0)));
        fixture.app.state.dialog = DialogState::None;
        fixture.app.state.show_changelog = true;
        fixture.app.state.changelog_links = vec![(Rect::new(5, 6, 10, 1), "https://x.test".to_string())];
        crate::ui::regions::build(&mut fixture.app, Rect::new(0, 0, 110, 32));
        assert_eq!(fixture.app.state.regions.hit(6, 6), Some(&Target::ChangelogLink(0)));
        fixture.app.state.show_changelog = false;
        assert!(fixture.app.select_note_by_path(&fixture.vault().join("Board.canvas")));
        fixture.app.structured.canvas.node_rects = vec![(0, Rect::new(40, 10, 12, 4))];
        fixture.app.structured.canvas.shortcut_toggle_rect = Some(Rect::new(40, 2, 5, 1));
        crate::ui::regions::build(&mut fixture.app, Rect::new(0, 0, 110, 32));
        assert_eq!(fixture.app.state.regions.hit(41, 11), Some(&Target::CanvasNode(0)));
        assert_eq!(fixture.app.state.regions.hit(41, 2), Some(&Target::CanvasShortcutToggle));

        // Edit mode registers the editor instead of the document.
        assert!(fixture.app.select_note_by_path(&fixture.vault().join("Alpha.md")));
        fixture.app.enter_edit_mode();
        fixture.draw();
        let editor = fixture.app.editor.editor_area;
        assert_eq!(fixture.app.state.regions.hit(editor.x + 5, editor.y + 3), Some(&Target::Editor));
        assert!(fixture.app.state.regions.iter().all(|(_, target)| !matches!(target, Target::ContentItem(_) | Target::SidebarItem(_))));
    }

    #[test]
    fn pointer_shape_is_a_hand_over_clickables_an_ibeam_over_text_and_an_arrow_elsewhere() {
        let mut fixture = Fixture::new();
        let shape = |fixture: &Fixture, (x, y): (u16, u16)| crate::ui::regions::pointer_shape_at(&fixture.app, x, y);
        assert_eq!(shape(&fixture, fixture.sidebar_row("Beta.md")), PointerShape::Pointer);
        let create = fixture.rect_of(Target::Toolbar(crate::app::ToolbarAction::NewFile));
        assert_eq!(shape(&fixture, (create.x, create.y)), PointerShape::Pointer);
        let footer = fixture.rect_of(Target::FooterButton(crate::app::FooterButton::Search));
        assert_eq!(shape(&fixture, (footer.x, footer.y)), PointerShape::Pointer);
        let outline = fixture.rect_of(Target::OutlineItem(0));
        assert_eq!(shape(&fixture, (outline.x + 1, outline.y)), PointerShape::Pointer);
        let sidebar = fixture.app.state.sidebar_area;
        assert_eq!(shape(&fixture, (sidebar.x + 2, sidebar.bottom() - 2)), PointerShape::Default);
        let content = fixture.app.state.content_area;
        assert_eq!(shape(&fixture, (content.x + 2, content.bottom() - 2)), PointerShape::Default, "empty space under the note");

        // Inside the note: prose is text, links, checkboxes and headings are clickable.
        assert_eq!(shape(&fixture, fixture.find_text(content, "Some prose")), PointerShape::Text);
        assert_eq!(shape(&fixture, fixture.find_text(content, "link")), PointerShape::Pointer);
        assert_eq!(shape(&fixture, fixture.find_text(content, "Missing")), PointerShape::Pointer, "a wiki link, even a dangling one");
        let (_, task_row) = fixture.find_text(content, "a task");
        assert_eq!(shape(&fixture, (content.x + 3, task_row)), PointerShape::Pointer, "the checkbox");
        assert_eq!(shape(&fixture, fixture.find_text(content, "Section")), PointerShape::Pointer, "a heading folds on click");

        fixture.app.enter_edit_mode();
        fixture.draw();
        let editor = fixture.app.editor.editor_area;
        assert_eq!(shape(&fixture, (editor.x + 6, editor.y + 3)), PointerShape::Text);
        assert_eq!(shape(&fixture, (sidebar.x + 2, sidebar.y + 3)), PointerShape::Default, "the sidebar does not react in edit mode");
    }

    #[test]
    fn pointer_shape_is_written_only_on_change_and_never_when_unsupported() {
        let mut fixture = Fixture::new();
        fixture.app.state.pointer = PointerState::new(true);
        let (column, row) = fixture.sidebar_row("Beta.md");
        let sidebar = fixture.app.state.sidebar_area;
        let blank = (sidebar.x + 2, sidebar.bottom() - 2);
        let write_at = |fixture: &mut Fixture, (x, y): (u16, u16)| {
            fixture.app.state.pointer.remember_cell(x, y);
            event_loop::next_pointer_shape(&mut fixture.app)
        };
        assert_eq!(write_at(&mut fixture, blank), None, "the arrow is already showing");
        assert_eq!(write_at(&mut fixture, (column, row)), Some(PointerShape::Pointer));
        assert_eq!(write_at(&mut fixture, (column + 1, row)), None, "still over the same row");
        assert_eq!(write_at(&mut fixture, (column, row)), None);
        assert_eq!(write_at(&mut fixture, blank), Some(PointerShape::Default));
        let content = fixture.app.state.content_area;
        let prose = fixture.find_text(content, "Some prose");
        assert_eq!(write_at(&mut fixture, prose), Some(PointerShape::Text));
        let link = fixture.find_text(content, "link");
        assert_eq!(write_at(&mut fixture, link), Some(PointerShape::Pointer));

        fixture.app.state.pointer = PointerState::new(false);
        assert_eq!(write_at(&mut fixture, (column, row)), None, "a terminal without OSC 22 never gets the sequence");
        assert_eq!(write_at(&mut fixture, prose), None);
    }

    #[test]
    fn right_click_on_a_note_opens_a_menu_at_the_pointer_with_file_actions_only() {
        use ContextAction as A;
        let mut fixture = Fixture::new();
        let (column, row) = fixture.sidebar_row("Beta.md");
        fixture.right_click(column, row);
        let menu = fixture.app.state.context_menu.as_ref().expect("menu opened");
        assert_eq!((menu.area.x, menu.area.y), (column, row), "opens at the pointer");
        assert_eq!(fixture.menu_actions(), [A::Open, A::OpenInEditor, A::Rename, A::Duplicate, A::Cut, A::CopyPath, A::Reveal, A::Properties, A::Delete]);
        assert_eq!(fixture.app.current_note().map(|note| note.title.as_str()), Some("Beta"), "the right-clicked row is selected");
        // Items are hover aware and registered as clickable.
        let third = fixture.app.state.context_menu.as_ref().unwrap().item_rects[2];
        fixture.mouse(MouseEventKind::Moved, third.x + 1, third.y);
        assert_eq!(fixture.app.state.context_menu.as_ref().unwrap().selected, 2);
        assert_eq!(crate::ui::regions::pointer_shape_at(&fixture.app, third.x + 1, third.y), PointerShape::Pointer);
        // Clicking outside closes without acting on what is underneath.
        let selected = fixture.app.vault.selected_sidebar_index;
        let content = fixture.app.state.content_area;
        fixture.left_click(content.x + 3, content.bottom() - 2);
        assert!(fixture.app.state.context_menu.is_none());
        assert_eq!((fixture.app.vault.selected_sidebar_index, fixture.app.state.dialog), (selected, DialogState::None));
    }

    #[test]
    fn menus_clamp_to_the_screen_when_opened_in_a_corner() {
        let mut fixture = Fixture::new();
        let (column, row) = fixture.sidebar_row("Beta.md");
        fixture.right_click(column, row);
        fixture.app.close_context_menu();
        assert!(fixture.app.open_context_menu((109, 31), crate::app::ContextTarget::SidebarBlank { can_paste: true, can_design: false }));
        fixture.draw();
        let area = fixture.app.state.context_menu.as_ref().unwrap().area;
        assert!(area.right() <= 110 && area.bottom() <= 32 && area.x < 109 && area.y < 31, "{area:?}");
        let rects = &fixture.app.state.context_menu.as_ref().unwrap().item_rects;
        assert!(rects.iter().all(|rect| area.contains(ratatui::layout::Position::new(rect.x, rect.y))));
    }

    #[test]
    fn note_menu_actions_run() {
        let mut fixture = Fixture::new();
        // Rename / Delete open their dialogs on the right-clicked note, not the previously open one.
        let (column, row) = fixture.sidebar_row("Beta.md");
        fixture.choose(column, row, ContextAction::Rename);
        assert_eq!(fixture.app.state.dialog, DialogState::RenameNote);
        assert_eq!(fixture.app.state.input_buffer, "Beta");
        fixture.app.state.dialog = DialogState::None;
        fixture.choose(column, row, ContextAction::Delete);
        assert_eq!(fixture.app.state.dialog, DialogState::DeleteConfirm);
        assert_eq!(fixture.app.current_note().map(|note| note.title.as_str()), Some("Beta"));
        fixture.key(KeyCode::Char('y'));
        assert!(!fixture.vault().join("Beta.md").exists());
        // Duplicate twice.
        let (column, row) = fixture.sidebar_row("Alpha.md");
        fixture.choose(column, row, ContextAction::Duplicate);
        assert_eq!(fs::read_to_string(fixture.vault().join("Alpha copy.md")).unwrap(), ALPHA);
        let (column, row) = fixture.sidebar_row("Alpha.md");
        fixture.choose(column, row, ContextAction::Duplicate);
        assert!(fixture.vault().join("Alpha copy 2.md").exists());
        // Copy path puts the absolute path on the clipboard.
        let (column, row) = fixture.sidebar_row("Alpha.md");
        fixture.choose(column, row, ContextAction::CopyPath);
        assert_eq!(fixture.app.clipboard().get_text().unwrap().as_deref(), fixture.vault().join("Alpha.md").to_str());
        // Open in editor.
        fixture.choose(column, row, ContextAction::OpenInEditor);
        assert_eq!(fixture.app.editor.mode, Mode::Edit);
    }

    #[test]
    fn properties_dialog_shows_the_facts_and_closes_from_its_button() {
        let mut fixture = Fixture::new();
        let (column, row) = fixture.sidebar_row("Beta.md");
        fixture.choose(column, row, ContextAction::Properties);
        assert_eq!(fixture.app.state.dialog, DialogState::Properties);
        let rows = fixture.app.state.properties.as_ref().unwrap().rows.clone();
        let value = |label: &str| rows.iter().find(|(name, _)| *name == label).map(|(_, value)| value.as_str());
        assert_eq!(value("Name"), Some("Beta.md"));
        assert_eq!(value("Words"), Some("4"));
        assert_eq!(value("Kind"), Some("Note"));
        assert_eq!(value("Path"), fixture.vault().join("Beta.md").to_str());
        assert_eq!(value("Size"), Some("17 bytes"));
        let buffer = fixture.terminal.backend().buffer().clone();
        let text: String = (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(text.contains("Properties: Beta.md") && text.contains("Words") && text.contains("17 bytes"), "{text}");
        let ok = fixture.rect_of(Target::PropertiesClose);
        fixture.left_click(ok.x, ok.y);
        assert_eq!(fixture.app.state.dialog, DialogState::None);
        assert!(fixture.app.state.properties.is_none());
        // A folder reports what it contains.
        let (column, row) = fixture.sidebar_row("Docs");
        fixture.choose(column, row, ContextAction::Properties);
        let rows = fixture.app.state.properties.as_ref().unwrap().rows.clone();
        assert_eq!(rows.iter().find(|(name, _)| *name == "Contains").map(|(_, value)| value.as_str()), Some("1 note, 0 folders"));
        fixture.key(KeyCode::Esc);
        assert_eq!(fixture.app.state.dialog, DialogState::None);
    }

    #[test]
    fn folder_and_empty_space_menus_create_and_paste_where_they_were_opened() {
        use ContextAction as A;
        let mut fixture = Fixture::new();
        let (column, row) = fixture.sidebar_row("Docs");
        fixture.right_click(column, row);
        assert_eq!(fixture.menu_actions(), [A::NewNote, A::NewFolder, A::Rename, A::Cut, A::CopyPath, A::Reveal, A::Properties, A::Delete], "no Paste without a cut item");
        fixture.app.close_context_menu();
        fixture.choose(column, row, A::NewNote);
        assert_eq!(fixture.app.state.dialog, DialogState::CreateDocument(crate::vault::VaultFileKind::Markdown));
        assert_eq!(fixture.app.vault.target_folder, Some(fixture.vault().join("Docs")));
        fixture.app.state.dialog = DialogState::None;
        // Cut a note, then the folder offers Paste (and the note's own folder does not).
        let (beta_x, beta_y) = fixture.sidebar_row("Beta.md");
        fixture.choose(beta_x, beta_y, A::Cut);
        let (column, row) = fixture.sidebar_row("Docs");
        fixture.right_click(column, row);
        assert!(fixture.menu_actions().contains(&A::Paste));
        fixture.app.close_context_menu();
        let sidebar = fixture.app.state.sidebar_area;
        fixture.right_click(sidebar.x + 2, sidebar.bottom() - 2);
        assert_eq!(fixture.menu_actions(), [A::NewNote, A::NewFolder], "the note already lives in the vault root");
        fixture.app.close_context_menu();
        fixture.choose(column, row, A::Paste);
        assert!(fixture.vault().join("Docs/Beta.md").exists() && !fixture.vault().join("Beta.md").exists());
        // Empty space: new items go to the vault root.
        let sidebar = fixture.app.state.sidebar_area;
        fixture.choose(sidebar.x + 2, sidebar.bottom() - 2, A::NewFolder);
        assert_eq!(fixture.app.state.dialog, DialogState::CreateFolder);
        assert_eq!(fixture.app.vault.target_folder, None);
    }

    #[test]
    fn keyboard_opens_the_menu_for_the_focused_row_and_drives_it() {
        let mut fixture = Fixture::new();
        let (column, row) = fixture.sidebar_row("Beta.md");
        fixture.app.select_sidebar_row(fixture.app.vault.sidebar_items.iter().position(|_| true).unwrap());
        fixture.left_click(column, row);
        fixture.app.state.focus = Focus::Sidebar;
        fixture.key(KeyCode::Menu);
        assert!(fixture.app.state.context_menu.is_some());
        assert_eq!(fixture.menu_actions()[0], ContextAction::Open);
        fixture.key(KeyCode::Esc);
        assert!(fixture.app.state.context_menu.is_none());
        handle_key_event(&mut fixture.app, crossterm::event::KeyEvent::new(KeyCode::F(10), KeyModifiers::SHIFT)).unwrap();
        assert!(fixture.app.state.context_menu.is_some(), "Shift+F10 opens it too");
        fixture.key(KeyCode::Down);
        fixture.key(KeyCode::Down);
        fixture.key(KeyCode::Enter);
        assert!(fixture.app.state.context_menu.is_none());
        assert_eq!(fixture.app.state.dialog, DialogState::RenameNote, "Open, Open in editor, Rename");
    }

    #[test]
    fn content_menus_depend_on_what_is_under_the_pointer() {
        use ContextAction as A;
        let mut fixture = Fixture::new();
        let content = fixture.app.state.content_area;
        let (x, y) = fixture.find_text(content, "link");
        fixture.right_click(x, y);
        assert_eq!(fixture.menu_actions(), [A::OpenLink, A::CopyLink]);
        fixture.key(KeyCode::Down);
        fixture.key(KeyCode::Enter);
        assert_eq!(fixture.app.clipboard().get_text().unwrap().as_deref(), Some("https://example.com"));
        let (x, y) = fixture.find_text(content, "Missing");
        fixture.right_click(x, y);
        assert_eq!(fixture.menu_actions(), [A::CreateNote, A::CopyLink], "a dangling wiki link can only be created");
        fixture.key(KeyCode::Enter);
        assert_eq!(fixture.app.state.dialog, DialogState::CreateWikiNote);
        fixture.app.state.dialog = DialogState::None;
        let (x, y) = fixture.find_text(content, "Beta");
        fixture.right_click(x, y);
        assert_eq!(fixture.menu_actions(), [A::OpenLink, A::CopyLink], "a valid wiki link");
        fixture.app.close_context_menu();
        // Prose: edit here / copy line.
        let (x, y) = fixture.find_text(content, "Some prose");
        fixture.right_click(x, y);
        assert_eq!(fixture.menu_actions(), [A::EditHere, A::CopyLine]);
        fixture.key(KeyCode::Down);
        fixture.key(KeyCode::Enter);
        assert_eq!(fixture.app.clipboard().get_text().unwrap().as_deref(), Some("Some prose line here."));
        // Task: toggle writes the checkbox to the file.
        let (_, task_row) = fixture.find_text(content, "a task");
        fixture.right_click(content.x + 3, task_row);
        assert_eq!(fixture.menu_actions(), [A::ToggleTask]);
        fixture.key(KeyCode::Enter);
        assert!(fs::read_to_string(fixture.vault().join("Alpha.md")).unwrap().contains("- [x] a task"));
        // Heading: fold / unfold.
        let (x, y) = fixture.find_text(content, "Section");
        fixture.right_click(x, y);
        assert_eq!(fixture.menu_actions(), [A::ToggleFold]);
        assert_eq!(fixture.app.state.context_menu.as_ref().unwrap().items[0].label, "Fold");
        fixture.key(KeyCode::Enter);
        fixture.right_click(x, y);
        assert_eq!(fixture.app.state.context_menu.as_ref().unwrap().items[0].label, "Unfold");
        fixture.app.close_context_menu();
        // "Edit note here" enters the editor.
        let (x, y) = fixture.find_text(content, "Some prose");
        fixture.choose(x, y, A::EditHere);
        assert_eq!(fixture.app.editor.mode, Mode::Edit);
    }

    #[test]
    fn outline_menu_jumps_to_and_folds_headings() {
        use ContextAction as A;
        let mut fixture = Fixture::new();
        let outline = fixture.app.state.outline_area;
        let (x, y) = fixture.find_text(outline, "Section");
        fixture.right_click(x, y);
        assert_eq!(fixture.menu_actions(), [A::GoToHeading, A::ToggleFold]);
        fixture.key(KeyCode::Down);
        fixture.key(KeyCode::Enter);
        let line = fixture.app.document.outline.iter().find(|item| item.level == 2).unwrap().line;
        assert!(fixture.app.is_heading_folded(line));
        let (x, y) = fixture.find_text(outline, "Section");
        fixture.choose(x, y, A::GoToHeading);
        assert_eq!((fixture.app.document.content_cursor, fixture.app.state.focus), (line, Focus::Content));
    }

    #[test]
    fn editor_menu_lists_cut_copy_only_with_a_selection_and_paste_only_with_clipboard_text() {
        use ContextAction as A;
        let mut fixture = Fixture::new();
        fixture.app.enter_edit_mode();
        fixture.draw();
        let editor = fixture.app.editor.editor_area;
        let (x, y) = (editor.x + 8, editor.y + 2);
        fixture.right_click(x, y);
        assert_eq!(fixture.menu_actions(), [A::EditorSelectAll], "nothing selected, nothing on the clipboard");
        fixture.app.close_context_menu();
        fixture.app.clipboard().set_text("pasted").unwrap();
        fixture.right_click(x, y);
        assert_eq!(fixture.menu_actions(), [A::EditorPaste, A::EditorSelectAll]);
        fixture.app.close_context_menu();
        fixture.choose(x, y, A::EditorSelectAll);
        assert!(fixture.app.editor_has_selection());
        fixture.right_click(x, y);
        assert_eq!(fixture.menu_actions(), [A::Highlight, A::HighlightColor, A::HighlightAndComment, A::EditorCut, A::EditorCopy, A::EditorPaste, A::EditorSelectAll], "selected prose can be highlighted");
        fixture.app.close_context_menu();
        // Copy writes the selection to the clipboard.
        fixture.choose(x, y, A::EditorCopy);
        assert!(fixture.app.clipboard().get_text().unwrap().unwrap().starts_with("# Alpha"));
        // On a web link the menu leads with Open link.
        let (lx, ly) = fixture.find_text(editor, "example.com");
        fixture.right_click(lx, ly);
        assert_eq!(fixture.menu_actions().first(), Some(&A::OpenLink));
        assert_eq!(fixture.app.state.context_menu.as_ref().unwrap().items[0].label, "Open link");
    }

    #[test]
    fn right_click_outside_a_menu_moves_it_and_modals_get_no_menu() {
        let mut fixture = Fixture::new();
        let (column, row) = fixture.sidebar_row("Beta.md");
        fixture.right_click(column, row);
        let (alpha_x, alpha_y) = fixture.sidebar_row("Alpha.md");
        fixture.right_click(alpha_x + 5, alpha_y);
        let menu = fixture.app.state.context_menu.as_ref().expect("reopened at the new spot");
        assert_eq!((menu.area.x, menu.area.y), (alpha_x + 5, alpha_y));
        assert!(matches!(menu.target, crate::app::ContextTarget::SidebarNote { .. }));
        fixture.app.close_context_menu();
        fixture.app.state.dialog = DialogState::Help;
        fixture.draw();
        fixture.right_click(column, row);
        assert!(fixture.app.state.context_menu.is_none(), "no menu behind a dialog");
    }

    #[test]
    fn left_clicks_resolve_through_the_registry() {
        let mut fixture = Fixture::new();
        let content = fixture.app.state.content_area;
        let (_, task_row) = fixture.find_text(content, "a task");
        fixture.left_click(content.x + 3, task_row);
        assert!(fs::read_to_string(fixture.vault().join("Alpha.md")).unwrap().contains("- [x] a task"));
        let (x, y) = fixture.find_text(content, "Section");
        fixture.left_click(x, y);
        let line = fixture.app.document.outline.iter().find(|item| item.level == 2).unwrap().line;
        assert!(fixture.app.is_heading_folded(line), "a click on a heading folds it");
        let (x, y) = fixture.find_text(content, "Missing");
        fixture.left_click(x, y);
        assert_eq!(fixture.app.state.dialog, DialogState::CreateWikiNote);
        fixture.app.state.dialog = DialogState::None;
        let outline = fixture.app.state.outline_area;
        let (x, y) = fixture.find_text(outline, "Section");
        fixture.left_click(x, y);
        assert_eq!((fixture.app.document.content_cursor, fixture.app.state.focus), (line, Focus::Content));
        let create = fixture.rect_of(Target::Toolbar(crate::app::ToolbarAction::NewFolder));
        fixture.left_click(create.x, create.y);
        assert_eq!(fixture.app.state.dialog, DialogState::CreateFolder);
    }

    #[test]
    fn theme_picker_rows_are_clickable() {
        let mut fixture = Fixture::new();
        fixture.app.open_theme_selector();
        fixture.draw();
        let picker = fixture.app.state.theme_picker.as_ref().unwrap();
        let (other, rect) = picker.row_rects.iter().find(|(index, _)| *index != picker.selected).copied().expect("more than one theme");
        fixture.left_click(rect.x + 3, rect.y);
        assert_eq!(fixture.app.state.theme_picker.as_ref().unwrap().selected, other, "the first click previews");
        fixture.left_click(rect.x + 3, rect.y);
        assert!(fixture.app.state.theme_picker.is_none() && fixture.app.state.dialog == DialogState::None, "the second applies");
    }
}
