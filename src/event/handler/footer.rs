//! Mouse and key handling for the footer buttons and the Settings drop-up.
use super::*;
use crate::app::{FooterButton, SETTINGS_ENTRIES};

/// Whether footer buttons react to the mouse right now (no modal on top, no canvas text being typed).
fn footer_buttons_active(app: &App) -> bool {
    app.state.dialog == DialogState::None && !app.state.show_welcome && !app.state.show_changelog && matches!(app.search.search_picker, SearchPickerState::Closed) && !app.canvas_editor_active()
}

/// Handle a mouse event aimed at the footer or the open Settings drop-up. Returns true when consumed.
pub(super) fn handle_footer_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) -> bool {
    if app.state.footer.settings_menu.is_some() {
        handle_settings_menu_mouse(app, mouse);
        return true;
    }
    if !footer_buttons_active(app) {
        app.state.footer.hovered = None;
        app.state.footer.pressed = None;
        return false;
    }
    let over = app.state.footer.button_at(mouse.column, mouse.row);
    match mouse.kind {
        MouseEventKind::Moved => {
            app.state.footer.hovered = over;
            false
        }
        MouseEventKind::Down(button) => {
            let Some(target) = over else { return false };
            let backwards = match button {
                MouseButton::Left => mouse.modifiers.contains(KeyModifiers::SHIFT),
                MouseButton::Right if target == FooterButton::Themes => true,
                _ => return true,
            };
            app.state.footer.pressed = Some(target);
            app.activate_footer_button(target, backwards);
            true
        }
        MouseEventKind::Up(_) => {
            app.state.footer.pressed = None;
            false
        }
        _ => false,
    }
}

fn handle_settings_menu_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) {
    let pointer = ratatui::layout::Position::new(mouse.column, mouse.row);
    let row = app.state.footer.settings_menu.as_ref().and_then(|menu| menu.row_rects.iter().position(|rect| rect.contains(pointer)));
    let button = app.state.footer.button_at(mouse.column, mouse.row);
    match mouse.kind {
        MouseEventKind::Moved => {
            if let (Some(index), Some(menu)) = (row, app.state.footer.settings_menu.as_mut()) {
                menu.selected = index;
            }
            app.state.footer.hovered = button;
        }
        MouseEventKind::Down(MouseButton::Left) => {
            if let Some(index) = row {
                app.state.footer.pressed = None;
                app.settings_menu_activate(index);
            } else if app.state.footer.settings_menu.as_ref().is_some_and(|menu| menu.area.contains(pointer)) {
                // Border or padding of the popover: swallow the click, keep it open.
            } else if let Some(target) = button {
                app.state.footer.pressed = Some(target);
                app.activate_footer_button(target, mouse.modifiers.contains(KeyModifiers::SHIFT));
            } else {
                app.close_settings_menu();
            }
        }
        MouseEventKind::Down(_) => app.close_settings_menu(),
        MouseEventKind::Up(_) => app.state.footer.pressed = None,
        _ => {}
    }
}

/// Keys while the Settings drop-up is open: it is modal, so every key is consumed.
pub(super) fn handle_settings_menu_key(app: &mut App, key: crossterm::event::KeyEvent) {
    app.state.keymap.reset_pending();
    let plain = !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER);
    match key.code {
        KeyCode::Esc => app.close_settings_menu(),
        KeyCode::Up | KeyCode::Char('k') if plain => app.settings_menu_move(-1),
        KeyCode::Down | KeyCode::Char('j') if plain => app.settings_menu_move(1),
        KeyCode::Enter | KeyCode::Char(' ') if plain => {
            let selected = app.state.footer.settings_menu.as_ref().map_or(0, |menu| menu.selected);
            app.settings_menu_activate(selected.min(SETTINGS_ENTRIES.len().saturating_sub(1)));
        }
        _ => {
            if app.state.keymap.resolve(key, |command| command == AppCommand::OpenSettingsMenu) == KeyResolution::Command(AppCommand::OpenSettingsMenu) {
                app.close_settings_menu();
            }
            app.state.keymap.reset_pending();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppDependencies, ToastKind};
    use crate::palette_themes;
    use ratatui::{backend::TestBackend, Terminal};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

    struct Fixture {
        app: App,
        root: PathBuf,
        terminal: Terminal<TestBackend>,
    }

    impl Fixture {
        fn new(width: u16, height: u16) -> Self {
            let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("ekphos-footer-{}-{id}", std::process::id()));
            let vault = root.join("vault");
            fs::create_dir_all(&vault).unwrap();
            fs::write(vault.join("Alpha.md"), "# Alpha\n\nbody").unwrap();
            let config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, ..Default::default() };
            let dependencies = AppDependencies::headless(root.join("config"), root.join("cache"));
            let mut app = App::new_injected(config, vault, None, dependencies);
            app.state.show_welcome = false;
            app.state.show_changelog = false;
            app.state.dialog = DialogState::None;
            let mut fixture = Self { app, root, terminal: Terminal::new(TestBackend::new(width, height)).unwrap() };
            fixture.draw();
            fixture
        }

        fn draw(&mut self) {
            let app = &mut self.app;
            self.terminal.draw(|f| crate::ui::render(f, app)).unwrap();
        }

        fn mouse(&mut self, kind: MouseEventKind, column: u16, row: u16) {
            handle_mouse_event(&mut self.app, crossterm::event::MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
            self.draw();
        }

        fn click_button(&mut self, button: FooterButton) {
            let rect = self.app.state.footer.button_rects[button.index()];
            assert!(rect.width > 0, "{button:?} was not drawn");
            self.mouse(MouseEventKind::Down(MouseButton::Left), rect.x + 1, rect.y);
            self.mouse(MouseEventKind::Up(MouseButton::Left), rect.x + 1, rect.y);
        }

        fn key(&mut self, code: KeyCode) {
            handle_key_event(&mut self.app, crossterm::event::KeyEvent::new(code, KeyModifiers::NONE)).unwrap();
            self.draw();
        }

        fn saved_config(&self) -> String {
            fs::read_to_string(self.root.join("config").join("config.toml")).unwrap_or_default()
        }

        fn row_text(&self, y: u16) -> String {
            let buffer = self.terminal.backend().buffer();
            (0..buffer.area.width).map(|x| buffer[(x, y)].symbol().to_string()).collect()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn buttons_sit_at_the_bottom_left_and_stay_when_the_sidebar_is_collapsed() {
        for collapsed in [false, true] {
            let mut fixture = Fixture::new(100, 24);
            fixture.app.state.sidebar_collapsed = collapsed;
            fixture.draw();
            let rects = fixture.app.state.footer.button_rects;
            let last_row = fixture.row_text(23);
            for (button, rect) in FooterButton::ALL.into_iter().zip(rects) {
                assert_eq!((rect.y, rect.height), (23, 1), "{button:?} belongs on the status row");
                assert!(rect.width >= 3, "{button:?}");
                assert!(last_row.contains(button.glyph()), "{button:?} glyph missing: {last_row}");
            }
            assert_eq!(rects[0].x, 0, "settings is the left-most button");
            assert!(rects[0].right() <= rects[1].x && rects[1].right() <= rects[2].x, "buttons must not overlap: {rects:?}");
            assert!(last_row.contains("ekphos"), "status bar content must remain: {last_row}");
        }
    }

    #[test]
    fn buttons_are_hidden_when_the_terminal_is_too_narrow() {
        let fixture = Fixture::new(30, 12);
        assert!(fixture.app.state.footer.button_rects.iter().all(|rect| rect.width == 0));
    }

    #[test]
    fn hover_and_press_are_tracked_and_cleared() {
        let mut fixture = Fixture::new(100, 24);
        let themes = fixture.app.state.footer.button_rects[FooterButton::Themes.index()];
        fixture.mouse(MouseEventKind::Moved, themes.x, themes.y);
        assert_eq!(fixture.app.state.footer.hovered, Some(FooterButton::Themes));
        fixture.mouse(MouseEventKind::Moved, 50, 5);
        assert_eq!(fixture.app.state.footer.hovered, None);
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), themes.x, themes.y);
        assert_eq!(fixture.app.state.footer.pressed, Some(FooterButton::Themes));
        fixture.mouse(MouseEventKind::Up(MouseButton::Left), themes.x, themes.y);
        assert_eq!(fixture.app.state.footer.pressed, None);
    }

    #[test]
    fn settings_button_opens_a_drop_up_above_the_status_bar_and_toggles_live_editor() {
        let mut fixture = Fixture::new(100, 24);
        assert!(!fixture.app.state.config.editor.live_editor);
        fixture.click_button(FooterButton::Settings);
        let menu = fixture.app.state.footer.settings_menu.clone().expect("drop-up should be open");
        assert!(menu.area.bottom() <= 23, "drop-up must open upwards from the status row: {:?}", menu.area);
        assert_eq!(menu.area.bottom(), 23, "drop-up sits directly on the status row");
        assert_eq!(menu.row_rects.len(), SETTINGS_ENTRIES.len());
        assert!(fixture.row_text(menu.row_rects[0].y).contains("[ ] Live editor"));
        let row = menu.row_rects[0];
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), row.x + 3, row.y);
        assert!(fixture.app.state.config.editor.live_editor);
        assert!(fixture.app.state.footer.settings_menu.is_some(), "menu stays open after toggling");
        assert!(fixture.row_text(row.y).contains("[x] Live editor"));
        assert!(fixture.saved_config().contains("live_editor = true"), "{}", fixture.saved_config());
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), row.x + 3, row.y);
        assert!(!fixture.app.state.config.editor.live_editor);
        assert!(fixture.saved_config().contains("live_editor = false"), "{}", fixture.saved_config());
    }

    #[test]
    fn big_headings_is_the_third_settings_row_and_toggles_and_persists() {
        let mut fixture = Fixture::new(100, 24);
        assert_eq!(SETTINGS_ENTRIES.len(), 4, "live editor, text diagrams, big headings, developer mode");
        assert!(fixture.app.state.config.general.big_headings, "on by default");
        fixture.click_button(FooterButton::Settings);
        let menu = fixture.app.state.footer.settings_menu.clone().unwrap();
        let row = menu.row_rects[2];
        assert!(fixture.row_text(row.y).contains("[x] Big headings"), "{}", fixture.row_text(row.y));
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), row.x + 3, row.y);
        assert!(!fixture.app.state.config.general.big_headings);
        assert!(fixture.row_text(row.y).contains("[ ] Big headings"));
        assert!(fixture.saved_config().contains("big_headings = false"), "{}", fixture.saved_config());
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), row.x + 3, row.y);
        assert!(fixture.app.state.config.general.big_headings);
        assert!(fixture.saved_config().contains("big_headings = true"), "{}", fixture.saved_config());
    }

    #[test]
    fn keyboard_opens_navigates_toggles_and_closes_the_drop_up() {
        let mut fixture = Fixture::new(100, 24);
        fixture.key(KeyCode::F(4));
        assert!(fixture.app.state.footer.settings_menu.is_some());
        fixture.key(KeyCode::Enter);
        assert!(fixture.app.state.config.editor.live_editor);
        fixture.key(KeyCode::Char(' '));
        assert!(!fixture.app.state.config.editor.live_editor);
        fixture.key(KeyCode::Down);
        fixture.key(KeyCode::Up);
        assert_eq!(fixture.app.state.footer.settings_menu.as_ref().unwrap().selected, 0);
        fixture.key(KeyCode::Char('q'));
        assert!(fixture.app.state.footer.settings_menu.is_some(), "the drop-up is modal: stray keys must not quit or act");
        fixture.key(KeyCode::Esc);
        assert!(fixture.app.state.footer.settings_menu.is_none());
        fixture.key(KeyCode::F(4));
        fixture.key(KeyCode::F(4));
        assert!(fixture.app.state.footer.settings_menu.is_none(), "the open binding also closes it");
    }

    #[test]
    fn clicking_outside_or_on_settings_again_closes_the_drop_up() {
        let mut fixture = Fixture::new(100, 24);
        fixture.click_button(FooterButton::Settings);
        assert!(fixture.app.state.footer.settings_menu.is_some());
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), 80, 3);
        assert!(fixture.app.state.footer.settings_menu.is_none(), "outside click closes");
        assert_eq!(fixture.app.state.focus, Focus::Sidebar, "the closing click must not fall through to the panes");
        fixture.click_button(FooterButton::Settings);
        fixture.click_button(FooterButton::Settings);
        assert!(fixture.app.state.footer.settings_menu.is_none(), "second click on Settings closes");
        fixture.click_button(FooterButton::Settings);
        let area = fixture.app.state.footer.settings_menu.as_ref().unwrap().area;
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), area.x, area.y);
        assert!(fixture.app.state.footer.settings_menu.is_some(), "clicking the popover's own border keeps it open");
    }

    #[test]
    fn themes_button_cycles_forward_and_back_applies_persists_and_names_the_theme() {
        let mut fixture = Fixture::new(100, 24);
        let list = palette_themes::all();
        fixture.click_button(FooterButton::Themes);
        let first = palette_themes::theme_name(list[0]);
        assert_eq!(fixture.app.state.config.theme, first);
        assert_eq!(fixture.app.state.theme.background, list[0].palette().bg, "theme applies to the live UI");
        assert!(fixture.saved_config().contains(&format!("theme = \"{first}\"")), "{}", fixture.saved_config());
        let toast = fixture.app.state.toast.as_ref().expect("theme name toast");
        assert_eq!(toast.kind, ToastKind::Info);
        assert!(toast.message.contains(list[0].display_name()), "{}", toast.message);
        fixture.click_button(FooterButton::Themes);
        assert_eq!(fixture.app.state.config.theme, palette_themes::theme_name(list[1]));
        let themes = fixture.app.state.footer.button_rects[FooterButton::Themes.index()];
        fixture.mouse(MouseEventKind::Down(MouseButton::Right), themes.x, themes.y);
        assert_eq!(fixture.app.state.config.theme, first, "right-click goes to the previous theme");
        fixture.mouse(MouseEventKind::Down(MouseButton::Right), themes.x, themes.y);
        assert_eq!(fixture.app.state.config.theme, palette_themes::theme_name(list[list.len() - 1]), "and wraps");
        handle_mouse_event(&mut fixture.app, crossterm::event::MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: themes.x, row: themes.y, modifiers: KeyModifiers::SHIFT });
        assert_eq!(fixture.app.state.config.theme, palette_themes::theme_name(list[list.len() - 2]), "shift-click goes back too");
    }

    #[test]
    fn themes_button_enters_the_ratatui_list_from_an_ekphos_theme_and_the_selector_lists_all() {
        let mut fixture = Fixture::new(100, 24);
        assert!(!palette_themes::all().is_empty());
        assert_eq!(palette_themes::parse_name(&fixture.app.state.config.theme), None, "default theme is an ekphos one");
        fixture.click_button(FooterButton::Themes);
        assert!(palette_themes::parse_name(&fixture.app.state.config.theme).is_some());
        fixture.app.open_theme_selector();
        let picker = fixture.app.state.theme_picker.as_ref().unwrap();
        for name in palette_themes::all() {
            assert!(picker.themes.iter().any(|entry| entry.name == palette_themes::theme_name(*name)), "{name:?} missing from the theme selector");
        }
        assert!(picker.themes.iter().any(|entry| entry.name == "dracula"), "ekphos themes stay in the selector");
        assert_eq!(picker.themes[picker.selected].name, fixture.app.state.config.theme, "selector opens on the active ratatui theme");
    }

    #[test]
    fn search_button_opens_quick_search() {
        let mut fixture = Fixture::new(100, 24);
        assert!(matches!(fixture.app.search.search_picker, SearchPickerState::Closed));
        fixture.click_button(FooterButton::Search);
        assert!(!matches!(fixture.app.search.search_picker, SearchPickerState::Closed));
    }

    #[test]
    fn footer_buttons_ignore_clicks_while_a_dialog_is_open() {
        let mut fixture = Fixture::new(100, 24);
        fixture.app.state.dialog = DialogState::Help;
        let search = fixture.app.state.footer.button_rects[FooterButton::Search.index()];
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), search.x, search.y);
        assert!(matches!(fixture.app.search.search_picker, SearchPickerState::Closed));
    }
}
