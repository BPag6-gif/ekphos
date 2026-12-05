//! The file tree toolbar: the single row at the top of the sidebar (directory switcher + New file / New
//! folder / [New design] / Collapse) and the directory drop-down it opens.
use super::*;
use crate::config::GeneralConfig;

/// One clickable item of the toolbar row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarAction {
    /// The `▾ <root name>` trigger: toggles the directory drop-down.
    DirectorySwitcher,
    NewFile,
    NewFolder,
    /// Developer mode only: create a design file.
    NewDesign,
    /// Collapse the sidebar to its rail; on the rail the same button expands it again.
    ToggleSidebar,
}

impl ToolbarAction {
    /// The create dialog this button opens, if it is a create button.
    pub const fn create_action(self) -> Option<SidebarAction> {
        match self {
            Self::NewFile => Some(SidebarAction::NewFile),
            Self::NewFolder => Some(SidebarAction::NewFolder),
            Self::NewDesign => Some(SidebarAction::NewDesign),
            Self::DirectorySwitcher | Self::ToggleSidebar => None,
        }
    }
}

/// What a drop-down row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirEntryKind {
    /// The current root (always first, marked).
    Current,
    /// A recently used root (`general.recent_dirs`).
    Recent,
    /// An immediate subfolder of the current root.
    Subfolder,
    /// The dim line between the recents and the subfolders; not selectable.
    Separator,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub kind: DirEntryKind,
    pub path: PathBuf,
    /// The directory's own name.
    pub name: String,
    /// Where it lives (`~`-abbreviated parent), for recent roots only.
    pub detail: Option<String>,
}

impl DirEntry {
    pub fn is_selectable(&self) -> bool {
        self.kind != DirEntryKind::Separator
    }
}

/// Toolbar interaction state. The rects are written by the renderer (and read back by hit-testing); everything
/// else is changed by events. `sidebar_collapsed` mirrors `UiState::sidebar_collapsed` (which itself mirrors
/// `general.sidebar_collapsed`); it is never the source of truth.
#[derive(Debug, Clone, Default)]
pub struct FileTreeToolbarState {
    /// Screen rect of each item drawn on the toolbar row (just the expand button while the sidebar is a rail).
    pub rects: Vec<(Rect, ToolbarAction)>,
    pub hovered: Option<ToolbarAction>,
    /// The item the keyboard is on (arrow keys from the top of the file list); drawn like a hover. Only meaningful
    /// while the sidebar is focused on the plain file-tree screen (`App::toolbar_keyboard_focus`).
    pub keyboard_focus: Option<ToolbarAction>,
    pub dropdown_open: bool,
    pub sidebar_collapsed: bool,
    /// The open drop-down's rows (written when it opens).
    pub dropdown_entries: Vec<DirEntry>,
    /// Index into `dropdown_entries` of the highlighted row.
    pub dropdown_selected: usize,
    /// Written by the renderer: the popup and the screen rect of each drawn row (`(rect, entry index)`).
    pub dropdown_area: Rect,
    pub dropdown_rows: Vec<(Rect, usize)>,
}

impl FileTreeToolbarState {
    pub fn rect_of(&self, action: ToolbarAction) -> Option<Rect> {
        self.rects.iter().find(|(_, candidate)| *candidate == action).map(|(rect, _)| *rect)
    }

    pub fn action_at(&self, column: u16, row: u16) -> Option<ToolbarAction> {
        let pointer = ratatui::layout::Position::new(column, row);
        self.rects.iter().find(|(rect, _)| rect.contains(pointer)).map(|(_, action)| *action)
    }

    pub fn dropdown_row_at(&self, column: u16, row: u16) -> Option<usize> {
        let pointer = ratatui::layout::Position::new(column, row);
        self.dropdown_rows.iter().find(|(rect, _)| rect.contains(pointer)).map(|(_, index)| *index)
    }

    pub fn dropdown_contains(&self, column: u16, row: u16) -> bool {
        self.dropdown_open && self.dropdown_area.contains(ratatui::layout::Position::new(column, row))
    }
}

/// The name shown for a root directory.
pub fn dir_display_name(path: &std::path::Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// `path` with the home directory written as `~`.
fn abbreviate_home(path: &std::path::Path) -> String {
    match std::env::var_os("HOME").map(PathBuf::from).and_then(|home| path.strip_prefix(&home).ok().map(|rest| rest.to_path_buf())) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// Most subfolders listed under the separator.
const MAX_SUBFOLDERS: usize = 200;

/// The drop-down rows: the current root, then the recent roots that still exist (current one excluded), then,
/// under a separator, the current root's immediate subfolders (hidden ones skipped, sorted by name).
pub fn dir_entries(root: &std::path::Path, recent_dirs: &[String]) -> Vec<DirEntry> {
    let mut entries = vec![DirEntry { kind: DirEntryKind::Current, path: root.to_path_buf(), name: dir_display_name(root), detail: None }];
    for recent in recent_dirs {
        let path = crate::config::expand_home(recent);
        if path == root || !path.is_dir() || entries.iter().any(|entry| entry.path == path) {
            continue;
        }
        let detail = path.parent().map(abbreviate_home);
        entries.push(DirEntry { kind: DirEntryKind::Recent, name: dir_display_name(&path), path, detail });
    }
    let mut subfolders: Vec<(String, PathBuf)> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            (!name.starts_with('.') && entry.path().is_dir()).then(|| (name, entry.path()))
        })
        .collect();
    subfolders.sort_by_key(|(name, _)| name.to_lowercase());
    subfolders.truncate(MAX_SUBFOLDERS);
    if !subfolders.is_empty() {
        entries.push(DirEntry { kind: DirEntryKind::Separator, path: PathBuf::new(), name: String::new(), detail: None });
        entries.extend(subfolders.into_iter().map(|(name, path)| DirEntry { kind: DirEntryKind::Subfolder, path, name, detail: None }));
    }
    entries
}

impl App {
    /// The toolbar reacts to the mouse only on the plain file-tree screen: no dialog, picker or edit mode.
    pub fn toolbar_active(&self) -> bool {
        self.editor.mode == Mode::Normal && self.state.dialog == DialogState::None && !self.state.show_welcome && !self.state.show_changelog && !self.state.zen_mode && matches!(self.search.search_picker, SearchPickerState::Closed)
    }

    /// The toolbar item the keyboard is on, if any: only while the sidebar is focused and nothing is covering it.
    pub fn toolbar_keyboard_focus(&self) -> Option<ToolbarAction> {
        self.state.toolbar.keyboard_focus.filter(|_| self.state.focus == Focus::Sidebar && self.toolbar_active())
    }

    /// Whether the keyboard is on the toolbar (the list's selection is then hidden and list commands are off).
    pub fn toolbar_has_keyboard_focus(&self) -> bool {
        self.toolbar_keyboard_focus().is_some()
    }

    /// The items currently drawn on the toolbar row, left to right: just the expand button on the rail, otherwise
    /// the directory switcher followed by the buttons.
    pub fn toolbar_items(&self) -> Vec<ToolbarAction> {
        if self.is_sidebar_minimized() {
            return vec![ToolbarAction::ToggleSidebar];
        }
        let mut items = vec![ToolbarAction::DirectorySwitcher];
        items.extend_from_slice(self.toolbar_buttons());
        items
    }

    /// Put the keyboard on the toolbar's first item.
    pub fn enter_toolbar_focus(&mut self) {
        self.state.toolbar.keyboard_focus = self.toolbar_items().first().copied();
    }

    pub fn leave_toolbar_focus(&mut self) {
        self.state.toolbar.keyboard_focus = None;
    }

    /// Move the keyboard focus `delta` items along the row (stops at the ends).
    pub fn toolbar_focus_move(&mut self, delta: isize) {
        let items = self.toolbar_items();
        let Some(current) = self.state.toolbar.keyboard_focus else { return };
        let position = items.iter().position(|item| *item == current).unwrap_or(0) as isize;
        self.state.toolbar.keyboard_focus = items.get((position + delta).clamp(0, items.len() as isize - 1) as usize).copied();
    }

    /// "Up" in the sidebar: the previous list item, or, from the first item (or an empty list), onto the toolbar.
    /// A held key does not enter the toolbar: like it, it stops at the top.
    pub fn sidebar_move_up(&mut self) {
        let at_top = self.vault.sidebar_items.is_empty() || self.vault.selected_sidebar_index == 0;
        if at_top && self.toolbar_active() {
            if !self.state.key_is_repeat {
                self.enter_toolbar_focus();
            }
            return;
        }
        self.previous_sidebar_item();
    }

    /// The toolbar's buttons, left to right after the directory switcher (design files need developer mode).
    pub fn toolbar_buttons(&self) -> &'static [ToolbarAction] {
        if self.state.config.general.developer_mode {
            &[ToolbarAction::NewFile, ToolbarAction::NewFolder, ToolbarAction::NewDesign, ToolbarAction::ToggleSidebar]
        } else {
            &[ToolbarAction::NewFile, ToolbarAction::NewFolder, ToolbarAction::ToggleSidebar]
        }
    }

    /// Run a toolbar item (mouse Up on it).
    pub fn run_toolbar_action(&mut self, action: ToolbarAction) {
        self.state.focus = Focus::Sidebar;
        match action {
            ToolbarAction::DirectorySwitcher => self.toggle_dir_dropdown(),
            ToolbarAction::ToggleSidebar => {
                self.close_dir_dropdown();
                if !self.state.sidebar_collapsed && self.is_sidebar_minimized() {
                    // The rail is showing only because the sidebar was resized very narrow: "expand" restores
                    // the default width instead of collapsing a rail that is already collapsed.
                    self.state.config.general.sidebar_width_percent = GeneralConfig::default().sidebar_width_percent;
                    if let Err(error) = self.state.config.save_to_dir(&self.dependencies.config_dir) {
                        self.show_error_toast(format!("Could not save the sidebar width: {error}"));
                    }
                } else {
                    self.toggle_sidebar_collapsed();
                }
            }
            create => {
                self.close_dir_dropdown();
                if let Some(action) = create.create_action() {
                    self.run_sidebar_action(action);
                }
            }
        }
    }

    pub fn open_dir_dropdown(&mut self) {
        let root = self.state.config.notes_path();
        let entries = dir_entries(&root, &self.state.config.recent_dirs);
        let toolbar = &mut self.state.toolbar;
        toolbar.dropdown_entries = entries;
        toolbar.dropdown_selected = 0;
        toolbar.dropdown_area = Rect::default();
        toolbar.dropdown_rows.clear();
        toolbar.dropdown_open = true;
    }

    pub fn close_dir_dropdown(&mut self) {
        let toolbar = &mut self.state.toolbar;
        toolbar.dropdown_open = false;
        toolbar.dropdown_entries.clear();
        toolbar.dropdown_rows.clear();
        toolbar.dropdown_area = Rect::default();
    }

    pub fn toggle_dir_dropdown(&mut self) {
        if self.state.toolbar.dropdown_open {
            self.close_dir_dropdown();
        } else {
            self.open_dir_dropdown();
        }
    }

    /// Move the highlight `delta` selectable rows (wrapping), skipping the separator.
    pub fn dir_dropdown_move(&mut self, delta: isize) {
        let toolbar = &mut self.state.toolbar;
        let selectable: Vec<usize> = toolbar.dropdown_entries.iter().enumerate().filter(|(_, entry)| entry.is_selectable()).map(|(index, _)| index).collect();
        if selectable.is_empty() {
            return;
        }
        let position = selectable.iter().position(|&index| index == toolbar.dropdown_selected).unwrap_or(0) as isize;
        toolbar.dropdown_selected = selectable[(position + delta).rem_euclid(selectable.len() as isize) as usize];
    }

    /// Choose drop-down row `index`: swap the file tree root to it and close the drop-down.
    pub fn dir_dropdown_activate(&mut self, index: usize) {
        let Some(entry) = self.state.toolbar.dropdown_entries.get(index).filter(|entry| entry.is_selectable()).cloned() else { return };
        self.close_dir_dropdown();
        self.switch_root(entry.path);
    }

    /// Make `path` the file tree root: set `notes_dir`, remember it in `recent_dirs`, persist the config and
    /// reload the vault the way the other directory-changing code does (`load_notes_from_dir`).
    pub fn switch_root(&mut self, path: PathBuf) {
        if !path.is_dir() {
            self.show_error_toast(format!("Directory not found: {}", path.display()));
            return;
        }
        if path == self.state.config.notes_path() {
            return;
        }
        self.flush_design();
        let dir = path.to_string_lossy().into_owned();
        self.state.config.notes_dir = dir.clone();
        self.state.config.remember_dir(&dir);
        if let Err(error) = self.state.config.save_to_dir(&self.dependencies.config_dir) {
            self.show_error_toast(format!("Directory changed for this session, but the config could not be saved: {error}"));
        }
        self.state.input_buffer = dir;
        self.vault.selected_sidebar_index = 0;
        self.vault.sidebar_scroll = 0;
        self.vault.cut_buffer = None;
        self.document.navigation_history.clear();
        self.document.navigation_index = 0;
        self.load_notes_from_dir();
        if self.vault.notes.is_empty() {
            self.state.dialog = DialogState::EmptyDirectory;
        }
        self.state.needs_full_clear = true;
    }
}
