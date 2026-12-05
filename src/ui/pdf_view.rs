//! The PDF viewer's pane (see `crate::pdf`): the pages as images over the combined content and outline area, a
//! bottom row for the page prompt, search summary and notes. The pages are protocols the renderer already made
//! (kitty graphics where the terminal has them, `ratatui-image`'s fallback otherwise); this only places them.
use ratatui::{
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
    Frame,
};
use ratatui_image::Image;

use super::panel::{panel_surface, render_panel, PanelFrame, SurfaceKind};
use crate::app::{App, Focus};
use crate::pdf::NOT_BUILT_MESSAGE;

pub fn render_pdf_view(frame: &mut Frame, app: &mut App, area: Rect) {
    app.state.content_area = area;
    app.editor.editor_area = area;
    let theme = app.state.theme.clone();
    let file_name = app.current_note().and_then(|note| note.file_path.as_ref()).and_then(|path| path.file_name()).map_or_else(|| "PDF".to_string(), |name| name.to_string_lossy().to_string());
    let panel = PanelFrame { style: app.state.config.style, theme: &theme, title: format!(" {file_name} "), focused: app.state.focus == Focus::Content, accent: theme.primary, surface: panel_surface(&app.state.config, &theme, SurfaceKind::Content) };
    let inner = render_panel(frame, &panel, area);
    let muted = Style::default().fg(theme.muted);
    let font = app.images.picker.as_ref().map_or((8, 16), |picker| (picker.font_size().width, picker.font_size().height));
    let Some(view) = app.structured.pdf.view.as_mut() else {
        frame.render_widget(Paragraph::new("No PDF").alignment(Alignment::Center).style(muted), Rect::new(inner.x, inner.y + inner.height / 2, inner.width, 1));
        return;
    };
    if inner.width < 8 || inner.height < 4 {
        frame.render_widget(Paragraph::new("Terminal too small for this PDF").style(muted), inner);
        return;
    }
    if let Some(error) = view.error.clone() {
        let title = if error == NOT_BUILT_MESSAGE { NOT_BUILT_MESSAGE } else { "Could not open this PDF" };
        let mut lines = vec![Line::from(Span::styled(title, Style::default().fg(theme.error).add_modifier(Modifier::BOLD)))];
        if error != NOT_BUILT_MESSAGE {
            lines.push(Line::from(Span::styled(error, muted)));
        }
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
        return;
    }
    if view.loading {
        frame.render_widget(Paragraph::new("Opening PDF…").alignment(Alignment::Center).style(muted), Rect::new(inner.x, inner.y + inner.height / 2, inner.width, 1));
        return;
    }
    let body = Rect::new(inner.x, inner.y, inner.width, inner.height - 1);
    let bottom = Rect::new(inner.x, inner.bottom() - 1, inner.width, 1);
    view.apply_wheel();
    let slots = view.layout(body, font);
    for (index, slot) in slots.iter().enumerate() {
        let page = view.page + index;
        if page >= view.pages {
            break;
        }
        match view.images.get(&page) {
            Some(image) => {
                let (width, height) = (image.cells.0.min(slot.width), image.cells.1.min(slot.height));
                let target = Rect::new(slot.x + (slot.width - width) / 2, slot.y + (slot.height - height) / 2, width, height);
                frame.render_widget(Image::new(&image.protocol), target);
            }
            None => {
                let text = format!("Rendering page {}…", page + 1);
                frame.render_widget(Paragraph::new(text).alignment(Alignment::Center).style(muted), Rect::new(slot.x, slot.y + slot.height / 2, slot.width, 1));
            }
        }
    }
    let line = view.bottom_line();
    let style = if view.input.is_some() { Style::default().fg(theme.foreground).add_modifier(Modifier::BOLD) } else { Style::default().fg(theme.info) };
    frame.render_widget(Paragraph::new(line).style(style), bottom);
}
