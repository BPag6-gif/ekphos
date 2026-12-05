//! The application menu bar: `File | Edit | View | Go | Help` across the top of the screen.
//!
//! The menus are data. [`MENUS`] is a table of titles and [`Entry`]s (an item, a separator or a submenu); an item
//! names the [`MenuAction`] it runs, when it is enabled or visible, whether it is ticked and which shortcut it
//! shows. Nothing here runs a command: the event layer (`event::handler::menu_bar`) turns a [`MenuAction`] into the
//! same call a key press makes, so a menu item can never behave differently from its key.
//!
//! Shortcut hints are read from the live keymap (an item that runs an [`AppCommand`] shows that command's first
//! binding), so rebinding a key updates the menu. Dynamic submenus (recent folders, themes) are expanded from
//! application state every time a menu is laid out.
//!
//! [`MenuBarState`] holds only indices (which menu, which row of each open level, how far each level is scrolled)
//! plus the geometry [`App::relayout_menu_bar`] derived from them, so hit-testing never depends on the renderer.
use super::*;
use crate::keybindings::AppCommand;
use crate::ui::dropdown::{dropdown_size, row_rects, visible_rows, DropdownRow, RowKind};
use ratatui::layout::Rect;
use unicode_width::UnicodeWidthStr;

/// A condition on the application, for enabling, hiding or ticking an item.
pub type Pred = fn(&App) -> bool;

/// How the document is shown (the View menu's radio group).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    /// The rendered note.
    View,
    /// The raw Markdown editor.
    Edit,
    /// The live editor (the rendered note, editable in place).
    LiveEdit,
}

/// What choosing a menu item does. Anything that has a key goes through [`MenuAction::Command`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    /// Run a keymap command exactly as its key would.
    Command(AppCommand),
    NewDesign,
    /// Open the file tree's directory drop-down.
    OpenFolder,
    /// Switch the file tree root to recent folder `n` (see [`recent_roots`]).
    OpenRecent(usize),
    Save,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Highlight,
    HighlightColor(HighlightColor),
    Comment,
    RemoveHighlight,
    SetViewMode(ViewMode),
    ToggleWordWrap,
    /// Flip entry `n` of the footer's settings list ([`SETTINGS_ENTRIES`]).
    ToggleSetting(usize),
    SetEditingMode(EditingMode),
    /// Switch to theme `n` of [`theme_names`].
    SetTheme(usize),
    NextNote,
    PreviousNote,
    /// Select open tab `n` (an entry of the Go menu's Open Tabs list).
    GoToTab(usize),
    GoToHeading,
    /// Turn the open PDF by one page (`1` / `-1`).
    PdfPage(isize),
    /// Open the open PDF's "Go to page" prompt.
    PdfGoToPage,
    NextHighlight,
    PreviousHighlight,
    About,
}

/// The shortcut text shown at an item's right edge.
#[derive(Debug, Clone, Copy)]
pub enum Hint {
    /// None, unless the item runs a command: then that command's first binding.
    Auto,
    None,
    Fixed(&'static str),
    Dynamic(fn(&App) -> Option<String>),
}

/// Where a submenu's rows come from.
#[derive(Debug, Clone, Copy)]
pub enum Submenu {
    Fixed(&'static [Entry]),
    HighlightColours,
    /// The footer's settings tickboxes (without the live editor, which View's mode group covers).
    Options,
    EditingModes,
    Themes,
    Recent,
    /// The open tabs, the active one ticked.
    Tabs,
}

#[derive(Debug, Clone, Copy)]
pub enum What {
    Run(MenuAction),
    Open(Submenu),
}

#[derive(Debug, Clone, Copy)]
pub struct Item {
    pub label: &'static str,
    /// The letter that chooses the item while its menu is open (underlined in the label).
    pub mnemonic: char,
    pub what: What,
    /// `None`: a command is enabled where its key works, anything else always.
    pub enabled: Option<Pred>,
    pub visible: Option<Pred>,
    /// `Some`: the item has a tick (radio and toggles).
    pub checked: Option<Pred>,
    pub hint: Hint,
    pub danger: bool,
}

impl Item {
    pub const fn run(label: &'static str, mnemonic: char, action: MenuAction) -> Self {
        Self { label, mnemonic, what: What::Run(action), enabled: None, visible: None, checked: None, hint: Hint::Auto, danger: false }
    }

    pub const fn command(label: &'static str, mnemonic: char, command: AppCommand) -> Self {
        Self::run(label, mnemonic, MenuAction::Command(command))
    }

    pub const fn submenu(label: &'static str, mnemonic: char, submenu: Submenu) -> Self {
        Self { label, mnemonic, what: What::Open(submenu), enabled: None, visible: None, checked: None, hint: Hint::None, danger: false }
    }

    pub const fn enabled(mut self, predicate: Pred) -> Self {
        self.enabled = Some(predicate);
        self
    }

    pub const fn visible(mut self, predicate: Pred) -> Self {
        self.visible = Some(predicate);
        self
    }

    pub const fn checked(mut self, predicate: Pred) -> Self {
        self.checked = Some(predicate);
        self
    }

    pub const fn hint(mut self, hint: Hint) -> Self {
        self.hint = hint;
        self
    }

    pub const fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Entry {
    Item(Item),
    Separator,
}

/// One title of the bar and its menu.
#[derive(Debug, Clone, Copy)]
pub struct MenuDef {
    pub title: &'static str,
    /// The letter for Alt+letter (underlined in the title).
    pub mnemonic: char,
    pub entries: &'static [Entry],
}

fn always(_: &App) -> bool {
    true
}

fn normal(app: &App) -> bool {
    app.editor.mode == Mode::Normal
}

fn editing(app: &App) -> bool {
    app.editor.mode == Mode::Edit
}

fn editable(app: &App) -> bool {
    editing(app) && !app.is_read_only()
}

/// The note view of something Markdown-like (not a base, canvas or spreadsheet).
fn viewing_note(app: &App) -> bool {
    normal(app) && matches!(app.active_document_kind(), Some(crate::vault::VaultFileKind::Markdown | crate::vault::VaultFileKind::Word | crate::vault::VaultFileKind::Design) | None)
}

fn can_edit_document(app: &App) -> bool {
    !app.is_read_only() && matches!(app.active_document_kind(), Some(crate::vault::VaultFileKind::Markdown) | None) && !app.design_view_active()
}

fn view_or_edit(app: &App) -> bool {
    normal(app) || editing(app)
}

fn has_sidebar_row(app: &App) -> bool {
    app.vault.sidebar_items.get(app.vault.selected_sidebar_index).is_some()
}

fn selected_is_root(app: &App) -> bool {
    matches!(app.vault.sidebar_items.get(app.vault.selected_sidebar_index).map(|item| &item.kind), Some(SidebarItemKind::Folder(folder)) if folder.path == app.state.config.notes_path())
}

fn can_rename(app: &App) -> bool {
    normal(app) && has_sidebar_row(app) && !selected_is_root(app)
}

fn can_delete(app: &App) -> bool {
    normal(app) && has_sidebar_row(app) && !selected_is_root(app)
}

/// A Word document or spreadsheet cannot be moved (Move rewrites wiki links, which are Markdown-only).
fn can_move(app: &App) -> bool {
    if !normal(app) || selected_is_root(app) {
        return false;
    }
    match app.vault.sidebar_items.get(app.vault.selected_sidebar_index).map(|item| &item.kind) {
        Some(SidebarItemKind::Note { note_id }) => app.vault.notes.iter().find(|note| note.id == *note_id).is_some_and(|note| !note.kind.is_read_only()),
        Some(SidebarItemKind::Folder(_)) => true,
        None => false,
    }
}

fn can_paste_moved(app: &App) -> bool {
    normal(app) && app.vault.cut_buffer.is_some()
}

fn developer_mode(app: &App) -> bool {
    app.state.config.general.developer_mode
}

fn can_new_design(app: &App) -> bool {
    normal(app) && developer_mode(app)
}

fn can_open_folder(app: &App) -> bool {
    app.toolbar_active() && !app.is_sidebar_minimized()
}

fn can_save(app: &App) -> bool {
    (editing(app) || app.design_view_active()) && !app.is_read_only()
}

fn has_editor_selection(app: &App) -> bool {
    editable(app) && app.editor_has_selection()
}

fn can_copy(app: &App) -> bool {
    (editing(app) && app.editor_has_selection()) || (normal(app) && app.content_has_selection())
}

fn can_paste(app: &App) -> bool {
    editable(app) && app.clipboard().get_text().ok().flatten().is_some_and(|text| !text.is_empty())
}

fn can_undo(app: &App) -> bool {
    match app.editor.mode {
        Mode::Edit => !app.is_read_only(),
        Mode::Normal => (app.annotations_available() && app.has_view_annotation_history(false)) || (app.active_document_kind() == Some(crate::vault::VaultFileKind::Canvas) && crate::event::app_command_available(app, AppCommand::CanvasUndo)),
    }
}

fn can_redo(app: &App) -> bool {
    match app.editor.mode {
        Mode::Edit => !app.is_read_only(),
        Mode::Normal => (app.annotations_available() && app.has_view_annotation_history(true)) || (app.active_document_kind() == Some(crate::vault::VaultFileKind::Canvas) && crate::event::app_command_available(app, AppCommand::CanvasRedo)),
    }
}

fn can_highlight(app: &App) -> bool {
    app.can_highlight_selection()
}

/// The highlight under the cursor of whichever pane is in use.
pub fn annotation_under_cursor(app: &App) -> Option<AnnotationRef> {
    if !app.annotations_available() {
        return None;
    }
    match app.editor.mode {
        Mode::Edit => {
            let (row, col) = app.editor.cursor();
            app.annotation_at_source(row, col)
        }
        Mode::Normal => app.annotation_on_content_cursor(),
    }
}

fn can_comment(app: &App) -> bool {
    app.can_highlight_selection() || annotation_under_cursor(app).is_some()
}

fn can_remove_highlight(app: &App) -> bool {
    annotation_under_cursor(app).is_some()
}

fn is_view(app: &App) -> bool {
    normal(app)
}

fn is_edit(app: &App) -> bool {
    editing(app) && !app.state.config.editor.live_editor
}

fn is_live_edit(app: &App) -> bool {
    editing(app) && app.state.config.editor.live_editor
}

fn sidebar_shown(app: &App) -> bool {
    !app.state.sidebar_collapsed
}

fn outline_shown(app: &App) -> bool {
    !app.state.outline_collapsed
}

fn annotation_list_available(app: &App) -> bool {
    app.annotations_available()
}

fn frontmatter_shown(app: &App) -> bool {
    !app.document.frontmatter_hidden
}

fn floating_cursor_on(app: &App) -> bool {
    app.editor.floating_cursor_mode
}

fn word_wrap_on(app: &App) -> bool {
    app.state.config.editor.line_wrap
}

fn zen_on(app: &App) -> bool {
    app.state.zen_mode
}

fn can_go_back(app: &App) -> bool {
    normal(app) && app.can_navigate_back()
}

fn can_go_forward(app: &App) -> bool {
    normal(app) && app.can_navigate_forward()
}

/// A tab command can run here (in the editor too: the tab keys work there).
fn tab_command(command: AppCommand) -> fn(&App) -> bool {
    match command {
        AppCommand::CloseTab => |app| crate::event::app_command_available(app, AppCommand::CloseTab) && view_or_edit(app),
        AppCommand::NextTab => |app| crate::event::app_command_available(app, AppCommand::NextTab) && view_or_edit(app),
        AppCommand::PreviousTab => |app| crate::event::app_command_available(app, AppCommand::PreviousTab) && view_or_edit(app),
        _ => |app| crate::event::app_command_available(app, AppCommand::ReopenTab) && view_or_edit(app),
    }
}

fn tabs_on(app: &App) -> bool {
    app.tabs_enabled()
}

fn has_tabs(app: &App) -> bool {
    app.tabs_enabled() && !app.state.tabs.tabs.is_empty()
}

fn active_tab_pinned(app: &App) -> bool {
    app.state.tabs.tabs.get(app.state.tabs.active).is_some_and(|tab| tab.pinned)
}

fn has_notes(app: &App) -> bool {
    normal(app) && app.vault.sidebar_items.iter().any(|item| matches!(item.kind, SidebarItemKind::Note { .. }))
}

fn has_headings(app: &App) -> bool {
    normal(app) && !app.document.outline.is_empty()
}

/// A PDF is the open document (its Go menu items are enabled only then).
fn pdf_open(app: &App) -> bool {
    normal(app) && app.pdf_view().is_some_and(|view| view.pages > 0)
}

fn has_highlights(app: &App) -> bool {
    app.annotations_available() && !app.annotation_entries().is_empty()
}

fn has_recent(app: &App) -> bool {
    !recent_roots(&app.state.config).is_empty()
}

fn save_hint(app: &App) -> Option<String> {
    Some(if app.state.config.editor.mode == EditingMode::Standard { "Ctrl+S" } else { ":w" }.to_string())
}

fn undo_hint(app: &App) -> Option<String> {
    match (app.editor.mode, app.state.config.editor.mode) {
        (Mode::Normal, _) => app.state.keymap.primary_binding_label(AppCommand::CanvasUndo),
        (Mode::Edit, EditingMode::Standard) => Some("Ctrl+Z".to_string()),
        (Mode::Edit, _) => Some("u".to_string()),
    }
}

fn redo_hint(app: &App) -> Option<String> {
    match (app.editor.mode, app.state.config.editor.mode) {
        (Mode::Normal, _) => app.state.keymap.primary_binding_label(AppCommand::CanvasRedo),
        (Mode::Edit, EditingMode::Standard) => Some("Ctrl+Y".to_string()),
        (Mode::Edit, EditingMode::Vim) => Some("Ctrl+R".to_string()),
        (Mode::Edit, EditingMode::Helix) => Some("U".to_string()),
    }
}

/// The edit-mode shortcut of a clipboard item (only the standard editing mode has them).
fn standard_hint(key: &'static str, app: &App) -> Option<String> {
    (app.editor.mode == Mode::Edit && app.state.config.editor.mode == EditingMode::Standard).then(|| key.to_string())
}

fn cut_hint(app: &App) -> Option<String> {
    standard_hint("Ctrl+X", app)
}

fn copy_hint(app: &App) -> Option<String> {
    standard_hint("Ctrl+C", app)
}

fn paste_hint(app: &App) -> Option<String> {
    standard_hint("Ctrl+V", app)
}

fn select_all_hint(app: &App) -> Option<String> {
    standard_hint("Ctrl+A", app)
}

fn highlight_hint(app: &App) -> Option<String> {
    app.state.keymap.primary_binding_label(if app.editor.mode == Mode::Edit { AppCommand::EditorHighlightSelection } else { AppCommand::HighlightSelection })
}

fn comment_hint(app: &App) -> Option<String> {
    app.state.keymap.primary_binding_label(if app.editor.mode == Mode::Edit { AppCommand::EditorCommentSelection } else { AppCommand::CommentSelection })
}

fn find_hint(app: &App) -> Option<String> {
    app.state.keymap.primary_binding_label(AppCommand::FindInBuffer)
}

const FILE_MENU: &[Entry] = &[
    Entry::Item(Item::command("New Note", 'n', AppCommand::CreateDocument)),
    Entry::Item(Item::command("New Folder", 'f', AppCommand::CreateFolder)),
    Entry::Item(Item::run("New Design", 'd', MenuAction::NewDesign).visible(developer_mode).enabled(can_new_design).hint(Hint::None)),
    Entry::Separator,
    Entry::Item(Item::run("Open Folder…", 'o', MenuAction::OpenFolder).enabled(can_open_folder).hint(Hint::None)),
    Entry::Item(Item::submenu("Open Recent", 'r', Submenu::Recent).enabled(has_recent)),
    Entry::Separator,
    Entry::Item(Item::run("Save", 's', MenuAction::Save).enabled(can_save).hint(Hint::Dynamic(save_hint))),
    Entry::Item(Item::command("Close Tab", 'c', AppCommand::CloseTab).enabled(close_tab_enabled).visible(tabs_on)),
    Entry::Separator,
    Entry::Item(Item::command("Rename", 'a', AppCommand::RenameItem).enabled(can_rename)),
    Entry::Item(Item::command("Move (cut)", 'm', AppCommand::CutItem).enabled(can_move)),
    Entry::Item(Item::command("Paste", 'p', AppCommand::PasteItem).enabled(can_paste_moved)),
    Entry::Item(Item::command("Delete", 'l', AppCommand::DeleteItem).enabled(can_delete).danger()),
    Entry::Separator,
    Entry::Item(Item::command("Settings…", 'e', AppCommand::OpenSettingsMenu).enabled(always)),
    Entry::Separator,
    Entry::Item(Item::command("Quit", 'q', AppCommand::Quit)),
];

const EDIT_MENU: &[Entry] = &[
    Entry::Item(Item::run("Undo", 'u', MenuAction::Undo).enabled(can_undo).hint(Hint::Dynamic(undo_hint))),
    Entry::Item(Item::run("Redo", 'r', MenuAction::Redo).enabled(can_redo).hint(Hint::Dynamic(redo_hint))),
    Entry::Separator,
    Entry::Item(Item::run("Cut", 't', MenuAction::Cut).enabled(has_editor_selection).hint(Hint::Dynamic(cut_hint))),
    Entry::Item(Item::run("Copy", 'c', MenuAction::Copy).enabled(can_copy).hint(Hint::Dynamic(copy_hint))),
    Entry::Item(Item::run("Paste", 'p', MenuAction::Paste).enabled(can_paste).hint(Hint::Dynamic(paste_hint))),
    Entry::Item(Item::run("Select All", 'a', MenuAction::SelectAll).enabled(editable).hint(Hint::Dynamic(select_all_hint))),
    Entry::Separator,
    Entry::Item(Item::command("Find in Note…", 'f', AppCommand::FindInBuffer).enabled(view_or_edit).hint(Hint::Dynamic(find_hint))),
    Entry::Item(Item::command("Search Notes…", 's', AppCommand::OpenQuickSearch)),
    Entry::Separator,
    Entry::Item(Item::run("Highlight", 'h', MenuAction::Highlight).enabled(can_highlight).hint(Hint::Dynamic(highlight_hint))),
    Entry::Item(Item::submenu("Highlight Colour", 'o', Submenu::HighlightColours).enabled(can_highlight)),
    Entry::Item(Item::run("Comment…", 'm', MenuAction::Comment).enabled(can_comment).hint(Hint::Dynamic(comment_hint))),
    Entry::Item(Item::run("Remove Highlight", 'v', MenuAction::RemoveHighlight).enabled(can_remove_highlight).hint(Hint::None)),
];

const VIEW_MENU: &[Entry] = &[
    Entry::Item(Item::run("View", 'v', MenuAction::SetViewMode(ViewMode::View)).checked(is_view).enabled(always).hint(Hint::None)),
    Entry::Item(Item::run("Edit", 'e', MenuAction::SetViewMode(ViewMode::Edit)).checked(is_edit).enabled(can_edit_document).hint(Hint::Dynamic(edit_hint))),
    Entry::Item(Item::run("Live Edit", 'l', MenuAction::SetViewMode(ViewMode::LiveEdit)).checked(is_live_edit).enabled(can_edit_document).hint(Hint::None)),
    Entry::Separator,
    Entry::Item(Item::command("Sidebar", 's', AppCommand::ToggleSidebar).checked(sidebar_shown).enabled(view_or_edit)),
    Entry::Item(Item::command("Outline", 'o', AppCommand::ToggleOutline).checked(outline_shown).enabled(view_or_edit)),
    Entry::Item(Item::command("Highlights List", 'h', AppCommand::ToggleAnnotations).checked(|app| app.annotation_list_shown()).enabled(annotation_list_available)),
    Entry::Item(Item::command("Zen Mode", 'z', AppCommand::ToggleZen).checked(zen_on)),
    Entry::Item(Item::command("Pin Tab", 'i', AppCommand::PinTab).checked(active_tab_pinned).enabled(has_tabs).visible(tabs_on)),
    Entry::Separator,
    Entry::Item(Item::command("Frontmatter", 'r', AppCommand::ToggleFrontmatter).checked(frontmatter_shown).enabled(viewing_note)),
    Entry::Item(Item::command("Floating Cursor", 'c', AppCommand::ToggleFloatingCursor).checked(floating_cursor_on).enabled(viewing_note)),
    Entry::Item(Item::command("Fold All", 'f', AppCommand::FoldAll).enabled(viewing_note)),
    Entry::Item(Item::command("Unfold All", 'u', AppCommand::UnfoldAll).enabled(viewing_note)),
    Entry::Item(Item::run("Word Wrap", 'w', MenuAction::ToggleWordWrap).checked(word_wrap_on).enabled(view_or_edit).hint(Hint::None)),
    Entry::Separator,
    Entry::Item(Item::submenu("Editing Mode", 'm', Submenu::EditingModes).enabled(view_or_edit)),
    Entry::Item(Item::submenu("Theme", 't', Submenu::Themes).enabled(view_or_edit)),
    Entry::Item(Item::submenu("Options", 'p', Submenu::Options).enabled(view_or_edit)),
];

fn edit_hint(app: &App) -> Option<String> {
    app.state.keymap.primary_binding_label(AppCommand::EditNote)
}

fn next_tab_enabled(app: &App) -> bool {
    tab_command(AppCommand::NextTab)(app)
}

fn previous_tab_enabled(app: &App) -> bool {
    tab_command(AppCommand::PreviousTab)(app)
}

fn reopen_tab_enabled(app: &App) -> bool {
    tab_command(AppCommand::ReopenTab)(app)
}

fn close_tab_enabled(app: &App) -> bool {
    tab_command(AppCommand::CloseTab)(app)
}

const GO_MENU: &[Entry] = &[
    Entry::Item(Item::command("Back", 'b', AppCommand::HistoryBack).enabled(can_go_back)),
    Entry::Item(Item::command("Forward", 'f', AppCommand::HistoryForward).enabled(can_go_forward)),
    Entry::Separator,
    Entry::Item(Item::command("Next Tab", 'x', AppCommand::NextTab).enabled(next_tab_enabled).visible(tabs_on)),
    Entry::Item(Item::command("Previous Tab", 'e', AppCommand::PreviousTab).enabled(previous_tab_enabled).visible(tabs_on)),
    Entry::Item(Item::command("Reopen Closed Tab", 'c', AppCommand::ReopenTab).enabled(reopen_tab_enabled).visible(tabs_on)),
    Entry::Item(Item::submenu("Open Tabs", 'o', Submenu::Tabs).enabled(has_tabs).visible(tabs_on)),
    Entry::Separator,
    Entry::Item(Item::run("Next Note", 'n', MenuAction::NextNote).enabled(has_notes).hint(Hint::None)),
    Entry::Item(Item::run("Previous Note", 'p', MenuAction::PreviousNote).enabled(has_notes).hint(Hint::None)),
    Entry::Item(Item::run("Go to Heading", 'h', MenuAction::GoToHeading).enabled(has_headings).hint(Hint::None)),
    Entry::Item(Item::run("Next Page", 'a', MenuAction::PdfPage(1)).enabled(pdf_open).hint(Hint::Fixed("l"))),
    Entry::Item(Item::run("Previous Page", 'i', MenuAction::PdfPage(-1)).enabled(pdf_open).hint(Hint::Fixed("h"))),
    Entry::Item(Item::run("Go to Page", 'g', MenuAction::PdfGoToPage).enabled(pdf_open).hint(Hint::Fixed("0-9"))),
    Entry::Separator,
    Entry::Item(Item::run("Next Highlight", 'l', MenuAction::NextHighlight).enabled(has_highlights).hint(Hint::None)),
    Entry::Item(Item::run("Previous Highlight", 'v', MenuAction::PreviousHighlight).enabled(has_highlights).hint(Hint::None)),
    Entry::Separator,
    Entry::Item(Item::command("Today's Journal", 'j', AppCommand::OpenJournal)),
    Entry::Item(Item::command("Graph View", 'r', AppCommand::OpenGraph)),
    Entry::Item(Item::command("Task View", 't', AppCommand::OpenTaskView)),
];

const HELP_MENU: &[Entry] = &[
    Entry::Item(Item::command("Keyboard Shortcuts", 'k', AppCommand::ShowHelp).enabled(always)),
    Entry::Item(Item::command("What's New", 'w', AppCommand::ShowChangelog)),
    Entry::Separator,
    Entry::Item(Item::run("About ekphos", 'a', MenuAction::About).enabled(always).hint(Hint::None)),
];

/// The bar, left to right.
pub const MENUS: &[MenuDef] = &[
    MenuDef { title: "File", mnemonic: 'f', entries: FILE_MENU },
    MenuDef { title: "Edit", mnemonic: 'e', entries: EDIT_MENU },
    MenuDef { title: "View", mnemonic: 'v', entries: VIEW_MENU },
    MenuDef { title: "Go", mnemonic: 'g', entries: GO_MENU },
    MenuDef { title: "Help", mnemonic: 'h', entries: HELP_MENU },
];

/// The label of the live editor in [`SETTINGS_ENTRIES`]; View's mode group covers it, so Options leaves it out.
const LIVE_EDITOR_LABEL: &str = "Live editor";

/// The recent file tree roots that still exist and are not the current one, most recent first.
pub fn recent_roots(config: &crate::config::Config) -> Vec<String> {
    let current = config.notes_path();
    config.recent_dirs.iter().filter(|dir| std::path::Path::new(dir.as_str()).is_dir() && std::path::Path::new(dir.as_str()) != current).cloned().collect()
}

/// Every theme the theme selector offers.
pub fn theme_names(config_dir: &std::path::Path) -> Vec<String> {
    ThemeFile::list_available_in(&Config::themes_dir_in(config_dir)).into_iter().map(|entry| entry.name).collect()
}

/// One displayed row of an open menu level: how to draw it and what it does.
#[derive(Debug, Clone)]
pub struct MenuRow {
    pub row: DropdownRow,
    pub action: Option<MenuAction>,
    pub submenu: Option<Submenu>,
    /// The letter that chooses this row from the keyboard.
    pub mnemonic: Option<char>,
}

impl MenuRow {
    fn separator() -> Self {
        Self { row: DropdownRow::separator(), action: None, submenu: None, mnemonic: None }
    }
}

/// The index (in characters) of the first letter of `label` equal to `mnemonic`, ignoring case.
fn mnemonic_index(label: &str, mnemonic: char) -> Option<usize> {
    label.chars().position(|character| character.eq_ignore_ascii_case(&mnemonic))
}

/// One open dropdown of the bar (the menu itself, or a submenu of it).
#[derive(Debug, Clone, Default)]
pub struct MenuLevel {
    /// The highlighted row (index into the level's rows).
    pub selected: Option<usize>,
    /// How many rows are scrolled off the top of a popup that does not fit the screen.
    pub scroll: usize,
    /// The popup's rect, border included, clamped to the screen.
    pub area: Rect,
    /// The rows drawn in the popup: `(row index, rect)`.
    pub rects: Vec<(usize, Rect)>,
}

#[derive(Debug, Clone)]
pub struct OpenMenu {
    /// Index into [`MENUS`].
    pub menu: usize,
    /// `levels[0]` is the menu; every further level is the submenu of the row selected one level up.
    pub levels: Vec<MenuLevel>,
}

#[derive(Debug, Clone, Default)]
pub struct MenuBarState {
    pub open: Option<OpenMenu>,
    /// Where each title is drawn (written by [`App::relayout_menu_bar`]).
    pub title_rects: Vec<Rect>,
    /// A menu item asked to quit; the event loop ends after the event that set it.
    pub quit_requested: bool,
}

impl MenuBarState {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The title under `(column, row)`.
    pub fn title_at(&self, column: u16, row: u16) -> Option<usize> {
        let pointer = ratatui::layout::Position::new(column, row);
        self.title_rects.iter().position(|rect| rect.contains(pointer))
    }

    /// The `(level, row)` under `(column, row)`; the deepest (topmost) level wins where popups overlap.
    pub fn row_at(&self, column: u16, row: u16) -> Option<(usize, usize)> {
        let pointer = ratatui::layout::Position::new(column, row);
        let open = self.open.as_ref()?;
        open.levels.iter().enumerate().rev().find_map(|(level, state)| state.rects.iter().find(|(_, rect)| rect.contains(pointer)).map(|(index, _)| (level, *index)))
    }

    /// Whether `(column, row)` is on a popup (its border or rows).
    pub fn popup_contains(&self, column: u16, row: u16) -> bool {
        let pointer = ratatui::layout::Position::new(column, row);
        self.open.as_ref().is_some_and(|open| open.levels.iter().any(|level| level.area.contains(pointer)))
    }
}

/// Where the menu `title` drops down: below the bar, shifted left if it would run off the screen.
fn place_under_title(title: Rect, size: (u16, u16), screen: Rect) -> Rect {
    let top = title.y + 1;
    let width = size.0.min(screen.width);
    let x = title.x.min(screen.right().saturating_sub(width)).max(screen.x);
    let height = size.1.min(screen.bottom().saturating_sub(top));
    Rect::new(x, top, width, height)
}

/// Where a submenu of `row` opens: beside its parent popup (on the left when there is no room on the right),
/// its first row level with `row`, kept below the bar and inside the screen.
fn place_beside(parent: Rect, row: Rect, size: (u16, u16), screen: Rect) -> Rect {
    let width = size.0.min(screen.width);
    let x = if parent.right() + width <= screen.right() {
        parent.right()
    } else if parent.x >= screen.x + width {
        parent.x - width
    } else {
        screen.right().saturating_sub(width).max(screen.x)
    };
    let top_limit = screen.y + 1;
    let y = row.y.saturating_sub(1).min(screen.bottom().saturating_sub(size.1)).max(top_limit);
    let height = size.1.min(screen.bottom().saturating_sub(y));
    Rect::new(x, y, width, height)
}

impl App {
    /// Whether the bar is drawn: switched on in `[ui]` and not hidden by zen mode.
    pub fn menu_bar_visible(&self) -> bool {
        self.state.config.ui.menu_bar && !self.state.zen_mode
    }

    /// The rows of `entries` as they are right now: hidden items left out, separators tidied (none first, last or
    /// doubled), disabled items dimmed, hints read from the keymap.
    fn build_rows(&self, entries: &'static [Entry]) -> Vec<MenuRow> {
        let mut rows: Vec<MenuRow> = Vec::new();
        for entry in entries {
            match entry {
                Entry::Separator => {
                    if rows.last().is_some_and(|row| row.row.kind != RowKind::Separator) {
                        rows.push(MenuRow::separator());
                    }
                }
                Entry::Item(item) => {
                    if item.visible.is_some_and(|visible| !visible(self)) {
                        continue;
                    }
                    rows.push(self.item_row(item));
                }
            }
        }
        while rows.last().is_some_and(|row| row.row.kind == RowKind::Separator) {
            rows.pop();
        }
        rows
    }

    fn item_row(&self, item: &Item) -> MenuRow {
        let enabled = match (item.enabled, item.what) {
            (Some(predicate), _) => predicate(self),
            (None, What::Run(MenuAction::Command(command))) => normal(self) && crate::event::app_command_available(self, command),
            (None, _) => true,
        };
        let hint = match (item.hint, item.what) {
            (Hint::Fixed(text), _) => Some(text.to_string()),
            (Hint::Dynamic(hint), _) => hint(self),
            (Hint::Auto, What::Run(MenuAction::Command(command))) => self.state.keymap.primary_binding_label(command),
            _ => None,
        };
        let (kind, action, submenu) = match item.what {
            What::Run(action) => (RowKind::Item, Some(action), None),
            What::Open(submenu) => (RowKind::Submenu, None, Some(submenu)),
        };
        let row = DropdownRow { label: item.label.to_string(), hint, kind, enabled, checked: item.checked.map(|checked| checked(self)), mnemonic: mnemonic_index(item.label, item.mnemonic), swatch: None, danger: item.danger };
        MenuRow { row, action, submenu, mnemonic: Some(item.mnemonic) }
    }

    /// The rows of a submenu.
    fn submenu_rows(&self, submenu: Submenu) -> Vec<MenuRow> {
        let plain = |label: String, mnemonic: Option<char>, action: MenuAction, enabled: bool, checked: Option<bool>, swatch: Option<HighlightColor>| {
            let index = mnemonic.and_then(|mnemonic| mnemonic_index(&label, mnemonic));
            MenuRow { row: DropdownRow { label, hint: None, kind: RowKind::Item, enabled, checked, mnemonic: index, swatch, danger: false }, action: Some(action), submenu: None, mnemonic }
        };
        match submenu {
            Submenu::Fixed(entries) => self.build_rows(entries),
            Submenu::HighlightColours => {
                let enabled = self.can_highlight_selection();
                HighlightColor::ALL.into_iter().map(|color| plain(color.name().to_string(), Some(if color == HighlightColor::Purple { 'u' } else { color.name().chars().next().unwrap_or(' ') }), MenuAction::HighlightColor(color), enabled, None, Some(color))).collect()
            }
            Submenu::Options => SETTINGS_ENTRIES.iter().enumerate().filter(|(_, entry)| entry.label != LIVE_EDITOR_LABEL).map(|(index, entry)| plain(entry.label.to_string(), entry.label.chars().next(), MenuAction::ToggleSetting(index), true, Some((entry.checked)(self)), None)).collect(),
            Submenu::EditingModes => [EditingMode::Standard, EditingMode::Vim, EditingMode::Helix].into_iter().map(|mode| plain(mode.display_name().to_string(), mode.display_name().chars().next(), MenuAction::SetEditingMode(mode), true, Some(self.state.config.editor.mode == mode), None)).collect(),
            Submenu::Themes => theme_names(&self.dependencies.config_dir).into_iter().enumerate().map(|(index, name)| plain(name.clone(), None, MenuAction::SetTheme(index), true, Some(name == self.state.config.theme), None)).collect(),
            Submenu::Tabs => (0..self.state.tabs.tabs.len()).map(|index| plain(self.tab_title(index), None, MenuAction::GoToTab(index), true, Some(index == self.state.tabs.active), None)).collect(),
            Submenu::Recent => {
                let recent = recent_roots(&self.state.config);
                if recent.is_empty() {
                    return vec![plain("No recent folders".to_string(), None, MenuAction::OpenRecent(0), false, None, None)];
                }
                recent.iter().enumerate().map(|(index, dir)| plain(dir_display_name(std::path::Path::new(dir)), None, MenuAction::OpenRecent(index), true, None, None)).collect()
            }
        }
    }

    /// The rows of menu `menu` after following `path` into submenus (`path[k]` is the row opened at level `k`).
    pub fn menu_rows_at(&self, menu: usize, path: &[usize]) -> Vec<MenuRow> {
        let Some(definition) = MENUS.get(menu) else { return Vec::new() };
        let mut rows = self.build_rows(definition.entries);
        for &index in path {
            let Some(submenu) = rows.get(index).and_then(|row| row.submenu) else { return Vec::new() };
            rows = self.submenu_rows(submenu);
        }
        rows
    }

    /// The rows of the deepest open level.
    pub fn open_menu_rows(&self) -> Vec<MenuRow> {
        let Some(open) = self.state.menu_bar.open.as_ref() else { return Vec::new() };
        let path: Vec<usize> = open.levels[..open.levels.len() - 1].iter().filter_map(|level| level.selected).collect();
        self.menu_rows_at(open.menu, &path)
    }

    /// Recompute the title rects and the geometry of every open popup from the state and the screen. Called after
    /// every change to the open menu and every frame, so hit-testing never reads stale rects.
    pub fn relayout_menu_bar(&mut self) {
        let screen = self.state.screen_area;
        let mut x = screen.x;
        let mut titles = Vec::with_capacity(MENUS.len());
        for definition in MENUS {
            let width = (UnicodeWidthStr::width(definition.title) + 2) as u16;
            let available = screen.right().saturating_sub(x);
            titles.push(Rect::new(x, screen.y, width.min(available), 1));
            x = x.saturating_add(width);
        }
        self.state.menu_bar.title_rects = titles;
        let Some(mut open) = self.state.menu_bar.open.take() else { return };
        let mut path: Vec<usize> = Vec::new();
        let mut parent: Option<(Rect, Rect)> = None;
        for depth in 0..open.levels.len() {
            let rows = self.menu_rows_at(open.menu, &path);
            let dropdown_rows: Vec<DropdownRow> = rows.iter().map(|row| row.row.clone()).collect();
            let size = dropdown_size(&dropdown_rows);
            let area = match parent {
                None => place_under_title(self.state.menu_bar.title_rects[open.menu], size, screen),
                Some((parent_area, parent_row)) => place_beside(parent_area, parent_row, size, screen),
            };
            let level = &mut open.levels[depth];
            level.scroll = level.scroll.min(rows.len().saturating_sub(visible_rows(area)));
            level.area = area;
            level.rects = row_rects(area, rows.len(), level.scroll);
            parent = None;
            if let Some(selected) = level.selected {
                path.push(selected);
                let row_rect = level.rects.iter().find(|(index, _)| *index == selected).map(|(_, rect)| *rect).unwrap_or_else(|| Rect::new(area.x + 1, area.y + 1, area.width.saturating_sub(2), 1));
                parent = Some((area, row_rect));
            }
        }
        self.state.menu_bar.open = Some(open);
    }

    /// The first row at or after `from` (stepping by `step`, wrapping) that can be chosen.
    fn next_selectable(rows: &[MenuRow], from: isize, step: isize) -> Option<usize> {
        let len = rows.len() as isize;
        (1..=len).map(|offset| (from + step * offset).rem_euclid(len)).find(|&index| rows[index as usize].row.is_selectable()).map(|index| index as usize)
    }

    /// Open menu `menu` with its first choosable row highlighted (the keyboard's way in).
    pub fn open_menu(&mut self, menu: usize) {
        if menu >= MENUS.len() {
            return;
        }
        let rows = self.menu_rows_at(menu, &[]);
        let selected = Self::next_selectable(&rows, -1, 1);
        self.state.menu_bar.open = Some(OpenMenu { menu, levels: vec![MenuLevel { selected, ..Default::default() }] });
        self.relayout_menu_bar();
    }

    /// Open menu `menu` for the pointer: nothing highlighted until the pointer is over a row.
    pub fn open_menu_for_pointer(&mut self, menu: usize) {
        if menu >= MENUS.len() {
            return;
        }
        self.state.menu_bar.open = Some(OpenMenu { menu, levels: vec![MenuLevel::default()] });
        self.relayout_menu_bar();
    }

    pub fn close_menu_bar(&mut self) {
        self.state.menu_bar.open = None;
    }

    /// Alt+letter: the menu whose mnemonic is `letter`.
    pub fn menu_for_mnemonic(letter: char) -> Option<usize> {
        MENUS.iter().position(|definition| definition.mnemonic.eq_ignore_ascii_case(&letter))
    }

    /// Move to the neighbouring menu (wrapping), keeping the bar open.
    pub fn menu_switch(&mut self, delta: isize) {
        let Some(current) = self.state.menu_bar.open.as_ref().map(|open| open.menu) else { return };
        self.open_menu((current as isize + delta).rem_euclid(MENUS.len() as isize) as usize);
    }

    /// Keep the highlighted row of level `depth` inside its popup.
    fn menu_keep_visible(&mut self, depth: usize) {
        let Some(open) = self.state.menu_bar.open.as_mut() else { return };
        let Some(level) = open.levels.get_mut(depth) else { return };
        let visible = visible_rows(level.area).max(1);
        if let Some(selected) = level.selected {
            if selected < level.scroll {
                level.scroll = selected;
            } else if selected >= level.scroll + visible {
                level.scroll = selected + 1 - visible;
            }
        }
    }

    /// Move the highlight of the deepest level to the next (or previous) row that can be chosen, wrapping.
    pub fn menu_move(&mut self, delta: isize) {
        let rows = self.open_menu_rows();
        let Some(open) = self.state.menu_bar.open.as_mut() else { return };
        let depth = open.levels.len() - 1;
        let from = open.levels[depth].selected.map_or(if delta > 0 { -1 } else { rows.len() as isize }, |selected| selected as isize);
        if let Some(next) = Self::next_selectable(&rows, from, delta.signum()) {
            open.levels[depth].selected = Some(next);
        }
        self.menu_keep_visible(depth);
        self.relayout_menu_bar();
    }

    /// Highlight the first (or last) row that can be chosen in the deepest level.
    pub fn menu_move_to_edge(&mut self, last: bool) {
        let rows = self.open_menu_rows();
        let Some(open) = self.state.menu_bar.open.as_mut() else { return };
        let depth = open.levels.len() - 1;
        let target = if last { Self::next_selectable(&rows, 0, -1) } else { Self::next_selectable(&rows, -1, 1) };
        open.levels[depth].selected = target;
        self.menu_keep_visible(depth);
        self.relayout_menu_bar();
    }

    /// Open the submenu of the highlighted row (highlighting its first choosable row). False when the row has none.
    pub fn menu_enter_submenu(&mut self) -> bool {
        let rows = self.open_menu_rows();
        let Some(open) = self.state.menu_bar.open.as_ref() else { return false };
        let Some(selected) = open.levels.last().and_then(|level| level.selected) else { return false };
        let Some(row) = rows.get(selected).filter(|row| row.row.enabled) else { return false };
        let Some(submenu) = row.submenu else { return false };
        let inner = self.submenu_rows(submenu);
        let first = Self::next_selectable(&inner, -1, 1);
        if let Some(open) = self.state.menu_bar.open.as_mut() {
            open.levels.push(MenuLevel { selected: first, ..Default::default() });
        }
        self.relayout_menu_bar();
        true
    }

    /// Close the deepest submenu, or the whole menu from its first level.
    pub fn menu_back(&mut self) {
        let Some(open) = self.state.menu_bar.open.as_mut() else { return };
        if open.levels.len() > 1 {
            open.levels.pop();
            self.relayout_menu_bar();
        } else {
            self.close_menu_bar();
        }
    }

    /// The pointer is over row `row` of level `depth`: highlight it and show or hide submenus to match. Rows that
    /// cannot be chosen are ignored.
    pub fn menu_hover(&mut self, depth: usize, row: usize) {
        let Some(open) = self.state.menu_bar.open.as_ref() else { return };
        if depth >= open.levels.len() {
            return;
        }
        let path: Vec<usize> = open.levels[..depth].iter().filter_map(|level| level.selected).collect();
        let rows = self.menu_rows_at(open.menu, &path);
        let Some(target) = rows.get(row).filter(|target| target.row.is_selectable()) else { return };
        let submenu = target.submenu;
        if open.levels[depth].selected == Some(row) && (open.levels.len() == depth + 1) == submenu.is_none() {
            return;
        }
        if let Some(open) = self.state.menu_bar.open.as_mut() {
            open.levels.truncate(depth + 1);
            open.levels[depth].selected = Some(row);
            if submenu.is_some() {
                open.levels.push(MenuLevel::default());
            }
        }
        self.relayout_menu_bar();
    }

    /// Choose the highlighted row of the deepest level: a submenu opens, an item closes the menu and is returned.
    pub fn menu_activate(&mut self) -> Option<MenuAction> {
        let rows = self.open_menu_rows();
        let selected = self.state.menu_bar.open.as_ref()?.levels.last()?.selected?;
        self.menu_activate_row(&rows, selected)
    }

    /// Choose row `index` of the deepest level (a click, Enter or a mnemonic).
    pub fn menu_choose(&mut self, depth: usize, index: usize) -> Option<MenuAction> {
        let open = self.state.menu_bar.open.as_mut()?;
        open.levels.truncate(depth + 1);
        open.levels.get_mut(depth)?.selected = Some(index);
        let rows = self.open_menu_rows();
        self.menu_activate_row(&rows, index)
    }

    fn menu_activate_row(&mut self, rows: &[MenuRow], index: usize) -> Option<MenuAction> {
        let row = rows.get(index).filter(|row| row.row.is_selectable())?;
        if row.submenu.is_some() {
            self.menu_enter_submenu();
            return None;
        }
        let action = row.action?;
        self.close_menu_bar();
        Some(action)
    }

    /// A letter typed while a menu is open: choose the row of the deepest level with that mnemonic.
    pub fn menu_choose_by_mnemonic(&mut self, letter: char) -> Option<MenuAction> {
        let rows = self.open_menu_rows();
        let index = rows.iter().position(|row| row.row.is_selectable() && row.mnemonic.is_some_and(|mnemonic| mnemonic.eq_ignore_ascii_case(&letter)))?;
        let depth = self.state.menu_bar.open.as_ref()?.levels.len() - 1;
        self.menu_choose(depth, index)
    }

    /// Scroll the popup of level `depth` by `delta` rows (the wheel).
    pub fn menu_scroll(&mut self, depth: usize, delta: isize) {
        if let Some(level) = self.state.menu_bar.open.as_mut().and_then(|open| open.levels.get_mut(depth)) {
            level.scroll = (level.scroll as isize + delta).max(0) as usize;
        }
        self.relayout_menu_bar();
    }

    /// The recent folder `index` of the Open Recent submenu.
    pub fn recent_root_at(&self, index: usize) -> Option<PathBuf> {
        recent_roots(&self.state.config).into_iter().nth(index).map(PathBuf::from)
    }

    /// Switch to theme `index` of the Theme submenu.
    pub fn set_theme_at(&mut self, index: usize) {
        if let Some(name) = theme_names(&self.dependencies.config_dir).into_iter().nth(index) {
            self.set_theme(&name);
        }
    }

    /// Open the menu bar on File (F10).
    pub fn open_menu_bar(&mut self) {
        self.state.context_menu = None;
        self.open_menu(0);
    }

    /// Flip word wrap in the editors and persist it.
    pub fn toggle_line_wrap(&mut self) {
        self.state.config.editor.line_wrap = !self.state.config.editor.line_wrap;
        self.editor.set_line_wrap(self.state.config.editor.line_wrap);
        if let Err(error) = self.state.config.save_to_dir(&self.dependencies.config_dir) {
            self.show_error_toast(format!("Could not save the word wrap setting: {error}"));
        }
    }

    /// Switch to theme `name`, apply it everywhere and persist it.
    pub fn set_theme(&mut self, name: &str) {
        self.state.config.theme = name.to_string();
        self.apply_theme_named(name);
        if let Err(error) = self.state.config.save_to_dir(&self.dependencies.config_dir) {
            self.show_error_toast(format!("Could not save the theme: {error}"));
        }
        self.show_toast(format!("Theme: {name}"), ToastKind::Info);
    }

    /// Open the note `delta` notes after (or before) the selected one in the file tree, wrapping; folders are skipped.
    pub fn step_note(&mut self, delta: isize) {
        let rows: Vec<usize> = self.vault.sidebar_items.iter().enumerate().filter(|(_, item)| matches!(item.kind, SidebarItemKind::Note { .. })).map(|(index, _)| index).collect();
        if rows.is_empty() {
            return;
        }
        let selected = self.vault.selected_sidebar_index;
        let target = if delta > 0 { rows.iter().copied().find(|index| *index > selected).unwrap_or(rows[0]) } else { rows.iter().rev().copied().find(|index| *index < selected).unwrap_or(rows[rows.len() - 1]) };
        self.select_sidebar_row(target);
    }

    /// Jump to the next (or previous) highlight after the cursor's line, wrapping.
    pub fn step_highlight(&mut self, delta: isize) {
        let entries = self.annotation_entries();
        if entries.is_empty() {
            return;
        }
        let line = if self.editor.mode == Mode::Edit { self.editor.cursor().0 } else { self.document.content_items.get(self.document.content_cursor).map_or(0, ContentItem::source_line) };
        let target = if delta > 0 { entries.iter().position(|entry| entry.annotation.line > line).unwrap_or(0) } else { entries.iter().rposition(|entry| entry.annotation.line < line).unwrap_or(entries.len() - 1) };
        self.jump_to_annotation(target);
    }

    /// Focus the outline so the next heading can be picked (expanding it when it is collapsed).
    pub fn focus_outline_for_heading(&mut self) {
        if self.is_outline_minimized() {
            self.toggle_outline_collapsed();
        }
        if self.document.annotations.list_open {
            self.toggle_annotation_list();
        }
        if self.document.outline_state.selected().is_none() && !self.document.outline.is_empty() {
            self.document.outline_state.select(Some(0));
        }
        self.state.focus = Focus::Outline;
    }
}
