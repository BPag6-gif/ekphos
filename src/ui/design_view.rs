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

    // Tool strip: every item is clickable; the active tool is highlighted.
    let mut x = strip.x;
    let right = strip.right();
    let separator = Style::default().fg(theme.border);
    let mut push = |buf: &mut ratatui::buffer::Buffer, text: &str, style: Style, button: Option<DesignStripButton>, rects: &mut Vec<(Rect, DesignStripButton)>| {
        let width = unicode_width::UnicodeWidthStr::width(text) as u16;
        if x >= right {
            return;
        }
        let shown = width.min(right - x);
        buf.set_stringn(x, strip.y, text, shown as usize, style);
        if let Some(button) = button.filter(|_| shown == width) {
            rects.push((Rect::new(x, strip.y, width, 1), button));
        }
        x += shown;
    };
    let mut rects = Vec::new();
    let editor = &design.editor;
    for (index, tool) in Tool::ALL.into_iter().enumerate() {
        if index > 0 {
            push(buf, "│", separator, None, &mut rects);
        }
        let label = if tool == Tool::Freeform { format!(" {} {} [{}] ", tool.label(), tool.key(), editor.brush) } else { format!(" {} {} ", tool.label(), tool.key()) };
        let style = if editor.tool == tool { Style::default().fg(theme.background).bg(theme.primary).add_modifier(Modifier::BOLD) } else { base.fg(theme.foreground) };
        push(buf, &label, style, Some(DesignStripButton::Tool(tool)), &mut rects);
    }
    push(buf, "┃", separator, None, &mut rects);
    let enabled = |on: bool| if on { base.fg(theme.foreground) } else { base.fg(theme.muted) };
    push(buf, " ↶ u ", enabled(editor.can_undo()), Some(DesignStripButton::Undo), &mut rects);
    push(buf, " ↷ U ", enabled(editor.can_redo()), Some(DesignStripButton::Redo), &mut rects);
    push(buf, "┃", separator, None, &mut rects);
    push(buf, if editor.ascii { " ASCII m " } else { " Unicode m " }, base.fg(theme.info), Some(DesignStripButton::Charset), &mut rects);
    push(buf, "┃", separator, None, &mut rects);
    let copy_label = if editor.selection().is_some() { " Copy selection y " } else { " Copy all y " };
    push(buf, copy_label, base.fg(theme.foreground), Some(DesignStripButton::Copy), &mut rects);
    if design.awaiting_brush {
        push(buf, " type a brush character ", base.fg(theme.warning).add_modifier(Modifier::ITALIC), None, &mut rects);
    }
    design.strip_rects = rects;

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
