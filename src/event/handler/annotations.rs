//! Keys and pointer for highlights and comments: the comment box (modal), the comment popover, comment markers in
//! the note and the live editor, and the highlights list in the outline pane.
use super::*;
use crate::app::AnnotationRef;
use crate::ui::regions::Target;

/// Keys while the comment box is open. Enter saves; Shift+Enter, Alt+Enter or Ctrl+J start a new line; Esc
/// cancels.
pub(super) fn handle_comment_dialog_key(app: &mut App, key: crossterm::event::KeyEvent) {
    let Some(dialog) = app.document.annotations.dialog.as_mut() else {
        app.close_comment_dialog();
        return;
    };
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let newline = (key.code == KeyCode::Enter && key.modifiers.intersects(KeyModifiers::SHIFT | KeyModifiers::ALT)) || (ctrl && key.code == KeyCode::Char('j'));
    if newline {
        dialog.insert("\n");
        return;
    }
    match key.code {
        KeyCode::Enter => {
            app.submit_comment_dialog();
        }
        KeyCode::Esc => app.close_comment_dialog(),
        KeyCode::Backspace => dialog.backspace(),
        KeyCode::Delete => dialog.delete(),
        KeyCode::Left => dialog.move_left(),
        KeyCode::Right => dialog.move_right(),
        KeyCode::Up => dialog.move_vertical(false),
        KeyCode::Down => dialog.move_vertical(true),
        KeyCode::Home => dialog.move_line_edge(false),
        KeyCode::End => dialog.move_line_edge(true),
        KeyCode::Char('a') if ctrl => dialog.move_line_edge(false),
        KeyCode::Char('e') if ctrl => dialog.move_line_edge(true),
        KeyCode::Char('u') if ctrl => {
            while dialog.cursor_line_col().1 > 0 {
                dialog.backspace();
            }
        }
        KeyCode::Char(character) if !ctrl && !key.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::SUPER) => dialog.insert(&character.to_string()),
        KeyCode::Tab => dialog.insert("    "),
        _ => {}
    }
}

/// Pasted text goes into the comment box when it is open. Returns whether it did.
pub(super) fn paste_into_comment_dialog(app: &mut App, text: &str) -> bool {
    match app.document.annotations.dialog.as_mut() {
        Some(dialog) if app.state.dialog == DialogState::AnnotationComment => {
            dialog.insert(text);
            true
        }
        _ => false,
    }
}

/// Keys while a comment popover is shown: Esc closes it, Page Up/Down scroll a long comment. Other keys pass on
/// (and close a popover that only hovered).
pub(super) fn handle_popover_key(app: &mut App, key: crossterm::event::KeyEvent) -> bool {
    let Some(popover) = app.document.annotations.popover.as_mut() else { return false };
    match key.code {
        KeyCode::Esc => {
            app.close_annotation_popover();
            true
        }
        KeyCode::PageDown => {
            popover.scroll = popover.scroll.saturating_add(3);
            true
        }
        KeyCode::PageUp => {
            popover.scroll = popover.scroll.saturating_sub(3);
            true
        }
        _ => {
            if !popover.pinned {
                app.close_annotation_popover();
            }
            false
        }
    }
}

/// The highlight at the source position under the pointer, in the note or the live editor.
pub(super) fn annotation_under_pointer(app: &App, column: u16, row: u16) -> Option<AnnotationRef> {
    if !app.annotations_available() {
        return None;
    }
    let (line, col) = match app.state.regions.hit(column, row)? {
        Target::ContentItem(_) | Target::CommentMarker { editor: false } => app.content_pos_at(column, row)?,
        Target::Editor | Target::CommentMarker { editor: true } => app.screen_to_editor_coords(column, row)?,
        _ => return None,
    };
    app.annotation_at_source(line, col)
}

/// The commented highlight whose marker is drawn at `(column, row)`.
pub(super) fn comment_marker_at(app: &App, column: u16, row: u16) -> Option<AnnotationRef> {
    if !matches!(app.state.regions.hit(column, row), Some(Target::CommentMarker { .. })) {
        return None;
    }
    let annotation = annotation_under_pointer(app, column, row)?;
    app.annotation_comment(annotation).map(|_| annotation)
}

/// Pointer events for the popover, the comment markers and the highlights list. Returns true when the event was
/// used up here.
pub(super) fn handle_annotation_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) -> bool {
    let (column, row) = (mouse.column, mouse.row);
    let pointer = ratatui::layout::Position::new(column, row);
    if let Some(popover) = app.document.annotations.popover.clone() {
        let inside = popover.area.contains(pointer);
        match mouse.kind {
            MouseEventKind::ScrollDown if inside => {
                if let Some(open) = app.document.annotations.popover.as_mut() {
                    open.scroll = open.scroll.saturating_add(1);
                }
                return true;
            }
            MouseEventKind::ScrollUp if inside => {
                if let Some(open) = app.document.annotations.popover.as_mut() {
                    open.scroll = open.scroll.saturating_sub(1);
                }
                return true;
            }
            MouseEventKind::Down(_) if inside => return true,
            MouseEventKind::Up(_) | MouseEventKind::Drag(_) if inside => return true,
            MouseEventKind::Down(MouseButton::Left) => {
                app.close_annotation_popover();
                // A click on another marker opens that one below; anything else just closes.
                if comment_marker_at(app, column, row).is_none() {
                    return popover.pinned;
                }
            }
            MouseEventKind::Moved if !popover.pinned && !inside && comment_marker_at(app, column, row) != Some(popover.annotation) => app.close_annotation_popover(),
            _ => {}
        }
    }
    match mouse.kind {
        MouseEventKind::Moved => {
            if app.document.annotations.popover.is_none() {
                if let Some(annotation) = comment_marker_at(app, column, row) {
                    app.open_annotation_popover(annotation, (column, row), false);
                }
            }
            false
        }
        MouseEventKind::Down(MouseButton::Left) => {
            if let Some(Target::AnnotationRow(index)) = app.state.regions.hit(column, row).cloned() {
                app.state.focus = Focus::Outline;
                app.jump_to_annotation(index);
                return true;
            }
            if let Some(annotation) = comment_marker_at(app, column, row) {
                app.clear_content_selection();
                app.open_annotation_popover(annotation, (column, row), true);
                return true;
            }
            false
        }
        _ => false,
    }
}
