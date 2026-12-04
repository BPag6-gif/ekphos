//! Bottom-left footer buttons (Settings, Themes, Search) and the Settings drop-up menu.
use super::*;
use crate::palette_themes;

/// One of the clickable buttons at the left end of the status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FooterButton {
    Settings,
    Themes,
    Search,
}

impl FooterButton {
    pub const ALL: [Self; 3] = [Self::Settings, Self::Themes, Self::Search];

    /// Nerd Font glyph drawn inside the button (see `crate::ui::icons`). The renderer measures glyphs with
    /// `unicode-width`.
    pub const fn glyph(self) -> &'static str {
        match self {
            Self::Settings => crate::ui::icons::SETTINGS,
            Self::Themes => crate::ui::icons::THEMES,
            Self::Search => crate::ui::icons::SEARCH,
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Settings => 0,
            Self::Themes => 1,
            Self::Search => 2,
        }
    }
}

/// A row in the Settings drop-up. Rows are data: append an entry to [`SETTINGS_ENTRIES`] to add one.
pub struct SettingsEntry {
    pub label: &'static str,
    /// Whether the tickbox is currently ticked.
    pub checked: fn(&App) -> bool,
    /// Flip the setting (and persist it).
    pub toggle: fn(&mut App),
}

pub const SETTINGS_ENTRIES: &[SettingsEntry] = &[
    SettingsEntry { label: "Live editor", checked: |app| app.state.config.editor.live_editor, toggle: App::toggle_live_editor },
    SettingsEntry { label: "Text diagrams", checked: |app| app.state.config.general.text_diagrams, toggle: App::toggle_text_diagrams },
    SettingsEntry { label: "Big headings", checked: |app| app.state.config.general.big_headings, toggle: App::toggle_big_headings },
    SettingsEntry { label: "Developer mode", checked: |app| app.state.config.general.developer_mode, toggle: App::toggle_developer_mode },
];

/// Open Settings drop-up. `area` and `row_rects` are written by the renderer for mouse hit-testing.
#[derive(Debug, Clone, Default)]
pub struct SettingsMenu {
    pub selected: usize,
    pub area: Rect,
    pub row_rects: Vec<Rect>,
}

/// Footer interaction state: where the buttons were drawn, hover/press feedback, and the open drop-up.
#[derive(Debug, Clone, Default)]
pub struct FooterState {
    pub button_rects: [Rect; 3],
    pub hovered: Option<FooterButton>,
    pub pressed: Option<FooterButton>,
    pub settings_menu: Option<SettingsMenu>,
}

impl FooterState {
    pub fn button_at(&self, column: u16, row: u16) -> Option<FooterButton> {
        let pointer = ratatui::layout::Position::new(column, row);
        FooterButton::ALL.into_iter().find(|button| self.button_rects[button.index()].contains(pointer))
    }
}

impl App {
    /// Flip `editor.live_editor` and persist the config. Read by the live editor itself.
    pub fn toggle_live_editor(&mut self) {
        self.state.config.editor.live_editor = !self.state.config.editor.live_editor;
        if let Err(error) = self.state.config.save_to_dir(&self.dependencies.config_dir) {
            self.show_error_toast(format!("Could not save the live editor setting: {error}"));
        }
    }

    /// Flip `general.text_diagrams` (Mermaid as text even in image-capable terminals) and persist it.
    pub fn toggle_text_diagrams(&mut self) {
        self.state.config.general.text_diagrams = !self.state.config.general.text_diagrams;
        if let Err(error) = self.state.config.save_to_dir(&self.dependencies.config_dir) {
            self.show_error_toast(format!("Could not save the text diagrams setting: {error}"));
        }
    }

    /// Flip `general.big_headings` (headings as bigger text where the terminal supports it) and persist it.
    pub fn toggle_big_headings(&mut self) {
        self.state.config.general.big_headings = !self.state.config.general.big_headings;
        if let Err(error) = self.state.config.save_to_dir(&self.dependencies.config_dir) {
            self.show_error_toast(format!("Could not save the big headings setting: {error}"));
        }
    }

    /// Whether headings are drawn as big text right now: the terminal supports it and the setting is on.
    pub fn big_headings_active(&self) -> bool {
        self.state.big_text_supported && self.state.config.general.big_headings
    }

    pub fn open_settings_menu(&mut self) {
        self.state.footer.settings_menu = Some(SettingsMenu::default());
    }

    pub fn close_settings_menu(&mut self) {
        self.state.footer.settings_menu = None;
    }

    pub fn toggle_settings_menu(&mut self) {
        if self.state.footer.settings_menu.is_some() {
            self.close_settings_menu();
        } else {
            self.open_settings_menu();
        }
    }

    pub fn settings_menu_move(&mut self, delta: isize) {
        let len = SETTINGS_ENTRIES.len() as isize;
        if let Some(menu) = self.state.footer.settings_menu.as_mut() {
            menu.selected = (menu.selected as isize + delta).rem_euclid(len) as usize;
        }
    }

    /// Run the entry at `index` (the menu stays open so the tickbox change is visible).
    pub fn settings_menu_activate(&mut self, index: usize) {
        if let Some(entry) = SETTINGS_ENTRIES.get(index) {
            if let Some(menu) = self.state.footer.settings_menu.as_mut() {
                menu.selected = index;
            }
            (entry.toggle)(self);
        }
    }

    /// Switch to the next (or previous) ratatui-themes theme, apply it everywhere, persist it and name it in a toast.
    pub fn cycle_theme(&mut self, forward: bool) {
        let next = palette_themes::cycle_from(&self.state.config.theme, forward);
        let name = palette_themes::theme_name(next);
        self.state.config.theme = name.clone();
        self.apply_theme_named(&name);
        if let Err(error) = self.state.config.save_to_dir(&self.dependencies.config_dir) {
            self.show_error_toast(format!("Could not save the theme: {error}"));
        }
        self.show_toast(format!("Theme: {}", next.display_name()), ToastKind::Info);
    }

    /// What a click on a footer button does. `backwards` (right-click / shift-click) only matters for Themes.
    pub fn activate_footer_button(&mut self, button: FooterButton, backwards: bool) {
        match button {
            FooterButton::Settings => self.toggle_settings_menu(),
            FooterButton::Themes => {
                self.close_settings_menu();
                self.cycle_theme(!backwards);
            }
            FooterButton::Search => {
                self.close_settings_menu();
                self.open_search_picker();
            }
        }
    }
}
