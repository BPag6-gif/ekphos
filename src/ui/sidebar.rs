use super::icons;
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph},
    Frame,
};

use super::panel::{panel_surface, render_accent_bar, render_panel, PanelFrame, SurfaceKind};
use crate::app::{CutItem, FileTreeToolbarState, Focus, Mode, SearchState, SidebarItemKind, ToolbarAction, VaultState};
use crate::config::{Config, Theme, TreeStyle};
use super::tree_rows::{self, Row, RowKind, RowState, TreePalette};

pub struct SidebarView<'a> {
    pub theme: &'a Theme,
    pub config: &'a Config,
    pub vault: &'a VaultState,
    pub search: &'a SearchState,
    pub focus: Focus,
    pub mode: Mode,
    pub minimized: bool,
    pub toolbar: &'a FileTreeToolbarState,
    /// The toolbar item the keyboard is on (`App::toolbar_keyboard_focus`); while set, the list shows no selection.
    pub toolbar_focus: Option<ToolbarAction>,
    /// The toolbar's buttons after the directory switcher (see `App::toolbar_buttons`).
    pub toolbar_buttons: &'a [ToolbarAction],
}

/// What the sidebar drew: its list area (for mouse hit-testing) and the viewport top row it used.
pub struct SidebarRender {
    pub area: Rect,
    pub scroll: usize,
    /// Screen rect of each toolbar item drawn (just the expand button while collapsed).
    pub toolbar_rects: Vec<(Rect, ToolbarAction)>,
}

pub fn render_sidebar(f: &mut Frame, view: SidebarView<'_>, area: Rect) -> SidebarRender {
    let theme = view.theme;
    let sidebar_theme = &theme.sidebar;
    if view.minimized {
        let toolbar_rects = render_collapsed_sidebar(f, &view, area);
        return SidebarRender { area: Rect::default(), scroll: view.vault.sidebar_scroll, toolbar_rects };
    }
    let style = view.config.style;
    let (search_area, list_area) = if view.search.search_active {
        let search_height = if style.is_flat() { 1 } else { 3 };
        let chunks = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(search_height), Constraint::Min(0)]).split(area);
        (Some(chunks[0]), chunks[1])
    } else {
        (None, area)
    };
    if let Some(search_area) = search_area {
        let has_query = !view.search.search_query.is_empty();
        let has_results = !view.search.search_matched_notes.is_empty();
        let border_color = if has_query && !has_results {
            theme.error
        } else if has_query && has_results {
            theme.success
        } else {
            theme.warning
        };
        let search_line = Line::from(vec![Span::styled("/", Style::default().fg(theme.foreground)), Span::styled(&view.search.search_query, Style::default().fg(theme.foreground)), Span::styled("_", Style::default().fg(border_color))]);
        if style.is_flat() {
            let raised = panel_surface(view.config, theme, SurfaceKind::Raised);
            let mut search_style = Style::default();
            if let Some(bg) = raised {
                search_style = search_style.bg(bg);
            }
            let input_area = Rect { x: search_area.x + 1, y: search_area.y, width: search_area.width.saturating_sub(1), height: search_area.height };
            f.render_widget(Paragraph::new(search_line).style(search_style), input_area);
            render_accent_bar(f, search_area, border_color, raised);
        } else {
            let search_block = Block::default().borders(Borders::ALL).border_style(Style::default().fg(border_color)).title(" Search ");
            f.render_widget(Paragraph::new(search_line).block(search_block), search_area);
        }
    }
    let is_searching = view.search.search_active && !view.search.search_query.is_empty();
    let focused = view.focus == Focus::Sidebar && view.mode == Mode::Normal;
    let title = if is_searching {
        let match_count = view.search.search_matched_notes.len();
        let total_count = view.vault.notes.len();
        format!(" Found {}/{} ", match_count, total_count)
    } else {
        // The toolbar row ("File Tree") is the sidebar's title now; the panel only titles itself for search results.
        String::new()
    };
    let frame = PanelFrame { style, theme, title, focused, accent: theme.primary, surface: panel_surface(view.config, theme, SurfaceKind::Side) };
    let panel_inner = render_panel(f, &frame, list_area);
    // The toolbar is the top row of the panel's inner area, a divider sits under it, and the list gets the rest.
    let [toolbar_area, divider_area, inner] = Layout::vertical([Constraint::Length(1), Constraint::Length(1), Constraint::Fill(1)]).areas(panel_inner);
    let toolbar_rects = super::toolbar::render_toolbar(f, theme, view.toolbar, view.toolbar_focus, view.toolbar_buttons, toolbar_area);
    let divider_color = if focused { theme.primary } else { theme.border };
    f.render_widget(Paragraph::new(Line::from(Span::styled("─".repeat(divider_area.width as usize), Style::default().fg(divider_color)))), divider_area);
    let len = view.vault.sidebar_items.len();
    let height = inner.height as usize;
    let selected = Some(view.vault.selected_sidebar_index);
    let highlighted = if view.toolbar_focus.is_some() { None } else { selected };
    let top = super::scroll::resolve_list_offset(view.vault.sidebar_scroll, view.vault.sidebar_scroll_anchor, selected, len, height);
    let tree_style = view.config.ui.tree_style;
    let hovered = view.vault.sidebar_hover_row.filter(|row| (inner.y..inner.bottom()).contains(row)).map(|row| top + usize::from(row - inner.y)).filter(|index| *index < len);
    let palette = tree_palette(&view);
    let items: Vec<ListItem> = view
        .vault
        .sidebar_items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let is_selected = idx == view.vault.selected_sidebar_index && view.toolbar_focus.is_none();
            let indent = "  ".repeat(item.depth);
            let is_cut = match (&view.vault.cut_buffer, &item.kind) {
                (Some(CutItem::Note { source_path, .. }), SidebarItemKind::Note { note_id }) => view.vault.notes.iter().find(|note| note.id == *note_id).and_then(|note| note.file_path.as_ref()).map(|path| path == source_path).unwrap_or(false),
                (Some(CutItem::Folder { source_path, .. }), SidebarItemKind::Folder(folder)) => &folder.path == source_path,
                _ => false,
            };
            if tree_style == TreeStyle::Eilmeldung {
                let state = if is_selected { RowState::Selected { focused } } else if hovered == Some(idx) { RowState::Hovered } else { RowState::Plain };
                return eilmeldung_item(&view, item, is_cut, is_searching, state, &palette);
            }
            let (icon, icon_color, mut style) = match &item.kind {
                SidebarItemKind::Folder(folder) => {
                    let icon = if folder.expanded { format!("{} {} ", icons::CHEVRON_OPEN, icons::FOLDER_OPEN) } else { format!("{} {} ", icons::CHEVRON_CLOSED, icons::FOLDER) };
                    let folder_color = if folder.expanded { sidebar_theme.folder_expanded } else { sidebar_theme.folder };
                    let style = if is_selected { Style::default().fg(folder_color).add_modifier(Modifier::BOLD) } else { Style::default().fg(folder_color) };
                    (icon, None, style)
                }
                SidebarItemKind::Note { note_id } => {
                    let note = view.vault.notes.iter().find(|note| note.id == *note_id);
                    let (icon, icon_color) = note_icon(theme, note.map(|note| note.kind));
                    let (icon, icon_color) = (icon.to_string(), Some(icon_color));
                    let icon = format!("{icon} ");
                    let is_match = is_searching && view.vault.notes.iter().position(|note| note.id == *note_id).is_some_and(|index| view.search.search_matched_notes.contains(&index));
                    let style = if is_selected {
                        Style::default().fg(sidebar_theme.item_selected).add_modifier(Modifier::BOLD)
                    } else if is_match {
                        Style::default().fg(theme.success).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(sidebar_theme.item)
                    };
                    (icon, icon_color, style)
                }
            };
            if is_cut {
                style = style.add_modifier(Modifier::DIM | Modifier::ITALIC);
            }
            let display_name = match item.kind {
                SidebarItemKind::Note { note_id } => view.vault.notes.iter().find(|note| note.id == note_id).map(|note| note.title.as_str()).unwrap_or(""),
                SidebarItemKind::Folder(_) => item.display_name.as_str(),
            };
            let icon_style = icon_color.map_or(style, |color| style.fg(color));
            ListItem::new(Line::from(vec![Span::styled(indent, style), Span::styled(icon, icon_style), Span::styled(display_name.to_string(), style)]))
        })
        .collect();
    let highlight_style = match tree_style {
        TreeStyle::Classic => Style::default().bg(theme.selection).add_modifier(Modifier::BOLD),
        // The rows carry their own bar (see `tree_rows`); the list adds nothing on top.
        TreeStyle::Eilmeldung => Style::default(),
    };
    let sidebar = List::new(items).highlight_style(highlight_style).highlight_symbol("");
    let mut list_state = ListState::default().with_offset(top);
    list_state.select(super::scroll::visible_selection(highlighted, top, height));
    f.render_stateful_widget(sidebar, inner, &mut list_state);
    super::scroll::render_vertical_scrollbar(f, theme, list_area, inner, len, top, height);
    SidebarRender { area: list_area, scroll: top, toolbar_rects }
}

/// Icon and icon colour of a note row by file kind.
fn note_icon(theme: &Theme, kind: Option<crate::vault::VaultFileKind>) -> (&'static str, ratatui::style::Color) {
    use crate::vault::VaultFileKind;
    match kind {
        Some(VaultFileKind::Base) => (icons::BASE, theme.info),
        Some(VaultFileKind::Canvas) => (icons::CANVAS, theme.secondary),
        Some(VaultFileKind::Design) => (icons::DESIGN, theme.warning),
        Some(VaultFileKind::Word) => (icons::WORD, theme.info),
        Some(VaultFileKind::Sheet) => (icons::SHEET, theme.success),
        Some(VaultFileKind::Markdown) | None => (icons::NOTE, theme.primary),
    }
}

/// The colours the `eilmeldung` tree style makes its bars from.
fn tree_palette(view: &SidebarView<'_>) -> TreePalette {
    let theme = view.theme;
    let surface = if view.config.style.is_flat() { panel_surface(view.config, theme, SurfaceKind::Side) } else { (!view.config.transparent_bg).then_some(theme.background) };
    TreePalette { surface, background: theme.background, foreground: theme.foreground }
}

/// One file tree row in the `eilmeldung` style (see `tree_rows`).
fn eilmeldung_item(view: &SidebarView<'_>, item: &crate::app::SidebarItem, is_cut: bool, is_searching: bool, state: RowState, palette: &TreePalette) -> ListItem<'static> {
    let theme = view.theme;
    let sidebar_theme = &theme.sidebar;
    let open_note = view.vault.notes.get(view.vault.selected_note).map(|note| note.id);
    let row = match &item.kind {
        SidebarItemKind::Folder(folder) => {
            let accent = if folder.expanded { sidebar_theme.folder_expanded } else { sidebar_theme.folder };
            let icon = if folder.expanded { icons::FOLDER_OPEN } else { icons::FOLDER };
            Row { depth: item.depth, kind: RowKind::Folder { expanded: folder.expanded }, icon, icon_color: None, name: item.display_name.as_str(), count: Some(folder.entries), accent, emphasis: false, cut: is_cut, state }
        }
        SidebarItemKind::Note { note_id } => {
            let note = view.vault.notes.iter().find(|note| note.id == *note_id);
            let (icon, icon_color) = note_icon(theme, note.map(|note| note.kind));
            let is_match = is_searching && view.vault.notes.iter().position(|note| note.id == *note_id).is_some_and(|index| view.search.search_matched_notes.contains(&index));
            // A search hit takes the highlight colour (eilmeldung's `highlighted`); the open note is bold, like its unread rows.
            let accent = if is_match { theme.warning } else { sidebar_theme.item };
            Row { depth: item.depth, kind: RowKind::Note, icon, icon_color: Some(icon_color), name: note.map_or("", |note| note.title.as_str()), count: None, accent, emphasis: is_match || open_note == Some(*note_id), cut: is_cut, state }
        }
    };
    let line = tree_rows::row_line(&row, palette);
    ListItem::new(line).style(tree_rows::row_style(row.accent, palette, state))
}

/// Screen row of the toolbar: the panel's first inner row (below the title row; both panel styles have one).
pub fn sidebar_toolbar_row(list_area: Rect) -> u16 {
    list_area.y.saturating_add(1)
}

/// Screen row of the divider line between the toolbar and the list.
pub fn sidebar_divider_row(list_area: Rect) -> u16 {
    sidebar_toolbar_row(list_area).saturating_add(1)
}

/// First screen row of the sidebar list: the row under the divider.
pub fn sidebar_list_top(list_area: Rect) -> u16 {
    sidebar_divider_row(list_area).saturating_add(1)
}

/// Rows of the panel's inner area the toolbar and divider take above the list.
pub const SIDEBAR_HEADER_ROWS: u16 = 2;

fn render_collapsed_sidebar(f: &mut Frame, view: &SidebarView<'_>, area: Rect) -> Vec<(Rect, ToolbarAction)> {
    let theme = view.theme;
    let style = view.config.style;
    let focused = view.focus == Focus::Sidebar && view.mode == Mode::Normal;
    let note_count = view.vault.sidebar_items.iter().filter(|item| matches!(item.kind, SidebarItemKind::Note { .. })).count();
    let mut lines: Vec<Line> = Vec::new();
    // The expand button takes the first inner row (the toolbar row's position); the count sits centred below it.
    let available_height = area.height.saturating_sub(style.vertical_inset() + 1) as usize;
    let padding_top = available_height / 2;
    for _ in 0..padding_top {
        lines.push(Line::from(""));
    }
    lines.push(Line::from(Span::styled(" ≡", Style::default().fg(theme.info))));
    lines.push(Line::from(Span::styled(format!(" {}", note_count), Style::default().fg(theme.foreground))));
    let frame = PanelFrame { style, theme, title: String::new(), focused, accent: theme.primary, surface: panel_surface(view.config, theme, SurfaceKind::Side) };
    let inner = render_panel(f, &frame, area);
    let toolbar_rects = super::toolbar::render_rail_button(f, theme, view.toolbar, view.toolbar_focus, inner);
    let [_, rest] = Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(inner);
    f.render_widget(Paragraph::new(lines), rest);
    toolbar_rects
}
