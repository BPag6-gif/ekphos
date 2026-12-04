//! The design view (developer mode, `Name.design.md`): the ASCII diagram canvas with its tool strip in the
//! content pane, and the always-live documentation editor in the outline pane.
//!
//! Per-frame work is bounded by the visible cells: the canvas reads one cell per screen cell.

use ratatui::{
    layout::{Position, Rect},
    style::{Modifier, Style},
    Frame,
};

use super::editor::{editor_layout, render_editor, EditorView};
use super::panel::{panel_surface, render_accent_bar, render_panel, PanelFrame, SurfaceKind};
use crate::app::{App, DesignStripButton, Focus, Mode};
use crate::design::Tool;
use crate::editor::CursorShape;

/// Draw the canvas pane into `area` and record its geometry for the mouse.
pub fn render_design_view(f: &mut Frame, app: &mut App, area: Rect) {
    app.state.content_area = area;
    let theme = app.state.theme.clone();
    let focused = app.state.focus == Focus::Content && app.editor.mode == Mode::Normal;
    let title = app.current_note().map_or_else(|| " Design ".to_string(), |note| format!(" {} ", note.title));
    let surface = panel_surface(&app.state.config, &theme, SurfaceKind::Content);
    let panel = PanelFrame { style: app.state.config.style, theme: &theme, title, focused, accent: theme.primary, surface };
    let inner = render_panel(f, &panel, area);
    let design = &mut app.structured.design;
    design.strip_rects.clear();
    if inner.width == 0 || inner.height < 2 {
        design.canvas_area = Rect::default();
        design.strip_area = Rect::default();
        return;
    }
    let strip = Rect::new(inner.x, inner.y, inner.width, 1);
    let canvas = Rect::new(inner.x, inner.y + 1, inner.width, inner.height - 1);
    design.strip_area = strip;
    design.canvas_area = canvas;
    let base = surface.map_or(Style::default(), |bg| Style::default().bg(bg));
    let buf = f.buffer_mut();

    // Tool strip: every item is clickable; the active tool is highlighted and each shortcut letter is
    // underlined. Narrower panes get denser forms (short extras, then tool initials only).
    let items = (0..3).map(|density| strip_items(&design.editor, design.awaiting_brush, density, &theme, base)).find(|items| strip_width(items) <= strip.width).unwrap_or_else(|| strip_items(&design.editor, design.awaiting_brush, 2, &theme, base));
    let mut x = strip.x;
    for (segments, button) in items {
        let start = x;
        let mut complete = true;
        for (text, style) in segments {
            let width = unicode_width::UnicodeWidthStr::width(text.as_str()) as u16;
            if x >= strip.right() {
                complete = false;
                break;
            }
            let shown = width.min(strip.right() - x);
            buf.set_stringn(x, strip.y, &text, shown as usize, style);
            complete &= shown == width;
            x += shown;
        }
        if let Some(button) = button.filter(|_| complete) {
            design.strip_rects.push((Rect::new(start, strip.y, x - start, 1), button));
        }
    }

    // Canvas: one lookup per visible cell.
    let (scroll_x, scroll_y) = design.scroll;
    let selection = design.editor.selection();
    let text_style = base.fg(theme.content.text);
    let selected_style = Style::default().fg(theme.foreground).bg(theme.selection);
    for dy in 0..canvas.height {
        for dx in 0..canvas.width {
            let pos = (scroll_x + i32::from(dx), scroll_y + i32::from(dy));
            let c = design.editor.display_cell(pos);
            let selected = selection.is_some_and(|rect| rect.contains(pos));
            if c == ' ' && !selected {
                continue;
            }
            if let Some(cell) = buf.cell_mut((canvas.x + dx, canvas.y + dy)) {
                cell.set_char(c);
                cell.set_style(if selected { selected_style } else { text_style });
            }
        }
    }
    if let Some(cursor) = design.editor.text_cursor() {
        let (cx, cy) = (cursor.pos.0 - scroll_x, cursor.pos.1 - scroll_y);
        if cx >= 0 && cy >= 0 && cx < i32::from(canvas.width) && cy < i32::from(canvas.height) && focused {
            f.set_cursor_position(Position::new(canvas.x + cx as u16, canvas.y + cy as u16));
        }
    }
}

/// Draw the documentation editor (the app's editor session) into the outline pane's `area`.
pub fn render_documentation(f: &mut Frame, app: &mut App, area: Rect) {
    app.state.outline_area = area;
    if area.width < 4 || area.height < 3 {
        return;
    }
    if app.is_outline_minimized() {
        // Collapsed pane: just its frame (grow it or expand it again to read the documentation).
        let theme = &app.state.theme;
        let frame = PanelFrame { style: app.state.config.style, theme, title: String::new(), focused: app.state.focus == Focus::Outline, accent: theme.primary, surface: panel_surface(&app.state.config, theme, SurfaceKind::Side) };
        render_panel(f, &frame, area);
        return;
    }
    let block = app.documentation_block();
    app.editor.set_block(block);
    let layout = editor_layout(false, app.state.config.style, area);
    app.editor.editor_area = layout.area;
    app.editor.set_view_size(layout.inner_width, layout.inner_height);
    super::content::prepare_live_editor(app, layout);
    app.update_editor_scroll(layout.inner_height);
    if super::content::prepare_live_editor(app, layout) && !app.editor_scroll_detached() {
        app.editor.update_scroll(layout.inner_height);
        app.editor.editor_scroll_top = app.editor.scroll_offset();
    }
    let editing = app.editor.mode == Mode::Edit;
    if editing {
        super::content::render_live_editor(f, app, layout);
        render_editor(f, EditorView { theme: &app.state.theme, config: &app.state.config, editor: &app.editor, editing_mode: app.state.config.editor.mode, keymap: &app.state.keymap, zen_mode: false, live: true }, layout);
        return;
    }
    // Not typing: the same live view without a cursor (a bar cursor is the terminal's, which is not placed).
    app.editor.set_cursor_shape(CursorShape::Bar);
    super::content::render_live_editor(f, app, layout);
    if app.state.config.style.is_flat() && app.state.focus == Focus::Outline {
        render_accent_bar(f, layout.area, app.state.theme.primary, panel_surface(&app.state.config, &app.state.theme, SurfaceKind::Content));
    }
    let rows = Rect { x: layout.area.x, y: layout.area.y + 1, width: layout.area.width, height: layout.inner_height as u16 };
    app.editor.render_scrollbar(f, &app.state.theme, layout.area, rows);
}

type StripItem = (Vec<(String, Style)>, Option<DesignStripButton>);

fn strip_width(items: &[StripItem]) -> u16 {
    items.iter().flat_map(|(segments, _)| segments).map(|(text, _)| unicode_width::UnicodeWidthStr::width(text.as_str()) as u16).sum()
}

/// The strip's items: tools, history, character set, copy (and the brush prompt while it waits).
/// `density` 0 is the roomiest; 1 shortens the extras; 2 also cuts tool names to their shortcut initial.
fn strip_items(editor: &crate::design::DesignEditor, awaiting_brush: bool, density: u8, theme: &crate::config::Theme, base: Style) -> Vec<StripItem> {
    let compact = density >= 2;
    let short = density >= 1;
    let separator = || (vec![("│".to_string(), base.fg(theme.border))], None);
    let mut items = Vec::new();
    for tool in Tool::ALL {
        let style = if editor.tool == tool { Style::default().fg(theme.background).bg(theme.primary).add_modifier(Modifier::BOLD) } else { base.fg(theme.foreground) };
        let label = tool.label();
        let split = label.char_indices().nth(1).map_or(label.len(), |(index, _)| index);
        let mut segments = vec![(" ".to_string(), style), (label[..split].to_string(), style.add_modifier(Modifier::UNDERLINED))];
        if !compact {
            segments.push((label[split..].to_string(), style));
        }
        if tool == Tool::Freeform {
            segments.push((format!(" {}", editor.brush), style));
        }
        segments.push((" ".to_string(), style));
        items.push((segments, Some(DesignStripButton::Tool(tool))));
    }
    let enabled = |on: bool| if on { base.fg(theme.foreground) } else { base.fg(theme.muted) };
    let key = |text: &str, style: Style| (text.to_string(), style.add_modifier(Modifier::UNDERLINED));
    let plain = |text: &str, style: Style| (text.to_string(), style);
    items.push(separator());
    let undo = enabled(editor.can_undo());
    let redo = enabled(editor.can_redo());
    if compact {
        items.push((vec![plain(" ↶ ", undo)], Some(DesignStripButton::Undo)));
        items.push((vec![plain(" ↷ ", redo)], Some(DesignStripButton::Redo)));
    } else if short {
        items.push((vec![plain(" ↶", undo), key("u", undo), plain(" ", undo)], Some(DesignStripButton::Undo)));
        items.push((vec![plain(" ↷", redo), key("U", redo), plain(" ", redo)], Some(DesignStripButton::Redo)));
    } else {
        items.push((vec![plain(" ↶ ", undo), key("u", undo), plain(" ", undo)], Some(DesignStripButton::Undo)));
        items.push((vec![plain(" ↷ ", redo), key("U", redo), plain(" ", redo)], Some(DesignStripButton::Redo)));
    }
    items.push(separator());
    let info = base.fg(theme.info);
    let glyph = if editor.ascii { "+" } else { "┼" };
    let charset = if compact {
        vec![plain(&format!(" {glyph} "), info)]
    } else if short {
        vec![plain(&format!(" {glyph}"), info), key("m", info), plain(" ", info)]
    } else {
        vec![plain(if editor.ascii { " ASCII " } else { " Unicode " }, info), key("m", info), plain(" ", info)]
    };
    items.push((charset, Some(DesignStripButton::Charset)));
    items.push(separator());
    let text = base.fg(theme.foreground);
    items.push((if compact { vec![plain(" Copy ", text)] } else { vec![plain(" Copy ", text), key("y", text), plain(" ", text)] }, Some(DesignStripButton::Copy)));
    if awaiting_brush {
        items.push((vec![plain(" type a brush character ", base.fg(theme.warning).add_modifier(Modifier::ITALIC))], None));
    }
    items
}
