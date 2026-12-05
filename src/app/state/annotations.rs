//! Highlights and comments in the active note (format: `core::annotations`).
//!
//! Every change is a rewrite of whole source lines ([`LineEdit`]) applied through the path ordinary editing uses:
//! in the editor it is one undoable editor edit (saved with the note as usual); in the rendered note it is saved
//! immediately like a task toggle, and kept on a small view undo stack (`u` / `Ctrl+R` in the note).
//!
//! The comment box is a modal multi-line input ([`CommentDialog`], `DialogState::AnnotationComment`); a comment is
//! read in a popover ([`AnnotationPopover`]) opened by hovering or clicking a highlight's comment marker; the
//! outline pane can switch to a list of every highlight in document order ([`AnnotationState::list_open`]).
use super::*;
pub use crate::core::annotations::HighlightColor;
use crate::core::annotations::{self as notes, Annotation, LineEdit};

/// A highlight of the active document: its source line and the byte its opening marker starts at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnnotationRef {
    pub line: usize,
    pub start: usize,
}

/// What saving the comment box does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommentTarget {
    /// Highlight the selection `start..end` (source positions, end exclusive) in `color` with the comment.
    NewHighlight { start: SourcePos, end: SourcePos, color: HighlightColor },
    /// Set the comment of an existing highlight (an empty comment removes it).
    Existing(AnnotationRef),
}

/// The multi-line comment box.
#[derive(Clone, Debug, PartialEq)]
pub struct CommentDialog {
    pub target: CommentTarget,
    pub text: String,
    /// Cursor as a character index into `text`.
    pub cursor: usize,
    /// First text row shown (the box scrolls to keep the cursor visible).
    pub scroll: usize,
}

impl CommentDialog {
    pub fn new(target: CommentTarget, text: String) -> Self {
        let cursor = text.chars().count();
        Self { target, text, cursor, scroll: 0 }
    }

    fn byte(&self, index: usize) -> usize {
        self.text.char_indices().nth(index).map_or(self.text.len(), |(byte, _)| byte)
    }

    pub fn insert(&mut self, text: &str) {
        let at = self.byte(self.cursor);
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        self.text.insert_str(at, &text);
        self.cursor += text.chars().count();
    }

    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            let (start, end) = (self.byte(self.cursor - 1), self.byte(self.cursor));
            self.text.replace_range(start..end, "");
            self.cursor -= 1;
        }
    }

    pub fn delete(&mut self) {
        if self.cursor < self.text.chars().count() {
            let (start, end) = (self.byte(self.cursor), self.byte(self.cursor + 1));
            self.text.replace_range(start..end, "");
        }
    }

    /// `(line, column)` of the cursor.
    pub fn cursor_line_col(&self) -> (usize, usize) {
        let before: String = self.text.chars().take(self.cursor).collect();
        let line = before.matches('\n').count();
        let col = before.rsplit('\n').next().map_or(0, |last| last.chars().count());
        (line, col)
    }

    fn index_of(&self, line: usize, col: usize) -> usize {
        let mut index = 0;
        for (number, text) in self.text.split('\n').enumerate() {
            let len = text.chars().count();
            if number == line {
                return index + col.min(len);
            }
            index += len + 1;
        }
        self.text.chars().count()
    }

    pub fn move_left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn move_right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.text.chars().count());
    }

    pub fn move_vertical(&mut self, down: bool) {
        let (line, col) = self.cursor_line_col();
        let lines = self.text.split('\n').count();
        if down && line + 1 < lines {
            self.cursor = self.index_of(line + 1, col);
        } else if !down && line > 0 {
            self.cursor = self.index_of(line - 1, col);
        }
    }

    pub fn move_line_edge(&mut self, end: bool) {
        let (line, _) = self.cursor_line_col();
        self.cursor = self.index_of(line, if end { usize::MAX } else { 0 });
    }
}

/// The comment of a highlight shown next to its marker.
#[derive(Clone, Debug, PartialEq)]
pub struct AnnotationPopover {
    pub annotation: AnnotationRef,
    /// The note it belongs to: switching notes closes it.
    pub note: Option<NoteId>,
    /// Screen cell the popover hangs from (the marker).
    pub anchor: (u16, u16),
    /// Opened by a click: stays until Esc or a click outside. A hover popover closes when the pointer leaves.
    pub pinned: bool,
    pub scroll: u16,
    /// Where it was drawn (set by the renderer).
    pub area: Rect,
}

/// One row of the annotations list.
#[derive(Clone, Debug, PartialEq)]
pub struct AnnotationEntry {
    pub annotation: AnnotationRef,
    pub color: HighlightColor,
    /// The highlighted text as drawn (inline markup removed), one line.
    pub text: String,
    pub comment: Option<String>,
}

/// A change made from the rendered note, for its undo stack.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewEdit {
    pub note: Option<NoteId>,
    pub before: String,
    pub after: String,
}

/// Highlight-and-comment state of the active document.
#[derive(Debug, Default)]
pub struct AnnotationState {
    pub dialog: Option<CommentDialog>,
    pub popover: Option<AnnotationPopover>,
    /// The outline pane lists highlights instead of headings.
    pub list_open: bool,
    pub list_state: ListState,
    /// Rows of the list drawn in the last frame: `(entry index, rect)`.
    pub list_rects: Vec<(usize, Rect)>,
    /// Cells showing a comment marker in the last frame, and whether each is in the editor (else the note).
    pub marker_cells: Vec<((u16, u16), bool)>,
    pub undo: Vec<ViewEdit>,
    pub redo: Vec<ViewEdit>,
}

/// Highlighted text of `annotation` as drawn, on one line, for lists and toasts: emphasis and code markers
/// dropped, links shown by their label.
fn plain_excerpt(line: &str, annotation: &Annotation) -> String {
    let text = &line[annotation.text.clone()];
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    while cursor < text.len() {
        if text.as_bytes()[cursor] == b'[' {
            if let Some(link) = crate::core::markdown::wiki_link_at(text, cursor) {
                out.push_str(link.display_text());
                cursor = link.range.end;
                continue;
            }
            if let Some(link) = crate::core::markdown::markdown_link_at(text, cursor) {
                out.push_str(if link.label.is_empty() { link.destination } else { link.label });
                cursor = link.range.end;
                continue;
            }
        }
        let ch = text[cursor..].chars().next().unwrap_or(' ');
        if !matches!(ch, '*' | '_' | '~' | '`' | '=') {
            out.push(ch);
        }
        cursor += ch.len_utf8();
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl App {
    /// The source lines of the active document: the editor's buffer while editing, the note otherwise.
    pub fn annotation_lines(&self) -> Vec<String> {
        if self.editor.mode == Mode::Edit {
            self.editor.iter_lines().map(str::to_string).collect()
        } else {
            self.document().map(|document| (0..document.line_count()).map(|line| document.line(line).unwrap_or("").to_string()).collect()).unwrap_or_default()
        }
    }

    fn annotation_line(&self, line: usize) -> Option<String> {
        if self.editor.mode == Mode::Edit {
            self.editor.line(line).map(str::to_string)
        } else {
            self.document().and_then(|document| document.line(line)).map(str::to_string)
        }
    }

    /// Whether highlights can be made or changed here: a Markdown note, in the note view or its editor.
    pub fn annotations_available(&self) -> bool {
        matches!(self.active_document_kind(), Some(crate::vault::VaultFileKind::Markdown)) && !self.design_view_active()
    }

    /// The selected source range of the pane in use (`end` exclusive), in any editing mode.
    pub fn annotation_selection(&self) -> Option<(SourcePos, SourcePos)> {
        match self.editor.mode {
            Mode::Normal => self.content_selection_range(),
            Mode::Edit => {
                if self.state.config.editor.mode == EditingMode::Helix {
                    let selection = self.editor.helix_primary().filter(|selection| selection.anchor != selection.head)?;
                    let (start, end) = selection.range(self.editor.helix_text_len());
                    let (start, end) = (self.editor.helix_position(start), self.editor.helix_position(end));
                    return Some(((start.row, start.col), (end.row, end.col)));
                }
                let (start, end) = self.editor.selected_range()?;
                (start != end).then_some(((start.row, start.col), (end.row, end.col)))
            }
        }
    }

    /// The text from `start` to `end` (source positions) on one line, for the comment box's quote.
    pub fn annotation_range_excerpt(&self, start: SourcePos, end: SourcePos) -> String {
        let lines = self.annotation_lines();
        let mut text = String::new();
        for line in start.0..=end.0.min(lines.len().saturating_sub(1)) {
            let source = lines.get(line).map_or("", String::as_str);
            let from = if line == start.0 { notes::byte_of_col(source, start.1) } else { 0 };
            let to = if line == end.0 { notes::byte_of_col(source, end.1) } else { source.len() };
            text.push_str(&notes::visible_text(&source[from.min(to)..to]).replace(notes::COMMENT_MARKER, ""));
            text.push(' ');
        }
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Whether the current selection can be highlighted (it holds prose, not only code or blank lines).
    pub fn can_highlight_selection(&self) -> bool {
        if !self.annotations_available() {
            return false;
        }
        let Some((start, end)) = self.annotation_selection() else { return false };
        let lines = self.annotation_lines();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        notes::can_highlight(&refs, start, end)
    }

    /// The highlight at source `(line, col)` (its text, markers or comment).
    pub fn annotation_at_source(&self, line: usize, col: usize) -> Option<AnnotationRef> {
        let text = self.annotation_line(line)?;
        let lines = self.annotation_lines();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        if !notes::prose_lines(&refs).get(line).copied().unwrap_or(false) {
            return None;
        }
        notes::annotation_covering(&text, notes::byte_of_col(&text, col)).map(|annotation| AnnotationRef { line, start: annotation.range.start })
    }

    /// The first highlight on the source line of the note's cursor item.
    pub fn annotation_on_content_cursor(&self) -> Option<AnnotationRef> {
        let line = self.document.content_items.get(self.document.content_cursor)?.source_line();
        self.annotation_entries().into_iter().find(|entry| entry.annotation.line == line).map(|entry| entry.annotation)
    }

    /// The highlight `annotation` refers to, re-read from the current text (with its line).
    pub fn resolve_annotation(&self, annotation: AnnotationRef) -> Option<(String, Annotation)> {
        let line = self.annotation_line(annotation.line)?;
        let found = notes::line_annotations(&line).into_iter().find(|candidate| candidate.range.start == annotation.start || candidate.range.contains(&annotation.start))?;
        Some((line, found))
    }

    pub fn annotation_comment(&self, annotation: AnnotationRef) -> Option<String> {
        let (line, found) = self.resolve_annotation(annotation)?;
        found.comment_text(&line)
    }

    /// Every highlight of the active document in document order.
    pub fn annotation_entries(&self) -> Vec<AnnotationEntry> {
        let lines = self.annotation_lines();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        notes::document_annotations(&refs)
            .into_iter()
            .map(|located| {
                let line = refs[located.line];
                AnnotationEntry { annotation: AnnotationRef { line: located.line, start: located.annotation.range.start }, color: located.annotation.color, text: plain_excerpt(line, &located.annotation), comment: located.annotation.comment_text(line) }
            })
            .collect()
    }

    /// Apply `edit` to the active document through the normal editing path. `cursor` is where the editor's
    /// cursor goes afterwards. Returns whether the text changed.
    pub fn apply_annotation_edit(&mut self, edit: LineEdit, cursor: SourcePos) -> bool {
        if self.editor.mode == Mode::Edit {
            let changed = self.editor.replace_lines(edit.first, &edit.lines, crate::editor::Position::new(cursor.0, cursor.1));
            if changed {
                self.request_highlight_update();
                self.update_editor_block();
            }
            return changed;
        }
        let Some(document) = self.document() else { return false };
        let (Some(first), Some(last)) = (document.line_range(edit.first), document.line_range(edit.last)) else { return false };
        let before = document.body().to_string();
        let mut body = before.clone();
        body.replace_range(first.start()..last.end(), &edit.text());
        if body == before {
            return false;
        }
        let saved_cursor = self.document.content_cursor;
        let note = self.document.active_note_id;
        if !self.persist_active_body(body.clone()) {
            return false;
        }
        self.document.annotations.undo.push(ViewEdit { note, before, after: body });
        self.document.annotations.redo.clear();
        self.clear_content_selection();
        self.update_content_items();
        self.document.content_cursor = saved_cursor.min(self.document.content_items.len().saturating_sub(1));
        true
    }

    /// Highlight the current selection in `color`, with `comment` on the last highlight.
    pub fn highlight_current_selection(&mut self, color: HighlightColor, comment: Option<&str>) -> bool {
        if self.refuse_if_read_only() {
            return false;
        }
        let Some((start, end)) = self.annotation_selection() else {
            self.show_error_toast("Select some text to highlight");
            return false;
        };
        self.highlight_range(start, end, color, comment)
    }

    fn highlight_range(&mut self, start: SourcePos, end: SourcePos, color: HighlightColor, comment: Option<&str>) -> bool {
        if self.refuse_if_read_only() || !self.annotations_available() {
            return false;
        }
        let lines = self.annotation_lines();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let Some(edit) = notes::highlight_selection(&refs, start, end, color, comment) else {
            self.show_error_toast("Nothing highlightable in the selection (code can't be highlighted)");
            return false;
        };
        let cursor = (edit.last, 0);
        self.apply_annotation_edit(edit, cursor)
    }

    /// Rewrite the line of `annotation` with `change`.
    fn change_annotation(&mut self, annotation: AnnotationRef, change: impl FnOnce(&str, &Annotation) -> String) -> bool {
        let Some((line, found)) = self.resolve_annotation(annotation) else { return false };
        let updated = change(&line, &found);
        let col = notes::col_of_byte(&updated, found.range.start.min(updated.len()));
        self.apply_annotation_edit(LineEdit { first: annotation.line, last: annotation.line, lines: vec![updated] }, (annotation.line, col))
    }

    pub fn set_annotation_comment(&mut self, annotation: AnnotationRef, comment: Option<&str>) -> bool {
        self.change_annotation(annotation, |line, found| notes::set_comment(line, found, comment))
    }

    pub fn set_annotation_color(&mut self, annotation: AnnotationRef, color: HighlightColor) -> bool {
        self.change_annotation(annotation, |line, found| notes::set_color(line, found, color))
    }

    /// Remove the highlight's markers and comment, keeping its text.
    pub fn remove_annotation(&mut self, annotation: AnnotationRef) -> bool {
        self.close_annotation_popover();
        self.change_annotation(annotation, notes::remove_annotation)
    }

    pub fn copy_annotation_comment(&mut self, annotation: AnnotationRef) {
        match self.annotation_comment(annotation) {
            Some(comment) => self.copy_text_to_clipboard(&comment, "the comment"),
            None => self.show_error_toast("This highlight has no comment"),
        }
    }

    /// Undo the last highlight change made in the rendered note. Returns whether anything was undone.
    pub fn undo_view_annotation(&mut self) -> bool {
        self.step_view_history(true)
    }

    pub fn redo_view_annotation(&mut self) -> bool {
        self.step_view_history(false)
    }

    fn step_view_history(&mut self, undo: bool) -> bool {
        let note = self.document.active_note_id;
        let current = self.document().map(|document| document.body().to_string());
        let stack = if undo { &mut self.document.annotations.undo } else { &mut self.document.annotations.redo };
        let Some(position) = stack.iter().rposition(|edit| edit.note == note) else { return false };
        let edit = stack.remove(position);
        let (expected, target) = if undo { (&edit.after, &edit.before) } else { (&edit.before, &edit.after) };
        if current.as_ref() != Some(expected) {
            // The note changed some other way since: its history no longer applies.
            self.document.annotations.undo.retain(|edit| edit.note != note);
            self.document.annotations.redo.retain(|edit| edit.note != note);
            self.show_error_toast("The note changed since; nothing to undo");
            return false;
        }
        let saved_cursor = self.document.content_cursor;
        if !self.persist_active_body(target.clone()) {
            return false;
        }
        if undo {
            self.document.annotations.redo.push(edit);
        } else {
            self.document.annotations.undo.push(edit);
        }
        self.close_annotation_popover();
        self.clear_content_selection();
        self.update_content_items();
        self.document.content_cursor = saved_cursor.min(self.document.content_items.len().saturating_sub(1));
        self.show_toast(if undo { "Undid highlight change" } else { "Redid highlight change" }, ToastKind::Info);
        true
    }

    /// Whether the view undo stack has an entry for the active note.
    pub fn has_view_annotation_history(&self, redo: bool) -> bool {
        let note = self.document.active_note_id;
        let stack = if redo { &self.document.annotations.redo } else { &self.document.annotations.undo };
        stack.iter().any(|edit| edit.note == note)
    }

    /// Open the comment box to highlight the current selection in `color` with a comment.
    pub fn open_comment_for_selection(&mut self, color: HighlightColor) -> bool {
        if self.refuse_if_read_only() {
            return false;
        }
        if !self.can_highlight_selection() {
            self.show_error_toast("Select some text to highlight");
            return false;
        }
        let Some((start, end)) = self.annotation_selection() else { return false };
        self.document.annotations.dialog = Some(CommentDialog::new(CommentTarget::NewHighlight { start, end, color }, String::new()));
        self.state.dialog = DialogState::AnnotationComment;
        true
    }

    /// Open the comment box on an existing highlight, filled with its comment.
    pub fn open_comment_for(&mut self, annotation: AnnotationRef) -> bool {
        if self.resolve_annotation(annotation).is_none() {
            return false;
        }
        self.close_annotation_popover();
        let text = self.annotation_comment(annotation).unwrap_or_default();
        self.document.annotations.dialog = Some(CommentDialog::new(CommentTarget::Existing(annotation), text));
        self.state.dialog = DialogState::AnnotationComment;
        true
    }

    pub fn close_comment_dialog(&mut self) {
        self.document.annotations.dialog = None;
        if self.state.dialog == DialogState::AnnotationComment {
            self.state.dialog = DialogState::None;
        }
    }

    /// Save the comment box: highlight-and-comment, or set the comment of the highlight it was opened on.
    pub fn submit_comment_dialog(&mut self) -> bool {
        let Some(dialog) = self.document.annotations.dialog.take() else { return false };
        self.close_comment_dialog();
        let comment = dialog.text.trim().to_string();
        match dialog.target {
            CommentTarget::NewHighlight { start, end, color } => self.highlight_range(start, end, color, Some(&comment)),
            CommentTarget::Existing(annotation) => self.set_annotation_comment(annotation, (!comment.is_empty()).then_some(comment.as_str())),
        }
    }

    pub fn open_annotation_popover(&mut self, annotation: AnnotationRef, anchor: (u16, u16), pinned: bool) -> bool {
        if self.annotation_comment(annotation).is_none() {
            return false;
        }
        if let Some(open) = self.document.annotations.popover.as_mut().filter(|open| open.annotation == annotation) {
            open.pinned |= pinned;
            return true;
        }
        self.document.annotations.popover = Some(AnnotationPopover { annotation, note: self.document.active_note_id, anchor, pinned, scroll: 0, area: Rect::default() });
        true
    }

    pub fn close_annotation_popover(&mut self) {
        self.document.annotations.popover = None;
    }

    /// Whether the outline pane shows the highlights list right now.
    pub fn annotation_list_shown(&self) -> bool {
        self.document.annotations.list_open && self.annotations_available()
    }

    /// Switch the outline pane between headings and the list of highlights.
    pub fn toggle_annotation_list(&mut self) {
        let state = &mut self.document.annotations;
        state.list_open = !state.list_open;
        if state.list_open {
            if state.list_state.selected().is_none() {
                state.list_state.select(Some(0));
            }
            if self.is_outline_minimized() {
                self.toggle_outline_collapsed();
            }
        }
        self.state.status_message = Some(if self.document.annotations.list_open { "Showing highlights and comments" } else { "Showing outline" }.to_string());
    }

    pub fn annotation_list_move(&mut self, delta: isize) {
        let len = self.annotation_entries().len();
        if len == 0 {
            return;
        }
        let current = self.document.annotations.list_state.selected().unwrap_or(0) as isize;
        self.document.annotations.list_state.select(Some((current + delta).rem_euclid(len as isize) as usize));
    }

    /// Jump to highlight `index` of the list: the note's cursor (or the editor's) goes to it.
    pub fn jump_to_annotation(&mut self, index: usize) -> bool {
        let Some(entry) = self.annotation_entries().into_iter().nth(index) else { return false };
        self.document.annotations.list_state.select(Some(index));
        let line = entry.annotation.line;
        if self.editor.mode == Mode::Edit {
            let col = self.annotation_line(line).map_or(0, |text| notes::col_of_byte(&text, entry.annotation.start));
            self.editor.set_cursor(line, col);
            self.update_editor_block();
        } else {
            let item = self.content_cursor_for_source_line(line);
            self.reveal_content_item(item);
            self.document.content_cursor = item;
            self.document.selected_link_index = 0;
            self.document.content_viewport_pinned = false;
            self.state.focus = Focus::Content;
        }
        true
    }

    /// Unfold whatever hides content item `item` (a folded heading above it).
    fn reveal_content_item(&mut self, item: usize) {
        if self.is_content_item_visible(item) {
            return;
        }
        let headings: Vec<usize> = self.document.heading_fold_states.iter().filter(|(_, folded)| **folded).map(|(heading, _)| *heading).collect();
        for heading in headings {
            if self.get_heading_children_range(heading).contains(&item) {
                self.document.heading_fold_states.insert(heading, false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_comment_box_edits_multi_line_text_by_character() {
        let mut dialog = CommentDialog::new(CommentTarget::Existing(AnnotationRef { line: 0, start: 0 }), "ab".to_string());
        assert_eq!(dialog.cursor, 2);
        dialog.insert("\nc宽");
        assert_eq!((dialog.text.as_str(), dialog.cursor_line_col()), ("ab\nc宽", (1, 2)));
        dialog.move_vertical(false);
        assert_eq!(dialog.cursor_line_col(), (0, 2));
        dialog.move_line_edge(false);
        dialog.delete();
        assert_eq!(dialog.text, "b\nc宽");
        dialog.move_vertical(true);
        dialog.move_line_edge(true);
        dialog.backspace();
        assert_eq!(dialog.text, "b\nc");
    }

    #[test]
    fn list_excerpts_drop_inline_markup() {
        let line = "==**bold** and [[Wiki]] `x` [label](http://x.test)==";
        let annotation = &notes::line_annotations(line)[0];
        assert_eq!(plain_excerpt(line, annotation), "bold and Wiki x label");
    }
}
