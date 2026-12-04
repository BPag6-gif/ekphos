//! Developer-mode design files (`Name.design.md`): the open file's drawing editor, its documentation
//! editor, and saving both back into the one file.
//!
//! While a design file is open with developer mode on, the content pane draws `structured.design.editor`
//! (see `crate::design`) and the outline pane draws the app's own live editor (`self.editor`) holding only
//! the documentation part. That editor stays loaded in Normal mode (always live); Edit mode means "typing
//! in the documentation". Every save composes the fenced drawing and the documentation into one body;
//! the documentation bytes are reused verbatim until the documentation is actually edited.

use super::*;
use crate::design::{format, DesignEditor, DesignFile, Tool};

/// Quiet period after the last change before an automatic save.
pub const DESIGN_AUTOSAVE_DELAY: std::time::Duration = std::time::Duration::from_millis(600);

/// A clickable item in the design pane's tool strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesignStripButton {
    Tool(Tool),
    Undo,
    Redo,
    Charset,
    Copy,
}

#[derive(Debug, Clone, Default)]
pub struct DesignViewState {
    pub editor: DesignEditor,
    /// The design file this state belongs to (None: no design file is open in the design view).
    pub note_id: Option<NoteId>,
    pub path: Option<PathBuf>,
    /// The file as last read or written; its `documentation` holds the exact bytes.
    pub file: DesignFile,
    /// `self.editor.text()` for that documentation (to tell an edited documentation from the original).
    pub documentation_text: String,
    pub saved_body: String,
    pub saved_revision: u64,
    pub saved_documentation_revision: u64,
    pub seen_generation: u64,
    /// The documentation editor revision the autosave countdown last saw (typing restarts the countdown).
    pub watched_documentation_revision: u64,
    pub dirty_since: Option<std::time::Instant>,
    /// Top-left canvas cell shown in the pane.
    pub scroll: (i32, i32),
    /// Where the grid was drawn and where each strip item is (written by the renderer, for the mouse).
    pub canvas_area: Rect,
    pub strip_area: Rect,
    pub strip_rects: Vec<(Rect, DesignStripButton)>,
    /// Middle-button pan: the press position and the scroll at that moment.
    pub pan_drag: Option<((u16, u16), (i32, i32))>,
    /// A left-button gesture started on the canvas and has not been released.
    pub pointer_held: bool,
    /// The next typed character becomes the freeform brush.
    pub awaiting_brush: bool,
}

impl App {
    /// Whether the design view replaces the content and outline panes: developer mode is on and the open
    /// document is a design file.
    pub fn design_view_active(&self) -> bool {
        self.state.config.general.developer_mode && self.active_document_kind() == Some(crate::vault::VaultFileKind::Design)
    }

    /// The design view is active and its state is loaded for the open note.
    pub fn design_loaded(&self) -> bool {
        self.design_view_active() && self.structured.design.note_id.is_some() && self.structured.design.note_id == self.current_note().map(|note| note.id)
    }

    /// Bring the design state in line with the open document: load it when a design file opens, save and
    /// drop it when one closes, reload it when the file changed on disk. Cheap when nothing changed.
    pub(crate) fn sync_design_view(&mut self) {
        let wanted = if self.design_view_active() { self.current_note().map(|note| (note.id, note.file_path.clone())) } else { None };
        let loaded = self.structured.design.note_id;
        match (loaded, wanted.as_ref().map(|(id, _)| *id)) {
            (None, None) => {}
            (Some(loaded), Some(wanted)) if loaded == wanted => {
                if self.document.document_generation == self.structured.design.seen_generation {
                    return;
                }
                self.structured.design.seen_generation = self.document.document_generation;
                let external = self.current_body().is_some_and(|body| body != self.structured.design.saved_body);
                if external && self.structured.design.dirty_since.is_none() && self.editor.mode == Mode::Normal && !self.structured.design.editor.is_dragging() {
                    let keep = (self.structured.design.editor.tool, self.structured.design.editor.brush, self.structured.design.scroll);
                    self.structured.design.note_id = None;
                    if let Some((wanted, path)) = self.current_note().map(|note| (note.id, note.file_path.clone())) {
                        self.activate_design(wanted, path);
                    }
                    (self.structured.design.editor.tool, self.structured.design.editor.brush, self.structured.design.scroll) = keep;
                }
            }
            _ => {
                if loaded.is_some() {
                    self.deactivate_design();
                }
                if let Some((note_id, path)) = wanted {
                    self.activate_design(note_id, path);
                }
            }
        }
    }

    fn activate_design(&mut self, note_id: NoteId, path: Option<PathBuf>) {
        // Never start from an unloaded body: the first save would overwrite the file with nothing.
        let Some(body) = self.current_body().map(str::to_string) else { return };
        let file = format::parse(&body);
        let previous = std::mem::take(&mut self.structured.design);
        let mut editor = DesignEditor::from_text(&file.drawing, file.ascii);
        editor.tool = previous.editor.tool;
        editor.brush = previous.editor.brush;
        if self.editor.mode == Mode::Edit {
            self.editor.helix_end();
            self.editor.mode = Mode::Normal;
        }
        self.install_editor(documentation_lines(&file.documentation));
        self.editor.set_cursor(0, 0);
        self.editor.set_scroll_offset(0);
        self.editor.editor_scroll_top = 0;
        self.editor.set_cursor_shape(CursorShape::Bar);
        self.structured.design = DesignViewState {
            saved_revision: editor.revision(),
            editor,
            note_id: Some(note_id),
            path,
            documentation_text: self.editor.text(),
            saved_documentation_revision: self.editor.revision(),
            watched_documentation_revision: self.editor.revision(),
            file,
            saved_body: body,
            seen_generation: self.document.document_generation,
            ..DesignViewState::default()
        };
        self.update_editor_block();
        self.request_highlight_update();
    }

    /// Save pending changes and release the design state (the documentation editor is emptied).
    fn deactivate_design(&mut self) {
        self.flush_design();
        if self.editor.mode == Mode::Edit {
            self.editor.helix_end();
            self.editor.helix.reset_transient();
            self.editor.vim.reset_pending();
            self.editor.vim.command_buffer.clear();
            self.editor.vim.mode = VimMode::Normal;
            self.editor.mode = Mode::Normal;
        }
        self.editor.replace(Editor::new_with_clipboard(vec![String::new()], Arc::clone(&self.dependencies.clipboard)));
        let tool = self.structured.design.editor.tool;
        let brush = self.structured.design.editor.brush;
        self.structured.design = DesignViewState::default();
        self.structured.design.editor.tool = tool;
        self.structured.design.editor.brush = brush;
    }

    /// The documentation editor's text differs from the last saved documentation.
    pub fn design_documentation_modified(&self) -> bool {
        self.editor.revision() != self.structured.design.saved_documentation_revision && self.editor.text() != self.structured.design.documentation_text
    }

    fn design_dirty(&self) -> bool {
        let design = &self.structured.design;
        design.note_id.is_some() && (design.editor.revision() != design.saved_revision || self.editor.revision() != design.saved_documentation_revision)
    }

    /// Restart the autosave countdown after a change (the save happens once changes pause).
    pub fn design_changed(&mut self) {
        if self.design_dirty() {
            self.structured.design.dirty_since = Some(self.dependencies.clock.now());
        }
    }

    /// The file body for the current drawing and documentation.
    fn design_body(&self) -> (String, String, String) {
        let design = &self.structured.design;
        let text = self.editor.text();
        let documentation = if text == design.documentation_text {
            design.file.documentation.clone()
        } else if text.is_empty() {
            String::new()
        } else if design.file.documentation.is_empty() || design.file.documentation.ends_with('\n') {
            format!("{text}\n")
        } else {
            text.clone()
        };
        let file = DesignFile { prefix: design.file.prefix.clone(), drawing: design.editor.to_text(), ascii: design.editor.ascii, documentation };
        (format::serialize(&file), file.documentation, text)
    }

    /// Write the drawing and documentation to the design file now. Returns false on failure (toasted).
    pub fn persist_design(&mut self) -> bool {
        let (Some(note_id), Some(path)) = (self.structured.design.note_id, self.structured.design.path.clone()) else { return false };
        let (body, documentation, documentation_text) = self.design_body();
        let is_current = self.current_note().map(|note| note.id) == Some(note_id);
        // A design file deleted or moved away while closed is not resurrected by a late save.
        if !is_current && !path.exists() {
            self.structured.design.dirty_since = None;
            return false;
        }
        if body != self.structured.design.saved_body || !path.exists() {
            if is_current {
                if !self.persist_active_body(body.clone()) {
                    return false;
                }
            } else {
                if let Err(error) = crate::vault::save_note(&path, &body) {
                    self.show_error_toast(format!("Could not save design: {error}"));
                    return false;
                }
                self.refresh_note_after_external_save(note_id);
            }
        }
        let design = &mut self.structured.design;
        design.file.documentation = documentation;
        design.file.drawing = design.editor.to_text();
        design.file.ascii = design.editor.ascii;
        design.documentation_text = documentation_text;
        design.saved_body = body;
        design.saved_revision = design.editor.revision();
        design.saved_documentation_revision = self.editor.revision();
        design.dirty_since = None;
        design.seen_generation = self.document.document_generation;
        true
    }

    /// Catalogue bookkeeping after writing a note that is no longer the open one.
    fn refresh_note_after_external_save(&mut self, note_id: NoteId) {
        self.vault.body_cache.invalidate(note_id);
        if let Ok(catalog_note) = self.vault.refresh_note(note_id) {
            if let Some(index) = self.note_index_for_id(note_id) {
                let note = &mut self.vault.notes[index];
                note.file_size = catalog_note.metadata.file_size;
                note.modified_time = catalog_note.modified_time;
                note.created_time = catalog_note.created_time;
                note.frontmatter = catalog_note.has_frontmatter.then(|| catalog_note.metadata.frontmatter.into());
                note.content_start_line = catalog_note.content_start_line;
            }
        }
        self.invalidate_graph_service();
    }

    /// Save now if anything changed since the last save.
    pub fn flush_design(&mut self) {
        if !self.design_dirty() {
            self.structured.design.dirty_since = None;
        } else if self.structured.design.editor.revision() != self.structured.design.saved_revision || self.design_documentation_modified() {
            self.persist_design();
        } else {
            // The documentation was edited back to its saved text: nothing to write.
            self.structured.design.saved_documentation_revision = self.editor.revision();
            self.structured.design.dirty_since = None;
        }
    }

    /// Background tick: start the countdown for documentation edits and save once the quiet period passed.
    /// Returns (saved, time until the pending save).
    pub(crate) fn poll_design_autosave(&mut self) -> (bool, Option<std::time::Duration>) {
        if self.structured.design.note_id.is_none() {
            return (false, None);
        }
        let revision = self.editor.revision();
        if revision != self.structured.design.watched_documentation_revision {
            // Typing in the documentation restarts the countdown, like drawing does.
            self.structured.design.watched_documentation_revision = revision;
            self.design_changed();
        } else if self.structured.design.dirty_since.is_none() && self.design_dirty() {
            self.design_changed();
        }
        let Some(since) = self.structured.design.dirty_since else { return (false, None) };
        let elapsed = self.dependencies.clock.now().saturating_duration_since(since);
        if elapsed < DESIGN_AUTOSAVE_DELAY || self.structured.design.editor.is_dragging() {
            return (false, Some(DESIGN_AUTOSAVE_DELAY.saturating_sub(elapsed).max(std::time::Duration::from_millis(1))));
        }
        self.flush_design();
        if self.structured.design.dirty_since.is_some() {
            // The save failed (already reported): try again after another quiet period, not every tick.
            self.structured.design.dirty_since = Some(self.dependencies.clock.now());
        }
        (true, None)
    }

    /// Start typing in the documentation pane.
    pub fn design_enter_documentation_edit(&mut self) {
        if !self.design_loaded() {
            return;
        }
        self.structured.design.editor.finish_text();
        self.design_changed();
        self.editor.mode = Mode::Edit;
        self.state.focus = Focus::Outline;
        if self.state.config.editor.mode == EditingMode::Helix {
            self.editor.helix_begin();
        }
        self.editor.set_cursor_shape(if self.state.config.editor.mode == EditingMode::Standard { CursorShape::Bar } else { CursorShape::Block });
        self.update_editor_block();
        self.request_highlight_update();
    }

    /// Stop typing in the documentation: `save` writes it, otherwise the last saved text is restored.
    pub fn design_leave_documentation_edit(&mut self, save: bool) -> bool {
        if save && !self.persist_design() {
            return false;
        }
        self.editor.helix_end();
        self.editor.helix.reset_transient();
        self.end_buffer_search();
        self.editor.vim.reset_pending();
        self.editor.vim.command_buffer.clear();
        self.editor.vim.mode = VimMode::Normal;
        self.editor.mode = Mode::Normal;
        if !save && self.design_documentation_modified() {
            let (row, _) = self.editor.cursor();
            let scroll = self.editor.scroll_offset();
            self.install_editor(documentation_lines(&self.structured.design.file.documentation));
            let row = row.min(self.editor.line_count().saturating_sub(1));
            self.editor.set_cursor(row, 0);
            let last_line = self.editor.line_count().saturating_sub(1);
            self.editor.set_scroll_offset(scroll.min(last_line));
            self.structured.design.documentation_text = self.editor.text();
            self.structured.design.saved_documentation_revision = self.editor.revision();
        }
        self.editor.set_cursor_shape(CursorShape::Bar);
        self.update_editor_block();
        true
    }

    /// The documentation pane's frame: titled "Documentation" (with the editing mode while typing).
    pub(crate) fn documentation_block(&self) -> Block<'static> {
        let editing = self.editor.mode == Mode::Edit;
        let title = if !editing {
            " Documentation ".to_string()
        } else {
            let mode = match self.state.config.editor.mode {
                EditingMode::Standard => "EDITING".to_string(),
                EditingMode::Vim => self.editor.vim.mode.display_name().to_string(),
                EditingMode::Helix => format!("HELIX {}", self.editor.helix.mode.label()),
            };
            format!(" Documentation · {mode} ")
        };
        let focused = editing || self.state.focus == Focus::Outline;
        let accent = if editing { self.editor.block_accent } else { self.state.theme.primary };
        PanelFrame { style: self.state.config.style, theme: &self.state.theme, title, focused, accent, surface: panel_surface(&self.state.config, &self.state.theme, SurfaceKind::Content) }.block()
    }

    /// Flip developer mode (persisted). Turning it on while a design file is open switches to the design
    /// view; turning it off saves the drawing and shows the file as Markdown again.
    pub fn toggle_developer_mode(&mut self) {
        let was_design = self.design_view_active();
        if !was_design && self.editor.mode == Mode::Edit && self.active_document_kind() == Some(crate::vault::VaultFileKind::Design) {
            // Editing the raw Markdown of a design file: save it first so the design view starts from it.
            self.save_edit();
        }
        if was_design {
            self.deactivate_design();
        }
        self.state.config.general.developer_mode = !self.state.config.general.developer_mode;
        if let Err(error) = self.state.config.save_to_dir(&self.dependencies.config_dir) {
            self.show_error_toast(format!("Could not save the developer mode setting: {error}"));
        }
        let row_count = self.sidebar_row_count();
        if self.vault.selected_sidebar_index >= row_count {
            self.vault.selected_sidebar_index = row_count.saturating_sub(1);
        }
        self.update_content_items();
        self.sync_design_view();
    }

    /// Create `name.design.md` (in the selected folder) and open it. Needs developer mode. Returns false
    /// with `state.dialog_error` set when the name is invalid or taken.
    pub fn create_design_file(&mut self, name: &str) -> bool {
        if !self.state.config.general.developer_mode {
            self.state.dialog_error = Some("Design files need developer mode".to_string());
            return false;
        }
        self.create_document(name, crate::vault::VaultFileKind::Design)
    }

    /// Put `text` on the system clipboard and confirm with a toast.
    pub fn design_copy(&mut self, text: String, what: &str) {
        match self.dependencies.clipboard.set_text(&text) {
            Ok(()) => self.show_toast(format!("Copied {what}"), ToastKind::Success),
            Err(error) => self.show_error_toast(format!("Could not copy: {error}")),
        }
    }
}

/// The documentation as editor lines (the same split the note snapshot uses; at least one line).
fn documentation_lines(documentation: &str) -> Vec<String> {
    let snapshot = DocumentSnapshot::new(Arc::from(documentation));
    let lines: Vec<String> = (0..snapshot.line_count()).filter_map(|line| snapshot.line(line).map(str::to_owned)).collect();
    if lines.is_empty() {
        vec![String::new()]
    } else {
        lines
    }
}
