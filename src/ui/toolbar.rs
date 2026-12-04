//! Drawing of the file tree toolbar row (inside the sidebar panel's top row) and its directory drop-down.
//!
//! Every function returns or records the screen rects it drew; `App::state.toolbar` keeps them for hit-testing and
//! `regions::build` registers them for the hand cursor.
use ratatui::{
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph},
    Frame,
};
use unicode_width::UnicodeWidthStr;

use super::icons;
use crate::app::{dir_display_name, DirEntry, DirEntryKind, FileTreeToolbarState, SidebarAction, ToolbarAction};
use crate::config::Theme;

/// Cells of one icon button: the glyph with a blank on each side.
pub const BUTTON_WIDTH: u16 = 3;

/// The glyph on a toolbar button. The collapse button shows the expand glyph on the collapsed rail.
pub fn button_glyph(action: ToolbarAction, collapsed: bool) -> &'static str {
    match action {
        ToolbarAction::DirectorySwitcher => icons::CARET_DOWN,
        ToolbarAction::NewFile => SidebarAction::NewFile.label(),
        ToolbarAction::NewFolder => SidebarAction::NewFolder.label(),
        ToolbarAction::NewDesign => SidebarAction::NewDesign.label(),
        ToolbarAction::ToggleSidebar if collapsed => icons::SIDEBAR_EXPAND,
        ToolbarAction::ToggleSidebar => icons::SIDEBAR_COLLAPSE,
    }
}

/// Hovered (or drop-down open) look: the same subtle highlight the footer buttons use.
fn hover_style(theme: &Theme) -> Style {
    Style::default().fg(theme.primary).bg(theme.selection).add_modifier(Modifier::BOLD)
}

fn icon_button(theme: &Theme, toolbar: &FileTreeToolbarState, action: ToolbarAction, collapsed: bool) -> Paragraph<'static> {
    let style = if toolbar.hovered == Some(action) { hover_style(theme) } else { Style::default().fg(theme.primary) };
    Paragraph::new(Line::from(Span::styled(format!(" {} ", button_glyph(action, collapsed)), style))).style(style)
}

/// `text` cut to `width` cells, ending in `…` when it had to be cut.
fn truncate(text: &str, width: usize) -> String {
    if UnicodeWidthStr::width(text) <= width {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let w = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        out.push(ch);
        used += w;
    }
    if width > 0 {
        out.push('…');
    }
    out
}

/// Draw the toolbar row of the expanded sidebar: the directory switcher takes the free width, the icon buttons
/// sit at the right. Returns each item's rect.
pub fn render_toolbar(f: &mut Frame, theme: &Theme, toolbar: &FileTreeToolbarState, buttons: &[ToolbarAction], root: &std::path::Path, area: Rect) -> Vec<(Rect, ToolbarAction)> {
    let mut constraints = vec![Constraint::Fill(1)];
    constraints.extend(buttons.iter().map(|_| Constraint::Length(BUTTON_WIDTH)));
    let cells = Layout::horizontal(constraints).split(area);
    let mut rects = Vec::with_capacity(cells.len());
    let trigger = cells[0];
    let active = toolbar.hovered == Some(ToolbarAction::DirectorySwitcher) || toolbar.dropdown_open;
    let name_style = if active { hover_style(theme) } else { Style::default().fg(theme.sidebar.item) };
    let caret_style = if active { hover_style(theme) } else { Style::default().fg(theme.primary) };
    let name = truncate(&dir_display_name(root), (trigger.width as usize).saturating_sub(3));
    let line = Line::from(vec![Span::styled(format!(" {} ", icons::CARET_DOWN), caret_style), Span::styled(name, name_style)]);
    f.render_widget(Paragraph::new(line).style(if active { hover_style(theme) } else { Style::default() }), trigger);
    rects.push((trigger, ToolbarAction::DirectorySwitcher));
    for (index, action) in buttons.iter().enumerate() {
        let cell = cells[index + 1];
        f.render_widget(icon_button(theme, toolbar, *action, false), cell);
        rects.push((cell, *action));
    }
    rects
}

/// The collapsed rail's top row: just the expand button, at the same position the toolbar row has.
pub fn render_rail_button(f: &mut Frame, theme: &Theme, toolbar: &FileTreeToolbarState, inner: Rect) -> Vec<(Rect, ToolbarAction)> {
    let rect = Rect::new(inner.x, inner.y, BUTTON_WIDTH.min(inner.width), inner.height.min(1));
    if rect.width == 0 || rect.height == 0 {
        return Vec::new();
    }
    f.render_widget(icon_button(theme, toolbar, ToolbarAction::ToggleSidebar, true), rect);
    vec![(rect, ToolbarAction::ToggleSidebar)]
}

fn entry_line(theme: &Theme, entry: &DirEntry, width: u16) -> Line<'static> {
    if entry.kind == DirEntryKind::Separator {
        return Line::from(Span::styled("─".repeat(width as usize), Style::default().fg(theme.muted).add_modifier(Modifier::DIM)));
    }
    let current = entry.kind == DirEntryKind::Current;
    let text = if current { Style::default().fg(theme.dialog.title).add_modifier(Modifier::BOLD) } else { Style::default().fg(theme.dialog.text) };
    let accent = if current { theme.primary } else { theme.sidebar.folder };
    let mut spans = vec![
        Span::styled(format!(" {} ", if current { icons::CHECK } else { " " }), Style::default().fg(theme.success)),
        Span::styled(format!("{} ", if current { icons::FOLDER_OPEN } else { icons::FOLDER }), Style::default().fg(accent)),
        Span::styled(entry.name.clone(), text),
    ];
    if let Some(detail) = &entry.detail {
        spans.push(Span::styled(format!("  {detail}"), Style::default().fg(theme.muted).add_modifier(Modifier::DIM)));
    }
    Line::from(spans)
}

/// Cells `entry` needs inside the popup.
fn entry_width(entry: &DirEntry) -> usize {
    if entry.kind == DirEntryKind::Separator {
        return 0;
    }
    // " ✓ " + "📁 " + name + "  detail" + trailing blank
    3 + 2 + UnicodeWidthStr::width(entry.name.as_str()) + entry.detail.as_ref().map_or(0, |detail| 2 + UnicodeWidthStr::width(detail.as_str())) + 1
}

/// Draw the open directory drop-down as a `Clear` + `List` popup anchored at `(trigger.x, trigger.y + 1)`, sized to
/// its longest row and clamped to the screen, and record its rect and visible rows in `toolbar`.
pub fn render_dir_dropdown(f: &mut Frame, theme: &Theme, toolbar: &mut FileTreeToolbarState) {
    toolbar.dropdown_area = Rect::default();
    toolbar.dropdown_rows.clear();
    if !toolbar.dropdown_open || toolbar.dropdown_entries.is_empty() {
        return;
    }
    let Some(trigger) = toolbar.rect_of(ToolbarAction::DirectorySwitcher) else { return };
    let screen = f.area();
    let anchor_x = trigger.x;
    let anchor_y = trigger.y.saturating_add(1);
    let content = toolbar.dropdown_entries.iter().map(entry_width).max().unwrap_or(0).max(12) as u16;
    let width = content.saturating_add(2).min(screen.width);
    let height = (toolbar.dropdown_entries.len() as u16).saturating_add(2).min(screen.bottom().saturating_sub(anchor_y));
    if width < 3 || height < 3 {
        return;
    }
    let x = anchor_x.min(screen.right() - width).max(screen.x);
    let area = Rect::new(x, anchor_y, width, height);
    f.render_widget(Clear, area);
    let block = Block::default().borders(Borders::ALL).border_style(Style::default().fg(theme.dialog.border)).style(Style::default().bg(theme.dialog.background));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let items: Vec<ListItem> = toolbar.dropdown_entries.iter().map(|entry| ListItem::new(entry_line(theme, entry, inner.width))).collect();
    let list = List::new(items).style(Style::default().bg(theme.dialog.background)).highlight_style(Style::default().fg(theme.dialog.title).bg(theme.selection).add_modifier(Modifier::BOLD)).highlight_symbol("");
    let mut state = ListState::default().with_selected(Some(toolbar.dropdown_selected));
    f.render_stateful_widget(list, inner, &mut state);
    let offset = state.offset();
    toolbar.dropdown_area = area;
    toolbar.dropdown_rows = (0..inner.height as usize).map(|row| offset + row).filter(|index| *index < toolbar.dropdown_entries.len() && toolbar.dropdown_entries[*index].is_selectable()).map(|index| (Rect::new(inner.x, inner.y + (index - offset) as u16, inner.width, 1), index)).collect();
}
