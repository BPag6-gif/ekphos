//! Keyboard and mouse for the design view (developer mode, `Name.design.md`). Each entry point returns
//! whether it consumed the event; everything else falls through to the normal handlers.

use super::*;
use crate::app::DesignStripButton;
use crate::design::{Dir, Pos, Tool};

/// Keys while the design view is open in Normal mode: canvas shortcuts with the canvas focused, "start
/// typing" / scrolling with the documentation pane focused.
pub(super) fn handle_design_key(app: &mut App, key: crossterm::event::KeyEvent) -> bool {
    if !app.design_loaded() || app.editor.mode != Mode::Normal {
        return false;
    }
    match app.state.focus {
        Focus::Content => {
            let consumed = handle_canvas_key(app, key);
            if consumed {
                app.design_changed();
            }
            consumed
        }
        Focus::Outline => handle_documentation_key(app, key),
        Focus::Sidebar => false,
    }
}

fn handle_documentation_key(app: &mut App, key: crossterm::event::KeyEvent) -> bool {
    if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) {
        return false;
    }
    match key.code {
        KeyCode::Enter | KeyCode::Char('i') | KeyCode::Char('a') => {
            app.design_enter_documentation_edit();
            update_cursor_style(app);
        }
        KeyCode::Down | KeyCode::Char('j') => app.editor.wheel.push(true),
        KeyCode::Up | KeyCode::Char('k') => app.editor.wheel.push(false),
        KeyCode::PageDown | KeyCode::PageUp => {
            let down = key.code == KeyCode::PageDown;
            for _ in 0..app.editor.editor_view_height.max(1) {
                app.editor.wheel.push(down);
            }
        }
        _ => return false,
    }
    true
}

fn handle_canvas_key(app: &mut App, key: crossterm::event::KeyEvent) -> bool {
    let ctrl = key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let design = &mut app.structured.design;
    if design.awaiting_brush {
        design.awaiting_brush = false;
        if let KeyCode::Char(c) = key.code {
            if !ctrl && !alt && !c.is_control() {
                design.editor.brush = c;
            }
        }
        return true;
    }
    if design.editor.text_cursor().is_some() {
        match key.code {
            KeyCode::Esc => design.editor.finish_text(),
            KeyCode::Enter => {
                design.editor.text_newline();
            }
            KeyCode::Backspace => {
                design.editor.text_backspace();
            }
            KeyCode::Left => {
                design.editor.text_move(Dir::Left);
            }
            KeyCode::Right => {
                design.editor.text_move(Dir::Right);
            }
            KeyCode::Up => {
                design.editor.text_move(Dir::Up);
            }
            KeyCode::Down => {
                design.editor.text_move(Dir::Down);
            }
            KeyCode::Char(c) if !ctrl && !alt => {
                design.editor.type_char(c);
            }
            KeyCode::Tab | KeyCode::BackTab => {
                // Typing ends; Tab still moves the focus.
                design.editor.finish_text();
                return false;
            }
            _ => return false,
        }
        return true;
    }
    match key.code {
        KeyCode::Char('z') if ctrl && key.modifiers.contains(KeyModifiers::SHIFT) => {
            design.editor.redo();
        }
        KeyCode::Char('Z') if ctrl => {
            design.editor.redo();
        }
        KeyCode::Char('z') if ctrl => {
            design.editor.undo();
        }
        KeyCode::Char('y') | KeyCode::Char('r') if ctrl => {
            design.editor.redo();
        }
        KeyCode::Char('c') if ctrl => copy(app, false),
        KeyCode::Char('x') if ctrl => cut(app),
        KeyCode::Char('s') if ctrl => {
            if app.persist_design() {
                app.show_toast("Saved", crate::app::ToastKind::Success);
            }
        }
        _ if ctrl || alt => return false,
        KeyCode::Char('u') => {
            design.editor.undo();
        }
        KeyCode::Char('U') => {
            design.editor.redo();
        }
        KeyCode::Char('m') => design.editor.toggle_ascii(),
        KeyCode::Char('y') => copy(app, false),
        KeyCode::Char('Y') => copy(app, true),
        KeyCode::Char('x') => cut(app),
        KeyCode::Char('c') if design.editor.tool == Tool::Freeform => design.awaiting_brush = true,
        KeyCode::Char('0') | KeyCode::Home => design.scroll = (0, 0),
        // Up/Down pan (Left/Right stay the focus keys; shift+Left/Right pan sideways).
        KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown => {
            let rows = match key.code {
                KeyCode::Up => -1,
                KeyCode::Down => 1,
                KeyCode::PageUp => -i32::from(design.canvas_area.height.max(1)),
                _ => i32::from(design.canvas_area.height.max(1)),
            };
            scroll_canvas(app, 0, rows);
        }
        KeyCode::Left | KeyCode::Right if key.modifiers.contains(KeyModifiers::SHIFT) => scroll_canvas(app, if key.code == KeyCode::Left { -2 } else { 2 }, 0),
        KeyCode::Char(c) if Tool::from_key(c).is_some() => {
            if let Some(tool) = Tool::from_key(c) {
                design.editor.set_tool(tool);
            }
        }
        KeyCode::Delete | KeyCode::Backspace => {
            design.editor.delete_selection();
        }
        KeyCode::Esc => {
            design.editor.cancel_drag();
            design.pointer_held = false;
            design.editor.clear_selection();
        }
        // Enter would activate the (hidden) Markdown preview's selection.
        KeyCode::Enter => {}
        _ => return false,
    }
    true
}

fn copy(app: &mut App, whole: bool) {
    let editor = &app.structured.design.editor;
    let (text, what) = if whole || editor.selection().is_none() { (editor.to_text(), "drawing") } else { (editor.copy_text(), "selection") };
    app.design_copy(text, what);
}

fn cut(app: &mut App) {
    if app.structured.design.editor.selection().is_none() {
        return;
    }
    copy(app, false);
    app.structured.design.editor.delete_selection();
}

fn press_strip_button(app: &mut App, button: DesignStripButton) {
    let design = &mut app.structured.design;
    match button {
        DesignStripButton::Tool(tool) => {
            if tool == Tool::Freeform && design.editor.tool == Tool::Freeform {
                design.awaiting_brush = true;
            }
            design.editor.set_tool(tool);
        }
        DesignStripButton::Undo => {
            design.editor.undo();
        }
        DesignStripButton::Redo => {
            design.editor.redo();
        }
        DesignStripButton::Charset => design.editor.toggle_ascii(),
        DesignStripButton::Copy => copy(app, false),
    }
}

/// The canvas cell under a screen position (positions outside the pane extrapolate; the editor clamps).
fn canvas_cell(app: &App, column: u16, row: u16) -> Pos {
    let design = &app.structured.design;
    (i32::from(column) - i32::from(design.canvas_area.x) + design.scroll.0, i32::from(row) - i32::from(design.canvas_area.y) + design.scroll.1)
}

fn scroll_canvas(app: &mut App, dx: i32, dy: i32) {
    let scroll = &mut app.structured.design.scroll;
    *scroll = ((scroll.0 + dx).clamp(0, crate::design::MAX_COLS - 1), (scroll.1 + dy).clamp(0, crate::design::MAX_ROWS - 1));
}

/// Mouse for the design view, plus the developer-mode "New design" create icon. Runs before the normal and
/// edit-mode mouse handlers (dialogs, menus and pickers have already had the event).
pub(super) fn handle_design_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) -> bool {
    let pointer = ratatui::layout::Position::new(mouse.column, mouse.row);
    if mouse.kind == MouseEventKind::Down(MouseButton::Left) && app.editor.mode == Mode::Normal {
        if let Some(action) = app.state.sidebar_action_rects.iter().find(|(rect, action)| *action == crate::app::SidebarAction::NewDesign && rect.contains(pointer)).map(|(_, action)| *action) {
            app.vault.selected_sidebar_index = app.vault.sidebar_items.len() + app.sidebar_actions().iter().position(|candidate| *candidate == action).unwrap_or(0);
            app.state.focus = Focus::Sidebar;
            app.run_sidebar_action(action);
            return true;
        }
    }
    if !app.design_loaded() {
        return false;
    }
    let shift = mouse.modifiers.contains(KeyModifiers::SHIFT);
    let design = &app.structured.design;
    let in_canvas = design.canvas_area.contains(pointer);
    let strip_button = design.strip_rects.iter().find(|(rect, _)| rect.contains(pointer)).map(|(_, button)| *button);
    let in_strip = design.strip_area.contains(pointer);
    let in_documentation = app.state.outline_area.contains(pointer);
    let editing = app.editor.mode == Mode::Edit;
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            if in_canvas || in_strip {
                if editing {
                    app.save_edit();
                    update_cursor_style(app);
                }
                app.state.focus = Focus::Content;
                if let Some(button) = strip_button {
                    press_strip_button(app, button);
                } else if in_canvas {
                    let cell = canvas_cell(app, mouse.column, mouse.row);
                    app.structured.design.pointer_held = true;
                    app.structured.design.editor.pointer_down(cell, shift);
                }
                app.design_changed();
                return true;
            }
            if in_documentation && !editing {
                // Clicking the documentation starts typing there; the edit-mode handler places the cursor.
                app.design_enter_documentation_edit();
                update_cursor_style(app);
                return false;
            }
            if editing && !in_documentation {
                // Leaving the documentation saves it; the click then acts normally (e.g. on the sidebar).
                app.save_edit();
                update_cursor_style(app);
            }
            false
        }
        MouseEventKind::Drag(MouseButton::Left) if app.structured.design.pointer_held => {
            let cell = canvas_cell(app, mouse.column, mouse.row);
            app.structured.design.editor.pointer_drag(cell, shift);
            true
        }
        MouseEventKind::Up(MouseButton::Left) if app.structured.design.pointer_held => {
            let cell = canvas_cell(app, mouse.column, mouse.row);
            app.structured.design.pointer_held = false;
            app.structured.design.editor.pointer_up(cell, shift);
            app.design_changed();
            true
        }
        MouseEventKind::Down(MouseButton::Middle) if in_canvas => {
            app.structured.design.pan_drag = Some(((mouse.column, mouse.row), app.structured.design.scroll));
            true
        }
        MouseEventKind::Drag(MouseButton::Middle) => {
            let Some(((x, y), (scroll_x, scroll_y))) = app.structured.design.pan_drag else { return false };
            app.structured.design.scroll = ((scroll_x - (i32::from(mouse.column) - i32::from(x))).clamp(0, crate::design::MAX_COLS - 1), (scroll_y - (i32::from(mouse.row) - i32::from(y))).clamp(0, crate::design::MAX_ROWS - 1));
            true
        }
        MouseEventKind::Up(MouseButton::Middle) => app.structured.design.pan_drag.take().is_some(),
        MouseEventKind::Down(MouseButton::Right) if in_canvas => {
            app.structured.design.editor.cancel_drag();
            app.structured.design.pointer_held = false;
            true
        }
        MouseEventKind::ScrollUp | MouseEventKind::ScrollDown if in_canvas => {
            let step = if matches!(mouse.kind, MouseEventKind::ScrollDown) { 1 } else { -1 };
            if shift {
                scroll_canvas(app, 2 * step, 0);
            } else {
                scroll_canvas(app, 0, step);
            }
            true
        }
        MouseEventKind::ScrollLeft | MouseEventKind::ScrollRight if in_canvas => {
            scroll_canvas(app, if matches!(mouse.kind, MouseEventKind::ScrollRight) { 2 } else { -2 }, 0);
            true
        }
        MouseEventKind::ScrollUp | MouseEventKind::ScrollDown if in_documentation => {
            // The same wheel queue the editor uses everywhere: applied once by the next frame.
            app.editor.wheel.push(matches!(mouse.kind, MouseEventKind::ScrollDown));
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEvent, MouseEvent};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

    struct DesignApp {
        app: App,
        root: PathBuf,
        file: PathBuf,
    }

    impl DesignApp {
        fn new(developer_mode: bool, body: &str) -> Self {
            let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("ekphos-design-{}-{id}", std::process::id()));
            let vault = root.join("vault");
            fs::create_dir_all(&vault).unwrap();
            fs::write(vault.join("Alpha.md"), "# Alpha\n").unwrap();
            let file = vault.join("Flow.design.md");
            fs::write(&file, body).unwrap();
            let config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, developer_mode, ..Default::default() }, ..Default::default() };
            let dependencies = crate::app::AppDependencies::headless(root.join("config"), root.join("cache"));
            let mut app = App::new_injected(config, vault, None, dependencies);
            app.state.show_welcome = false;
            app.state.show_changelog = false;
            app.state.dialog = DialogState::None;
            assert!(app.select_note_by_path(&file));
            app.update_content_items();
            Self { app, root, file }
        }

        fn render(&mut self) -> String {
            let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
            terminal.draw(|frame| crate::ui::render(frame, &mut self.app)).unwrap();
            let buffer = terminal.backend().buffer().clone();
            (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n")
        }

        fn mouse(&mut self, kind: MouseEventKind, column: u16, row: u16) {
            handle_mouse_event(&mut self.app, MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
        }

        /// Screen position of canvas cell `(x, y)`.
        fn at(&self, (x, y): Pos) -> (u16, u16) {
            let area = self.app.structured.design.canvas_area;
            (area.x + x as u16, area.y + y as u16)
        }

        fn drag(&mut self, from: Pos, via: Pos, to: Pos) {
            let (fx, fy) = self.at(from);
            let (vx, vy) = self.at(via);
            let (tx, ty) = self.at(to);
            self.mouse(MouseEventKind::Down(MouseButton::Left), fx, fy);
            self.mouse(MouseEventKind::Drag(MouseButton::Left), vx, vy);
            self.mouse(MouseEventKind::Drag(MouseButton::Left), tx, ty);
            self.mouse(MouseEventKind::Up(MouseButton::Left), tx, ty);
        }

        fn key(&mut self, code: KeyCode) {
            handle_key_event(&mut self.app, KeyEvent::new(code, KeyModifiers::NONE)).unwrap();
        }

        fn saved(&self) -> String {
            fs::read_to_string(&self.file).unwrap()
        }
    }

    impl Drop for DesignApp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    const BODY: &str = "```asciiflow\n```\n\n# Notes\n\nKeep  me\r\n";

    #[test]
    fn design_files_open_as_markdown_without_developer_mode() {
        let mut fixture = DesignApp::new(false, BODY);
        assert_eq!(fixture.app.active_document_kind(), Some(crate::vault::VaultFileKind::Design));
        assert!(!fixture.app.design_view_active());
        let screen = fixture.render();
        assert!(screen.contains("Outline"), "{screen}");
        assert!(!screen.contains("Documentation"), "{screen}");
        assert!(!fixture.app.sidebar_actions().contains(&crate::app::SidebarAction::NewDesign));
    }

    #[test]
    fn developer_mode_shows_the_canvas_and_a_documentation_pane() {
        let mut fixture = DesignApp::new(true, BODY);
        let screen = fixture.render();
        assert!(fixture.app.design_loaded());
        assert!(screen.contains(" Documentation "), "{screen}");
        assert!(!screen.contains(" Outline "), "{screen}");
        assert!(screen.contains(" Select  Box  Line  Arrow  Draw x  Text  Erase │"), "{screen}");
        assert!(screen.contains("Keep  me"), "{screen}");
    }

    #[test]
    fn drawing_with_the_mouse_autosaves_the_block_and_keeps_the_documentation() {
        let mut fixture = DesignApp::new(true, BODY);
        fixture.render();
        fixture.key(KeyCode::Char('b'));
        fixture.drag((0, 0), (2, 1), (4, 2));
        let screen = fixture.render();
        if std::env::var_os("EKPHOS_DUMP").is_some() {
            println!("{screen}");
        }
        assert!(screen.contains("┌───┐"), "{screen}");
        fixture.app.flush_design();
        assert_eq!(fixture.saved(), "```asciiflow\n┌───┐\n│   │\n└───┘\n```\n\n# Notes\n\nKeep  me\r\n");
        // Undo is a canvas key; the next save reflects it.
        fixture.key(KeyCode::Char('u'));
        fixture.app.flush_design();
        assert_eq!(fixture.saved(), BODY);
    }

    #[test]
    fn the_autosave_waits_for_a_quiet_period() {
        let mut fixture = DesignApp::new(true, BODY);
        fixture.render();
        fixture.app.state.focus = Focus::Content;
        fixture.key(KeyCode::Char('l'));
        fixture.drag((0, 0), (1, 0), (3, 0));
        let (saved, pending) = fixture.app.poll_design_autosave();
        assert!(!saved && pending.is_some());
        assert_eq!(fixture.saved(), BODY);
        fixture.app.structured.design.dirty_since = Some(std::time::Instant::now() - crate::app::DESIGN_AUTOSAVE_DELAY);
        assert_eq!(fixture.app.poll_design_autosave(), (true, None));
        assert!(fixture.saved().starts_with("```asciiflow\n────\n```\n"));
    }

    #[test]
    fn documentation_edits_save_after_the_block() {
        let mut fixture = DesignApp::new(true, BODY);
        fixture.render();
        let doc = fixture.app.state.outline_area;
        // Clicking the documentation starts typing there (standard editing mode by default).
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), doc.x + 3, doc.y + 1);
        fixture.mouse(MouseEventKind::Up(MouseButton::Left), doc.x + 3, doc.y + 1);
        assert_eq!(fixture.app.editor.mode, Mode::Edit);
        assert_eq!(fixture.app.state.focus, Focus::Outline);
        fixture.render();
        fixture.app.editor.set_cursor(0, 0);
        for c in "Hi ".chars() {
            fixture.key(KeyCode::Char(c));
        }
        let screen = fixture.render();
        assert!(screen.contains("Documentation · "), "{screen}");
        // Clicking the canvas leaves the documentation and saves it.
        let (x, y) = fixture.at((1, 1));
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
        fixture.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
        assert_eq!(fixture.app.editor.mode, Mode::Normal);
        assert_eq!(fixture.app.state.focus, Focus::Content);
        assert_eq!(fixture.saved(), "```asciiflow\n```\n\nHi # Notes\n\nKeep  me\n");
    }

    #[test]
    fn typing_in_the_documentation_autosaves_while_still_editing() {
        let mut fixture = DesignApp::new(true, BODY);
        fixture.render();
        fixture.app.state.focus = Focus::Outline;
        fixture.key(KeyCode::Enter);
        assert_eq!(fixture.app.editor.mode, Mode::Edit);
        fixture.app.editor.set_cursor(2, 0);
        fixture.key(KeyCode::Char('!'));
        let (saved, pending) = fixture.app.poll_design_autosave();
        assert!(!saved && pending.is_some(), "typing starts the countdown");
        fixture.app.structured.design.dirty_since = Some(std::time::Instant::now() - crate::app::DESIGN_AUTOSAVE_DELAY);
        assert_eq!(fixture.app.poll_design_autosave(), (true, None));
        assert_eq!(fixture.app.editor.mode, Mode::Edit, "still typing");
        assert_eq!(fixture.saved(), "```asciiflow\n```\n\n# Notes\n\n!Keep  me\n");
    }

    #[test]
    fn focus_cycles_between_sidebar_canvas_and_documentation() {
        let mut fixture = DesignApp::new(true, BODY);
        fixture.render();
        fixture.app.state.focus = Focus::Sidebar;
        fixture.key(KeyCode::Tab);
        assert_eq!(fixture.app.state.focus, Focus::Content);
        fixture.key(KeyCode::Tab);
        assert_eq!(fixture.app.state.focus, Focus::Outline);
        fixture.key(KeyCode::Enter);
        assert_eq!(fixture.app.editor.mode, Mode::Edit);
        fixture.key(KeyCode::Esc);
        assert_eq!(fixture.app.editor.mode, Mode::Normal);
        fixture.key(KeyCode::Tab);
        assert_eq!(fixture.app.state.focus, Focus::Sidebar);
    }

    #[test]
    fn new_design_icon_needs_developer_mode_and_creates_an_open_design_file() {
        let mut fixture = DesignApp::new(false, BODY);
        fixture.render();
        assert!(!fixture.app.state.sidebar_action_rects.iter().any(|(_, action)| *action == crate::app::SidebarAction::NewDesign));
        assert!(!fixture.app.create_design_file("Nope"));
        fixture.app.toggle_developer_mode();
        fixture.render();
        let (rect, _) = *fixture.app.state.sidebar_action_rects.iter().find(|(_, action)| *action == crate::app::SidebarAction::NewDesign).expect("New design icon");
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), rect.x, rect.y);
        assert_eq!(fixture.app.state.dialog, DialogState::CreateDocument(crate::vault::VaultFileKind::Design));
        for c in "Arch".chars() {
            fixture.key(KeyCode::Char(c));
        }
        fixture.key(KeyCode::Enter);
        let path = fixture.file.with_file_name("Arch.design.md");
        assert_eq!(fs::read_to_string(&path).unwrap(), "```asciiflow\n```\n\n");
        assert_eq!(fixture.app.current_note().and_then(|note| note.file_path.clone()), Some(path));
        fixture.render();
        assert!(fixture.app.design_loaded());
        assert!(fixture.app.create_design_file("Second.design"));
        assert!(fixture.file.with_file_name("Second.design.md").exists());
    }

    #[test]
    fn toggling_developer_mode_off_returns_to_markdown_and_keeps_the_drawing() {
        let mut fixture = DesignApp::new(true, BODY);
        fixture.render();
        fixture.key(KeyCode::Char('b'));
        fixture.drag((0, 0), (1, 1), (2, 2));
        fixture.app.toggle_developer_mode();
        assert!(!fixture.app.design_view_active());
        assert!(fixture.saved().starts_with("```asciiflow\n┌─┐\n│ │\n└─┘\n```\n\n# Notes"));
        let screen = fixture.render();
        assert!(screen.contains("Outline"), "{screen}");
    }

    #[test]
    fn text_tool_and_copy_from_the_strip() {
        let mut fixture = DesignApp::new(true, BODY);
        fixture.render();
        let (rect, _) = *fixture.app.structured.design.strip_rects.iter().find(|(_, button)| *button == DesignStripButton::Tool(Tool::Text)).unwrap();
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), rect.x, rect.y);
        assert_eq!(fixture.app.structured.design.editor.tool, Tool::Text);
        let (x, y) = fixture.at((2, 0));
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
        fixture.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
        for c in "qa1".chars() {
            fixture.key(KeyCode::Char(c));
        }
        assert_eq!(fixture.app.structured.design.editor.tool, Tool::Text, "typing does not switch tools");
        fixture.key(KeyCode::Esc);
        fixture.key(KeyCode::Char('y'));
        assert_eq!(fixture.app.dependencies.clipboard.get_text().ok().flatten().as_deref(), Some("  qa1"));
    }

    #[test]
    fn wheel_pans_the_canvas() {
        let mut fixture = DesignApp::new(true, BODY);
        fixture.render();
        let (x, y) = fixture.at((1, 1));
        fixture.mouse(MouseEventKind::ScrollDown, x, y);
        fixture.mouse(MouseEventKind::ScrollDown, x, y);
        assert_eq!(fixture.app.structured.design.scroll, (0, 2));
        handle_mouse_event(&mut fixture.app, MouseEvent { kind: MouseEventKind::ScrollDown, column: x, row: y, modifiers: KeyModifiers::SHIFT });
        assert_eq!(fixture.app.structured.design.scroll, (2, 2));
        fixture.mouse(MouseEventKind::ScrollUp, x, y);
        fixture.mouse(MouseEventKind::ScrollUp, x, y);
        fixture.mouse(MouseEventKind::ScrollUp, x, y);
        assert_eq!(fixture.app.structured.design.scroll, (2, 0), "never above the origin");
    }
}
