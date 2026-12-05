//! The one registry of everything on screen that reacts to the mouse.
//!
//! Every frame, after all widgets drew, [`build`] re-registers the screen rect of each clickable thing, bottom to
//! top (sidebar rows and icons, outline rows, note items, footer buttons, the settings drop-up, pickers, task rows,
//! context-menu items, ...). A pointer position then resolves to the topmost [`Target`] under it with [`hit`]: the
//! last region registered wins, and a [`Target::Backdrop`] registered by a modal hides everything beneath it.
//!
//! The same lookup answers three questions: which pointer shape to show ([`pointer_shape_at`], OSC 22), what a
//! right-click should offer (`App::context_target_at`), and, for the sidebar and outline, which row a click lands
//! on. Rows of the rendered note are registered per item; what is under the pointer *inside* an item (a link, the
//! task checkbox, a heading) is resolved on demand by [`content_hit_at`] because it depends on text wrapping.
use ratatui::layout::{Position, Rect};
use ratatui_interact::traits::ClickRegionRegistry;

use crate::app::{App, CanvasMenuAction, CanvasOverlay, CanvasResizeHandle, ContentItem, DialogState, FooterButton, Mode, SearchPickerState, TaskFilterKind, ToolbarAction, WikiLinkInfo};
use crate::canvas::CanvasSide;
use crate::pointer::PointerShape;
use crate::vault::VaultFileKind;

/// Something on screen that reacts to the mouse.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// A visible sidebar row (index into `vault.sidebar_items`).
    SidebarItem(usize),
    /// An item of the file tree toolbar row (also the expand button on the collapsed rail).
    Toolbar(ToolbarAction),
    /// A row of the toolbar's directory drop-down (index into `toolbar.dropdown_entries`).
    ToolbarDropdownItem(usize),
    /// The directory drop-down's border and separator.
    ToolbarDropdown,
    /// The sidebar panel where no row is.
    SidebarBlank,
    /// A visible outline row (index into `document.outline`).
    OutlineItem(usize),
    /// The outline panel where no row is.
    OutlineBlank,
    /// A visible item of the rendered note (index into `document.content_items`); see [`content_hit_at`].
    ContentItem(usize),
    /// The rendered note's panel where no item is.
    ContentBlank,
    /// A thumbnail inside a rendered item.
    InlineImage { item: usize, selection: usize },
    /// The comment marker after a commented highlight, in the note or (with `editor`) the live editor.
    CommentMarker { editor: bool },
    /// A row of the highlights list in the outline pane (index into `App::annotation_entries`).
    AnnotationRow(usize),
    /// The open comment popover.
    AnnotationPopover,
    /// The text editor.
    Editor,
    FooterButton(FooterButton),
    SettingsRow(usize),
    /// The settings drop-up's border and padding.
    SettingsMenu,
    ChangelogLink(usize),
    SearchPickerRow(usize),
    /// The search picker's popup where no result is.
    SearchPicker,
    ThemeRow(usize),
    TaskFilter(TaskFilterKind),
    TaskRow(usize),
    TaskCheckbox(usize),
    BaseColumnLeft,
    BaseColumnRight,
    BaseRow(usize),
    /// The cells of the open spreadsheet.
    SheetCell,
    /// A sheet tab of the open spreadsheet (index into its sheets).
    SheetTab(usize),
    CanvasNode(usize),
    CanvasHandle(CanvasSide),
    CanvasResize(CanvasResizeHandle),
    CanvasShortcutToggle,
    CanvasMenuItem(CanvasMenuAction),
    CanvasPickerResult(usize),
    /// A context-menu item (index into the open menu's items).
    ContextItem(usize),
    /// The context menu's border.
    ContextMenu,
    /// A title of the menu bar (index into `app::MENUS`).
    MenuTitle(usize),
    /// A row of an open menu-bar dropdown: `level` 0 is the menu, deeper levels its submenus.
    MenuRow { level: usize, row: usize },
    /// An open menu-bar dropdown's border.
    MenuPopup,
    /// The OK button of the properties dialog.
    PropertiesClose,
    /// A tab of the tab bar (index into `tabs.tabs`).
    Tab(usize),
    /// The close button of a tab, or the pin of a pinned tab.
    TabClose(usize),
    /// An arrow of the tab bar that scrolls hidden tabs into view: -1 left, 1 right.
    TabScroll(i8),
    /// The tab bar where no tab is.
    TabBar,
    /// A tool-strip button of the design editor.
    DesignStripButton(crate::app::DesignStripButton),
    /// The design drawing surface.
    DesignCanvas,
    /// A modal is open: nothing registered beneath this reacts.
    Backdrop,
}

impl Target {
    /// The pointer shape over this target. Rows of the rendered note answer through [`content_hit_at`] instead
    /// (see [`pointer_shape_at`]); they report the I-beam here because most of a note is prose.
    pub fn pointer_shape(&self) -> PointerShape {
        match self {
            Self::SidebarItem(_)
            | Self::Toolbar(_)
            | Self::ToolbarDropdownItem(_)
            | Self::OutlineItem(_)
            | Self::InlineImage { .. }
            | Self::CommentMarker { .. }
            | Self::AnnotationRow(_)
            | Self::FooterButton(_)
            | Self::SettingsRow(_)
            | Self::ChangelogLink(_)
            | Self::SearchPickerRow(_)
            | Self::ThemeRow(_)
            | Self::TaskFilter(_)
            | Self::TaskRow(_)
            | Self::TaskCheckbox(_)
            | Self::BaseColumnLeft
            | Self::BaseColumnRight
            | Self::BaseRow(_)
            | Self::SheetTab(_)
            | Self::CanvasNode(_)
            | Self::CanvasHandle(_)
            | Self::CanvasResize(_)
            | Self::CanvasShortcutToggle
            | Self::CanvasMenuItem(_)
            | Self::CanvasPickerResult(_)
            | Self::ContextItem(_)
            | Self::MenuTitle(_)
            | Self::MenuRow { .. }
            | Self::DesignStripButton(_)
            | Self::Tab(_)
            | Self::TabClose(_)
            | Self::TabScroll(_)
            | Self::PropertiesClose => PointerShape::Pointer,
            Self::DesignCanvas => PointerShape::Crosshair,
            Self::Editor | Self::ContentItem(_) => PointerShape::Text,
            Self::SidebarBlank | Self::OutlineBlank | Self::ContentBlank | Self::SheetCell | Self::ToolbarDropdown | Self::SettingsMenu | Self::SearchPicker | Self::ContextMenu | Self::MenuPopup | Self::AnnotationPopover | Self::TabBar | Self::Backdrop => PointerShape::Default,
        }
    }
}

/// The registered regions of the last frame.
#[derive(Default)]
pub struct ClickRegions {
    registry: ClickRegionRegistry<Target>,
}

impl ClickRegions {
    pub fn clear(&mut self) {
        self.registry.clear();
    }

    /// Register `area` as `target`. Empty rects are ignored. Later registrations sit on top of earlier ones.
    pub fn register(&mut self, area: Rect, target: Target) {
        if area.width > 0 && area.height > 0 {
            self.registry.register(area, target);
        }
    }

    /// The topmost target under the cell `(column, row)`.
    pub fn hit(&self, column: u16, row: u16) -> Option<&Target> {
        self.registry.regions().iter().rev().find(|region| region.contains(column, row)).map(|region| &region.data)
    }

    /// The rect of the first region whose target equals `target`.
    pub fn area_of(&self, target: &Target) -> Option<Rect> {
        self.registry.regions().iter().find(|region| &region.data == target).map(|region| region.area)
    }

    pub fn len(&self) -> usize {
        self.registry.len()
    }

    pub fn is_empty(&self) -> bool {
        self.registry.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (Rect, &Target)> {
        self.registry.regions().iter().map(|region| (region.area, &region.data))
    }
}

/// What the pointer is over inside the rendered note.
#[derive(Debug, Clone, PartialEq)]
pub enum ContentHit {
    /// The `[ ]` of a task.
    Task { item: usize },
    Link { item: usize, url: String },
    Wiki { item: usize, link: WikiLinkInfo },
    /// A thumbnail; `selection` is its index among the item's `[`/`]` targets.
    InlineImage { item: usize, selection: usize },
    Image { item: usize, path: String },
    Diagram { item: usize },
    /// A heading, a foldable callout or a `<details>` block.
    Fold { item: usize },
    /// Anything else: text that reacts to nothing.
    Prose { item: usize },
}

impl ContentHit {
    pub fn item(&self) -> usize {
        match self {
            Self::Task { item } | Self::Link { item, .. } | Self::Wiki { item, .. } | Self::InlineImage { item, .. } | Self::Image { item, .. } | Self::Diagram { item } | Self::Fold { item } | Self::Prose { item } => *item,
        }
    }

    /// Whether a left click here does something.
    pub fn is_clickable(&self) -> bool {
        !matches!(self, Self::Prose { .. })
    }
}

/// The content item under screen row `y`: `(item index, its visible rect, rows of it scrolled off above the rect)`.
/// Only the first item can be clipped at the top.
pub(crate) fn content_item_at(app: &App, y: u16) -> Option<(usize, Rect, u16)> {
    let (position, &(index, rect)) = app.state.content_item_rects.iter().enumerate().find(|(_, (_, rect))| y >= rect.y && y < rect.y + rect.height)?;
    Some((index, rect, if position == 0 { app.state.content_top_clip } else { 0 }))
}

/// What is under the pointer inside the rendered note, in the order a click resolves it: a thumbnail, a task's
/// checkbox, a Markdown link, a wiki link, a diagram, an image, a foldable block, otherwise prose.
pub(crate) fn content_hit_at(app: &App, column: u16, row: u16) -> Option<ContentHit> {
    let pointer = Position::new(column, row);
    if !app.state.content_area.contains(pointer) {
        return None;
    }
    if let Some(image) = app.state.inline_image_rects.iter().find(|image| image.rect.contains(pointer)) {
        return Some(ContentHit::InlineImage { item: image.item_index, selection: image.selection_index });
    }
    let (item, rect, clip) = content_item_at(app, row)?;
    if row == rect.y && clip == 0 && app.is_click_on_task_checkbox(item, column, app.state.content_area.x) {
        return Some(ContentHit::Task { item });
    }
    // Links are the only part that needs the (comparatively costly) wrapped column lookup.
    if app.item_has_link_at(item) {
        if let Some(col) = crate::ui::content_item_click_col(app, item, rect, column, row + clip) {
            if let Some(url) = app.find_clicked_link_at_col(item, col) {
                return Some(ContentHit::Link { item, url });
            }
            if let Some(link) = app.find_clicked_wiki_link_at_col(item, col) {
                return Some(ContentHit::Wiki { item, link });
            }
        }
    }
    Some(content_hit_for_item(app, item, false))
}

/// What an item offers without a pointer position: the part a keyboard-opened menu or Enter acts on. With
/// `selected_link` the item's selected link wins over the item itself.
pub(crate) fn content_hit_for_item(app: &App, item: usize, selected_link: bool) -> ContentHit {
    if selected_link && item == app.document.content_cursor {
        match app.current_selected_link() {
            Some(crate::app::LinkInfo::Markdown { url, .. }) => return ContentHit::Link { item, url },
            Some(crate::app::LinkInfo::Wiki { target, heading, is_valid, start_col, end_col }) => return ContentHit::Wiki { item, link: WikiLinkInfo { target, heading, display_text: None, start_col, end_col, is_valid } },
            Some(crate::app::LinkInfo::Image { path, .. }) => return ContentHit::Image { item, path },
            None => {}
        }
    }
    if app.item_is_diagram_at(item) {
        ContentHit::Diagram { item }
    } else if let Some(path) = app.item_is_image_at(item) {
        ContentHit::Image { item, path: path.to_string() }
    } else if app.item_is_details_at(item) || app.is_callout_foldable_at(item) || app.is_heading_at(item) {
        ContentHit::Fold { item }
    } else if matches!(app.document.content_items.get(item), Some(ContentItem::TaskItem { .. })) && selected_link {
        ContentHit::Task { item }
    } else {
        ContentHit::Prose { item }
    }
}

/// The pointer shape at `(column, row)` according to the last frame's regions.
pub fn pointer_shape_at(app: &App, column: u16, row: u16) -> PointerShape {
    match app.state.regions.hit(column, row) {
        None => PointerShape::Default,
        Some(Target::ContentItem(_)) => match content_hit_at(app, column, row) {
            Some(hit) if hit.is_clickable() => PointerShape::Pointer,
            Some(_) => PointerShape::Text,
            None => PointerShape::Default,
        },
        Some(target) => target.pointer_shape(),
    }
}

/// Re-register every clickable region of the frame that was just drawn.
pub fn build(app: &mut App, screen: Rect) {
    let mut regions = std::mem::take(&mut app.state.regions);
    regions.clear();
    register_all(app, &mut regions, screen);
    app.state.regions = regions;
}

fn register_all(app: &App, regions: &mut ClickRegions, screen: Rect) {
    let overlay_modal = app.state.dialog != DialogState::None || app.state.show_welcome || app.state.show_changelog || !matches!(app.search.search_picker, SearchPickerState::Closed) || app.state.keybinding_warning.is_some();
    register_base(app, regions);
    register_tabs(app, regions);
    register_toolbar_dropdown(app, regions);
    let footer_active = app.state.footer.settings_menu.is_some() || (!overlay_modal && !app.canvas_editor_active());
    if app.state.footer.settings_menu.is_some() {
        regions.register(screen, Target::Backdrop);
    }
    if footer_active {
        for button in FooterButton::ALL {
            regions.register(app.state.footer.button_rects[button.index()], Target::FooterButton(button));
        }
    }
    if let Some(menu) = app.state.footer.settings_menu.as_ref() {
        regions.register(menu.area, Target::SettingsMenu);
        for (index, rect) in menu.row_rects.iter().enumerate() {
            regions.register(*rect, Target::SettingsRow(index));
        }
    }
    if overlay_modal {
        regions.register(screen, Target::Backdrop);
        register_modal(app, regions);
    }
    if let Some(popover) = app.document.annotations.popover.as_ref().filter(|_| !overlay_modal) {
        regions.register(popover.area, Target::AnnotationPopover);
    }
    register_menu_bar(app, regions, screen, overlay_modal);
    if let Some(menu) = app.state.context_menu.as_ref() {
        regions.register(screen, Target::Backdrop);
        regions.register(menu.area, Target::ContextMenu);
        for (index, rect) in menu.item_rects.iter().enumerate() {
            regions.register(*rect, Target::ContextItem(index));
        }
    }
}

/// The menu bar's titles, and, while a menu is open, its dropdowns above a backdrop that swallows the rest.
fn register_menu_bar(app: &App, regions: &mut ClickRegions, screen: Rect, overlay_modal: bool) {
    if !app.menu_bar_visible() {
        return;
    }
    let bar = &app.state.menu_bar;
    let open = bar.open.as_ref();
    if open.is_some() {
        regions.register(screen, Target::Backdrop);
    }
    if open.is_some() || !overlay_modal {
        for (index, rect) in bar.title_rects.iter().enumerate() {
            regions.register(*rect, Target::MenuTitle(index));
        }
    }
    let Some(open) = open else { return };
    for (depth, level) in open.levels.iter().enumerate() {
        regions.register(level.area, Target::MenuPopup);
        for (row, rect) in &level.rects {
            regions.register(*rect, Target::MenuRow { level: depth, row: *row });
        }
    }
}

/// The tab bar: the row, each visible tab, its button and the scroll arrows.
fn register_tabs(app: &App, regions: &mut ClickRegions) {
    let tabs = &app.state.tabs;
    if tabs.bar.width == 0 {
        return;
    }
    regions.register(tabs.bar, Target::TabBar);
    for hit in &tabs.hits {
        regions.register(hit.rect, Target::Tab(hit.index));
        if let Some(close) = hit.close {
            regions.register(close, Target::TabClose(hit.index));
        }
    }
    if let Some(rect) = tabs.scroll_left {
        regions.register(rect, Target::TabScroll(-1));
    }
    if let Some(rect) = tabs.scroll_right {
        regions.register(rect, Target::TabScroll(1));
    }
}

/// The open directory drop-down floats above every pane.
fn register_toolbar_dropdown(app: &App, regions: &mut ClickRegions) {
    let toolbar = &app.state.toolbar;
    if !toolbar.dropdown_open || !app.toolbar_active() {
        return;
    }
    regions.register(toolbar.dropdown_area, Target::ToolbarDropdown);
    for (rect, index) in &toolbar.dropdown_rows {
        regions.register(*rect, Target::ToolbarDropdownItem(*index));
    }
}

/// The panes: sidebar, outline and the document (or the editor in edit mode).
fn register_base(app: &App, regions: &mut ClickRegions) {
    let normal = app.editor.mode == Mode::Normal;
    let style = app.state.config.style;
    let sidebar = app.state.sidebar_area;
    if sidebar.width > 0 {
        regions.register(sidebar, Target::SidebarBlank);
        if normal {
            let top = crate::ui::sidebar::sidebar_list_top(sidebar);
            // The toolbar and divider rows sit above the list.
            let rows = sidebar.height.saturating_sub(style.vertical_inset() + crate::ui::sidebar::SIDEBAR_HEADER_ROWS) as usize;
            let items = app.vault.sidebar_items.len();
            for row in 0..rows {
                let index = app.vault.sidebar_scroll + row;
                if index >= items {
                    break;
                }
                regions.register(Rect::new(sidebar.x, top + row as u16, sidebar.width, 1), Target::SidebarItem(index));
            }
        }
    }
    if normal {
        for (rect, action) in &app.state.toolbar.rects {
            regions.register(*rect, Target::Toolbar(*action));
        }
    }
    let outline = app.state.outline_area;
    if outline.width > 0 && app.annotation_list_shown() {
        // The highlights list: its rows jump to their highlight in the note and in the editor alike.
        regions.register(outline, Target::OutlineBlank);
        for (index, rect) in &app.document.annotations.list_rects {
            regions.register(*rect, Target::AnnotationRow(*index));
        }
    } else if outline.width > 0 {
        regions.register(outline, Target::OutlineBlank);
        if normal {
            let top = outline.y.saturating_add(1);
            let rows = outline.height.saturating_sub(style.vertical_inset()) as usize;
            let len = app.document.outline.len();
            for row in 0..rows {
                let index = app.document.outline_state.offset() + row;
                if index >= len {
                    break;
                }
                regions.register(Rect::new(outline.x, top + row as u16, outline.width, 1), Target::OutlineItem(index));
            }
        }
    }
    if !normal {
        regions.register(app.editor.editor_area, Target::Editor);
        register_comment_markers(app, regions, true);
        return;
    }
    match app.active_document_kind() {
        Some(VaultFileKind::Design) => {
            let design = &app.structured.design;
            regions.register(design.canvas_area, Target::DesignCanvas);
            for (rect, button) in &design.strip_rects {
                regions.register(*rect, Target::DesignStripButton(*button));
            }
            // The Documentation pane (in place of the outline) is an always-live editor.
            regions.register(app.state.outline_area, Target::Editor);
        }
        Some(VaultFileKind::Markdown | VaultFileKind::Word) | None => {
            regions.register(app.state.content_area, Target::ContentBlank);
            for (index, rect) in &app.state.content_item_rects {
                regions.register(*rect, Target::ContentItem(*index));
            }
            for image in &app.state.inline_image_rects {
                regions.register(image.rect, Target::InlineImage { item: image.item_index, selection: image.selection_index });
            }
            register_comment_markers(app, regions, false);
        }
        Some(VaultFileKind::Base) => {
            let base = &app.structured.base;
            for (row, rect) in &base.row_rects {
                regions.register(*rect, Target::BaseRow(*row));
            }
            if let Some(rect) = base.column_left_rect {
                regions.register(rect, Target::BaseColumnLeft);
            }
            if let Some(rect) = base.column_right_rect {
                regions.register(rect, Target::BaseColumnRight);
            }
        }
        Some(VaultFileKind::Sheet) => {
            let sheet = &app.structured.sheet;
            regions.register(sheet.view.body, Target::SheetCell);
            for (index, rect) in &sheet.view.tab_rects {
                regions.register(*rect, Target::SheetTab(*index));
            }
        }
        Some(VaultFileKind::Pdf | VaultFileKind::Csv) => {
            regions.register(app.state.content_area, Target::ContentBlank);
        }
        Some(VaultFileKind::Canvas) => {
            let canvas = &app.structured.canvas;
            for (node, rect) in &canvas.node_rects {
                regions.register(*rect, Target::CanvasNode(*node));
            }
            for (side, rect) in &canvas.handle_rects {
                regions.register(*rect, Target::CanvasHandle(*side));
            }
            for (handle, rect) in &canvas.resize_rects {
                regions.register(*rect, Target::CanvasResize(*handle));
            }
            if let Some(rect) = canvas.shortcut_toggle_rect {
                regions.register(rect, Target::CanvasShortcutToggle);
            }
            match &canvas.overlay {
                CanvasOverlay::Menu(menu) => {
                    for (action, rect) in &menu.item_rects {
                        regions.register(*rect, Target::CanvasMenuItem(*action));
                    }
                }
                CanvasOverlay::FilePicker(picker) => {
                    for (index, rect) in &picker.result_rects {
                        regions.register(*rect, Target::CanvasPickerResult(*index));
                    }
                }
                CanvasOverlay::None => {}
            }
        }
    }
}

/// The comment markers drawn in the last frame (one cell each), on top of the text they follow.
fn register_comment_markers(app: &App, regions: &mut ClickRegions, editor: bool) {
    for ((x, y), in_editor) in &app.document.annotations.marker_cells {
        if *in_editor == editor {
            regions.register(Rect::new(*x, *y, 1, 1), Target::CommentMarker { editor });
        }
    }
}

/// The clickable parts of whichever modal is open.
fn register_modal(app: &App, regions: &mut ClickRegions) {
    if app.state.dialog == DialogState::TaskView {
        for (kind, rect) in &app.tasks.filter_hits {
            regions.register(*rect, Target::TaskFilter(*kind));
        }
        for hit in &app.tasks.row_hits {
            regions.register(hit.row, Target::TaskRow(hit.position));
            regions.register(hit.checkbox, Target::TaskCheckbox(hit.position));
        }
    }
    if app.state.dialog == DialogState::ThemeSelector {
        if let Some(picker) = app.state.theme_picker.as_ref() {
            for (index, rect) in &picker.row_rects {
                regions.register(*rect, Target::ThemeRow(*index));
            }
        }
    }
    if app.state.dialog == DialogState::Properties {
        if let Some(properties) = app.state.properties.as_ref() {
            regions.register(properties.close_rect, Target::PropertiesClose);
        }
    }
    if app.state.dialog == DialogState::None && !app.state.show_welcome && app.state.show_changelog {
        for (index, (rect, _)) in app.state.changelog_links.iter().enumerate() {
            regions.register(*rect, Target::ChangelogLink(index));
        }
    }
    if !matches!(app.search.search_picker, SearchPickerState::Closed) {
        regions.register(app.search.search_picker_area, Target::SearchPicker);
        for (index, rect) in app.search_picker_visible_rows() {
            regions.register(rect, Target::SearchPickerRow(index));
        }
    }
}
