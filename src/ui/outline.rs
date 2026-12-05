use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{List, ListItem, ListState},
    Frame,
};

use super::panel::{panel_surface, render_panel, PanelFrame, SurfaceKind};
use crate::app::{DocumentSnapshot, DocumentState, EditorSession, Focus, Mode};
use crate::config::{Config, Theme};

pub struct OutlineView<'a> {
    pub theme: &'a Theme,
    pub config: &'a Config,
    pub document: &'a DocumentState,
    pub snapshot: Option<&'a DocumentSnapshot>,
    pub editor: &'a EditorSession,
    pub focus: Focus,
    pub minimized: bool,
    /// The names of a spreadsheet's sheets, listed in place of headings (one per outline entry).
    pub sheet_names: Option<&'a [String]>,
}

pub struct OutlineRender {
    pub area: Rect,
    pub state: ListState,
}
fn expand_tabs(text: &str) -> String {
    text.replace('\t', "    ")
}

pub fn render_outline(f: &mut Frame, view: OutlineView<'_>, area: Rect) -> OutlineRender {
    let theme = view.theme;
    let outline_theme = &theme.outline;
    if view.minimized {
        return render_collapsed_outline(f, &view, area);
    }
    let items: Vec<ListItem> = view
        .document
        .outline
        .iter()
        .enumerate()
        .map(|(index, item)| {
            if let Some(names) = view.sheet_names {
                return ListItem::new(Line::from(Span::styled(names.get(index).cloned().unwrap_or_default(), Style::default().fg(outline_theme.heading1))));
            }
            let indent = "  ".repeat(item.level.saturating_sub(1) as usize);
            let style = match item.level {
                1 => Style::default().fg(outline_theme.heading1).add_modifier(Modifier::BOLD),
                2 => Style::default().fg(outline_theme.heading2),
                3 => Style::default().fg(outline_theme.heading3),
                _ => Style::default().fg(outline_theme.heading4),
            };
            let source_line = item.source_line as usize;
            let raw_title = if view.editor.mode == Mode::Edit { view.editor.line(source_line).unwrap_or("") } else { view.snapshot.and_then(|document| document.line(source_line)).unwrap_or("") };
            let title = crate::core::markdown::heading(raw_title).map_or(raw_title, |heading| heading.text);
            ListItem::new(Line::from(Span::styled(format!("{}{}", indent, expand_tabs(title)), style)))
        })
        .collect();
    let focused = view.focus == Focus::Outline && view.editor.mode == Mode::Normal;
    let frame = PanelFrame { style: view.config.style, theme, title: if view.sheet_names.is_some() { " Sheets " } else { " Outline " }.to_string(), focused, accent: theme.primary, surface: panel_surface(view.config, theme, SurfaceKind::Side) };
    let inner = render_panel(f, &frame, area);
    let mut outline = List::new(items);
    if view.editor.mode != Mode::Edit {
        outline = outline.highlight_style(Style::default().bg(theme.selection).add_modifier(Modifier::BOLD));
    }
    let len = view.document.outline.len();
    let height = inner.height as usize;
    let selected = view.document.outline_state.selected();
    let top = super::scroll::resolve_list_offset(view.document.outline_state.offset(), view.document.outline_scroll_anchor, selected, len, height);
    let mut drawn = ListState::default().with_offset(top);
    drawn.select(super::scroll::visible_selection(selected, top, height));
    f.render_stateful_widget(outline, inner, &mut drawn);
    super::scroll::render_vertical_scrollbar(f, theme, area, inner, len, top, height);
    let mut state = view.document.outline_state;
    *state.offset_mut() = top;
    OutlineRender { area, state }
}
fn render_collapsed_outline(f: &mut Frame, view: &OutlineView<'_>, area: Rect) -> OutlineRender {
    let theme = view.theme;
    let outline_theme = &theme.outline;
    let in_edit_mode = view.editor.mode == Mode::Edit;
    let items: Vec<ListItem> = view
        .document
        .outline
        .iter()
        
        .map(|item| {
            let symbol = match item.level {
                1 => "◆", // H1
                2 => "■", // H2
                3 => "▸", // H3
                _ => "›", // H4+
            };
            let style = match item.level {
                1 => Style::default().fg(outline_theme.heading1).add_modifier(Modifier::BOLD),
                2 => Style::default().fg(outline_theme.heading2),
                3 => Style::default().fg(outline_theme.heading3),
                _ => Style::default().fg(outline_theme.heading4),
            };
            let display = symbol.to_string();
            ListItem::new(Line::from(Span::styled(display, style)))
        })
        .collect();
    let focused = view.focus == Focus::Outline && view.editor.mode == Mode::Normal;
    let frame = PanelFrame { style: view.config.style, theme, title: String::new(), focused, accent: theme.primary, surface: panel_surface(view.config, theme, SurfaceKind::Side) };
    let inner = render_panel(f, &frame, area);
    let mut outline = List::new(items);
    if !in_edit_mode {
        outline = outline.highlight_style(Style::default().bg(theme.selection).add_modifier(Modifier::BOLD));
    }
    let mut state = view.document.outline_state;
    f.render_stateful_widget(outline, inner, &mut state);
    OutlineRender { area, state }
}
