use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph},
    Frame,
};

use super::panel::{panel_surface, render_accent_bar, render_panel, PanelFrame, SurfaceKind};
use crate::app::{CutItem, Focus, Mode, SearchState, SidebarItemKind, VaultState};
use crate::config::{Config, Theme};

pub struct SidebarView<'a> {
    pub theme: &'a Theme,
    pub config: &'a Config,
    pub vault: &'a VaultState,
    pub search: &'a SearchState,
    pub focus: Focus,
    pub mode: Mode,
    pub minimized: bool,
}

/// What the sidebar drew: its list area (for mouse hit-testing) and the viewport top row it used.
pub struct SidebarRender {
    pub area: Rect,
    pub scroll: usize,
}

pub fn render_sidebar(f: &mut Frame, view: SidebarView<'_>, area: Rect) -> SidebarRender {
    let theme = view.theme;
    let sidebar_theme = &theme.sidebar;
    if view.minimized {
        render_collapsed_sidebar(f, &view, area);
        return SidebarRender { area: Rect::default(), scroll: view.vault.sidebar_scroll };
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
    let items: Vec<ListItem> = view
        .vault
        .sidebar_items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let is_selected = idx == view.vault.selected_sidebar_index;
            let indent = "  ".repeat(item.depth);
            let is_cut = match (&view.vault.cut_buffer, &item.kind) {
                (Some(CutItem::Note { source_path, .. }), SidebarItemKind::Note { note_id }) => view.vault.notes.iter().find(|note| note.id == *note_id).and_then(|note| note.file_path.as_ref()).map(|path| path == source_path).unwrap_or(false),
                (Some(CutItem::Folder { source_path, .. }), SidebarItemKind::Folder(folder)) => &folder.path == source_path,
                _ => false,
            };
            let (icon, mut style) = match &item.kind {
                SidebarItemKind::Folder(folder) => {
                    let icon = if folder.expanded { "▼ " } else { "▶ " };
                    let folder_color = if folder.expanded { sidebar_theme.folder_expanded } else { sidebar_theme.folder };
                    let style = if is_selected { Style::default().fg(folder_color).add_modifier(Modifier::BOLD) } else { Style::default().fg(folder_color) };
                    (icon, style)
                }
                SidebarItemKind::Note { note_id } => {
                    let note = view.vault.notes.iter().find(|note| note.id == *note_id);
                    let icon = match note.map(|note| note.kind) {
                        Some(crate::vault::VaultFileKind::Base) => "▦ ",
                        Some(crate::vault::VaultFileKind::Canvas) => "◇ ",
                        Some(crate::vault::VaultFileKind::Markdown) | None => "  ",
                    };
                    let is_match = is_searching && view.vault.notes.iter().position(|note| note.id == *note_id).is_some_and(|index| view.search.search_matched_notes.contains(&index));
                    let style = if is_selected {
                        Style::default().fg(sidebar_theme.item_selected).add_modifier(Modifier::BOLD)
                    } else if is_match {
                        Style::default().fg(theme.success).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(sidebar_theme.item)
                    };
                    (icon, style)
                }
            };
            if is_cut {
                style = style.add_modifier(Modifier::DIM | Modifier::ITALIC);
            }
            let display_name = match item.kind {
                SidebarItemKind::Note { note_id } => view.vault.notes.iter().find(|note| note.id == note_id).map(|note| note.title.as_str()).unwrap_or(""),
                SidebarItemKind::Folder(_) => item.display_name.as_str(),
            };
            let display = format!("{}{}{}", indent, icon, display_name);
            ListItem::new(Line::from(Span::styled(display, style)))
        })
        .collect();
    let focused = view.focus == Focus::Sidebar && view.mode == Mode::Normal;
    let title = if is_searching {
        let match_count = view.search.search_matched_notes.len();
        let total_count = view.vault.notes.len();
        format!(" Found {}/{} ", match_count, total_count)
    } else {
        let note_count = view.vault.sidebar_items.iter().filter(|item| matches!(item.kind, SidebarItemKind::Note { .. })).count();
        format!(" Notes ({}) [{}] ", note_count, view.vault.sort_mode.label())
    };
    let frame = PanelFrame { style, theme, title, focused, accent: theme.primary, surface: panel_surface(view.config, theme, SurfaceKind::Side) };
    let panel_inner = render_panel(f, &frame, list_area);
    render_sidebar_toolbar(f, theme, list_area);
    let inner = Rect { y: panel_inner.y.saturating_add(SIDEBAR_TOOLBAR_HEIGHT), height: panel_inner.height.saturating_sub(SIDEBAR_TOOLBAR_HEIGHT), ..panel_inner };
    let sidebar = List::new(items).highlight_style(Style::default().bg(theme.selection).add_modifier(Modifier::BOLD)).highlight_symbol("");
    let len = view.vault.sidebar_items.len();
    let height = inner.height as usize;
    let selected = Some(view.vault.selected_sidebar_index);
    let top = super::scroll::resolve_list_offset(view.vault.sidebar_scroll, view.vault.sidebar_scroll_anchor, selected, len, height);
    let mut list_state = ListState::default().with_offset(top);
    list_state.select(super::scroll::visible_selection(selected, top, height));
    f.render_stateful_widget(sidebar, inner, &mut list_state);
    super::scroll::render_vertical_scrollbar(f, theme, list_area, inner, len, top, height);
    SidebarRender { area: list_area, scroll: top }
}
/// Rows the "+ Folder / + File" toolbar takes at the top of the sidebar panel.
pub const SIDEBAR_TOOLBAR_HEIGHT: u16 = 1;

/// A clickable button in the sidebar toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarButton {
    NewFolder,
    NewFile,
}

/// The inner area of the sidebar panel. Both panel styles leave a title row on top and one column each side.
fn sidebar_panel_inner(list_area: Rect) -> Rect {
    Rect { x: list_area.x.saturating_add(1), y: list_area.y.saturating_add(1), width: list_area.width.saturating_sub(2), height: list_area.height.saturating_sub(1) }
}

/// First screen row of the note list (below the title row and the toolbar).
pub fn sidebar_list_top(list_area: Rect) -> u16 {
    sidebar_panel_inner(list_area).y.saturating_add(SIDEBAR_TOOLBAR_HEIGHT)
}

/// Each toolbar button with its label and screen rect. Labels shrink to icons when the sidebar is narrow.
pub fn sidebar_toolbar_buttons(list_area: Rect) -> Vec<(SidebarButton, &'static str, Rect)> {
    let inner = sidebar_panel_inner(list_area);
    if inner.height == 0 || inner.width == 0 {
        return Vec::new();
    }
    let wide = [(SidebarButton::NewFolder, "+📁 Folder"), (SidebarButton::NewFile, "+📄 File")];
    let narrow = [(SidebarButton::NewFolder, "+📁"), (SidebarButton::NewFile, "+📄")];
    let width_of = |labels: &[(SidebarButton, &str)]| labels.iter().map(|(_, label)| unicode_width::UnicodeWidthStr::width(*label) as u16 + 2).sum::<u16>();
    let labels: &[(SidebarButton, &'static str)] = if width_of(&wide) <= inner.width {
        &wide
    } else if width_of(&narrow) <= inner.width {
        &narrow
    } else {
        return Vec::new();
    };
    let mut x = inner.x;
    labels
        .iter()
        .map(|(button, label)| {
            let width = unicode_width::UnicodeWidthStr::width(*label) as u16;
            let rect = Rect { x, y: inner.y, width, height: 1 };
            x = x.saturating_add(width + 2);
            (*button, *label, rect)
        })
        .collect()
}

/// Which toolbar button, if any, is at a screen cell.
pub fn sidebar_button_at(list_area: Rect, column: u16, row: u16) -> Option<SidebarButton> {
    let pointer = ratatui::layout::Position::new(column, row);
    sidebar_toolbar_buttons(list_area).into_iter().find(|(_, _, rect)| rect.contains(pointer)).map(|(button, _, _)| button)
}

fn render_sidebar_toolbar(f: &mut Frame, theme: &Theme, list_area: Rect) {
    let style = Style::default().fg(theme.primary).add_modifier(Modifier::BOLD);
    for (_, label, rect) in sidebar_toolbar_buttons(list_area) {
        f.render_widget(Paragraph::new(Span::styled(label, style)), rect);
    }
}

fn render_collapsed_sidebar(f: &mut Frame, view: &SidebarView<'_>, area: Rect) {
    let theme = view.theme;
    let style = view.config.style;
    let focused = view.focus == Focus::Sidebar && view.mode == Mode::Normal;
    let note_count = view.vault.sidebar_items.iter().filter(|item| matches!(item.kind, SidebarItemKind::Note { .. })).count();
    let mut lines: Vec<Line> = Vec::new();
    let available_height = area.height.saturating_sub(style.vertical_inset()) as usize;
    let padding_top = available_height / 2;
    for _ in 0..padding_top {
        lines.push(Line::from(""));
    }
    lines.push(Line::from(Span::styled(" ≡", Style::default().fg(theme.info))));
    lines.push(Line::from(Span::styled(format!(" {}", note_count), Style::default().fg(theme.foreground))));
    let frame = PanelFrame { style, theme, title: String::new(), focused, accent: theme.primary, surface: panel_surface(view.config, theme, SurfaceKind::Side) };
    let inner = render_panel(f, &frame, area);
    f.render_widget(Paragraph::new(lines), inner);
}
