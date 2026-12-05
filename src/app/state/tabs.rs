//! Document tabs: several documents open at once in the content pane, one tab each, after barbar.nvim's
//! buffer line (icon, name, modified dot, close button, click and drag) with VS Code's preview tabs.
//!
//! A tab names a file by path and remembers how it was left ([`TabView`]: mode, scroll, cursor, selection,
//! folds, the edit buffer with its undo history, a spreadsheet's cell cursors, a canvas' camera). Exactly one
//! tab is *active*: its document is the one the rest of the application shows (`vault.selected_note`), so every
//! other feature (outline, annotations, search, selection, big headings, images, the toolbar) keeps working on
//! "the open document" unchanged.
//!
//! Two things keep the tab list and the open document in step:
//! - [`App::tab_activate`] (a click, the tab keys) switches the open document to a tab and restores its view;
//! - [`App::tabs_reconcile`] runs after every input event and before every frame, and notices that the open
//!   document changed by any other route (the file tree, a link, the search picker, history, a deleted note):
//!   it focuses the tab that already shows that file, or replaces the *preview* tab, or opens a new one.
//!
//! What a tab remembers is captured by [`App::tabs_capture_outgoing`], called from the single place where the
//! open document is replaced (`load_note_body`), while the old document's state is still intact.
//!
//! The tab bar is drawn by `ui::tab_bar`; its horizontal scrolling goes through `ui::row_viewport` (each tab is
//! a unit as many "rows" tall as it is columns wide), so there is still one scroll implementation.
use super::*;
use crate::ui::row_viewport::{RowViewport, WheelQueue};
use std::collections::HashMap;

/// How many closed tabs "reopen closed tab" remembers.
const CLOSED_HISTORY: usize = 20;

/// How a tab was left: everything restored when it becomes the open document again.
#[derive(Default)]
pub struct TabView {
    /// The edit buffer (text, undo history, cursor, scroll) when the tab was left in Edit mode.
    pub edit: Option<Editor>,
    pub content_cursor: usize,
    pub content_scroll_offset: usize,
    pub content_scroll_rows: (usize, u16),
    pub content_viewport_pinned: bool,
    pub selection: Option<ContentSelection>,
    pub selected_link_index: usize,
    pub heading_folds: HashMap<usize, bool>,
    pub callout_folds: HashMap<usize, bool>,
    pub details_open: HashMap<usize, bool>,
    /// A spreadsheet's active sheet and every sheet's cell cursor.
    pub sheet: Option<(usize, Vec<crate::app::SheetCursor>)>,
    pub canvas: Option<CanvasCamera>,
    /// A PDF's page, colours and search (its viewer is closed while the tab is not shown).
    pub pdf: Option<PdfMemento>,
    /// A table's scroll position and wrap mode.
    pub csv: Option<CsvMemento>,
}

/// A canvas' camera and selection (and its undo history while the file is unchanged).
pub struct CanvasCamera {
    pub viewport_x: f64,
    pub viewport_y: f64,
    pub zoom: f64,
    pub selected_node: usize,
    pub fingerprint: Option<crate::vault::FileFingerprint>,
    pub undo: Vec<crate::canvas::Canvas>,
    pub redo: Vec<crate::canvas::Canvas>,
}

pub struct Tab {
    pub path: PathBuf,
    /// Pinned tabs sit leftmost, show a pin instead of a close button and survive "close others".
    pub pinned: bool,
    /// A preview tab (italic title) is replaced by the next document opened from the file tree; editing it,
    /// double-clicking it or pinning it makes it permanent.
    pub preview: bool,
    /// The tab's document has unsaved edits (only a document in Edit mode can).
    pub modified: bool,
    pub(crate) view: TabView,
    /// `(buffer revision, file size, file time)` the `modified` flag of the active tab was computed for.
    modified_key: Option<(u64, u64, Option<std::time::SystemTime>)>,
}

impl Tab {
    fn new(path: PathBuf, preview: bool) -> Self {
        Self { path, pinned: false, preview, modified: false, view: TabView::default(), modified_key: None }
    }
}

/// A closed tab, for "reopen closed tab".
#[derive(Debug, Clone, PartialEq)]
pub struct ClosedTab {
    pub path: PathBuf,
    pub pinned: bool,
    pub index: usize,
}

/// What waits for the unsaved-changes dialog to be answered.
#[derive(Debug, Clone, PartialEq)]
pub enum PendingTabAction {
    Close(PathBuf),
    Quit,
}

/// Where a tab was drawn in the last frame.
#[derive(Debug, Clone, PartialEq)]
pub struct TabHit {
    pub index: usize,
    /// The visible part of the tab.
    pub rect: Rect,
    /// The close button (or the pin of a pinned tab), when it is visible.
    pub close: Option<Rect>,
}

pub struct TabsState {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub closed: Vec<ClosedTab>,
    /// The next document to open gets a tab of its own instead of replacing the preview tab.
    pub new_tab_requested: bool,
    pub pending: Option<PendingTabAction>,
    /// The tab list changed since it was last written to disk.
    pub dirty: bool,
    /// Geometry of the last frame.
    pub bar: Rect,
    pub hits: Vec<TabHit>,
    pub scroll_left: Option<Rect>,
    pub scroll_right: Option<Rect>,
    /// First visible tab and the columns of it scrolled off the left (see `ui::row_viewport`).
    pub viewport: RowViewport,
    pub wheel: WheelQueue,
    /// `(active tab, tab count, bar width)` the bar last scrolled the active tab into view for.
    pub(crate) followed: Option<(usize, usize, u16)>,
    /// The catalog generation the tab list was last checked for vanished files at.
    pub(crate) pruned_at: u64,
    pub hover: Option<usize>,
    /// The tab being dragged to a new place.
    pub drag: Option<usize>,
    pub last_tree_click: Option<(std::time::Instant, usize)>,
    pub last_tab_click: Option<(std::time::Instant, usize)>,
}

impl Default for TabsState {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active: 0,
            closed: Vec::new(),
            new_tab_requested: false,
            pending: None,
            dirty: false,
            bar: Rect::default(),
            hits: Vec::new(),
            scroll_left: None,
            scroll_right: None,
            viewport: RowViewport::default(),
            wheel: WheelQueue::default(),
            followed: None,
            pruned_at: u64::MAX,
            hover: None,
            drag: None,
            last_tree_click: None,
            last_tab_click: None,
        }
    }
}

/// What the file `tabs.json` in the cache folder holds.
#[derive(serde::Serialize, serde::Deserialize)]
struct SavedTabs {
    vault: String,
    active: usize,
    tabs: Vec<SavedTab>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedTab {
    path: String,
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    preview: bool,
}

fn tabs_file(cache_dir: &std::path::Path) -> PathBuf {
    cache_dir.join("tabs.json")
}

/// Whether `editor`'s text differs from what `path` holds on disk (a different number of trailing newlines is not
/// a change: the editor keeps an empty last line that the file's last newline stands for).
fn editor_differs_from_file(editor: &Editor, path: &std::path::Path) -> bool {
    let Ok(body) = std::fs::read_to_string(path) else { return false };
    editor.text().trim_end_matches('\n') != body.trim_end_matches('\n')
}

impl TabsState {
    /// The tab showing `path`.
    pub fn position_of(&self, path: &std::path::Path) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.path == path)
    }

    /// How many tabs are pinned (they are always the leftmost).
    pub fn pinned_count(&self) -> usize {
        self.tabs.iter().take_while(|tab| tab.pinned).count()
    }

    /// The tab under screen cell `(column, row)` in the last frame.
    pub fn tab_at(&self, column: u16, row: u16) -> Option<usize> {
        let pointer = ratatui::layout::Position::new(column, row);
        self.hits.iter().find(|hit| hit.rect.contains(pointer)).map(|hit| hit.index)
    }
}

impl App {
    /// The tab bar is switched on in `[ui]`.
    pub fn tabs_enabled(&self) -> bool {
        self.state.config.ui.tabs
    }

    /// The bar is drawn: switched on, not hidden by zen mode, and there is a document.
    pub fn tabs_visible(&self) -> bool {
        self.tabs_enabled() && !self.state.zen_mode && !self.state.tabs.tabs.is_empty()
    }

    fn note_for_path(&self, path: &std::path::Path) -> Option<usize> {
        self.vault.notes.iter().position(|note| note.file_path.as_deref() == Some(path))
    }

    /// The label of every tab: the document's title, with its folder in front when another tab has the same
    /// title (as barbar does), so two `index.md` stay apart.
    pub fn tab_titles(&self) -> Vec<String> {
        let tabs = &self.state.tabs.tabs;
        let titles: Vec<String> = tabs.iter().map(|tab| self.note_for_path(&tab.path).map(|note| self.vault.notes[note].title.clone()).filter(|title| !title.is_empty()).unwrap_or_else(|| tab.path.file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default())).collect();
        titles
            .iter()
            .enumerate()
            .map(|(index, title)| {
                let clashes = titles.iter().enumerate().any(|(other, other_title)| other != index && other_title == title);
                match tabs[index].path.parent().and_then(|parent| parent.file_name()).filter(|_| clashes) {
                    Some(folder) => format!("{}/{title}", folder.to_string_lossy()),
                    None => title.clone(),
                }
            })
            .collect()
    }

    /// The label of tab `index` (see [`Self::tab_titles`]).
    pub fn tab_title(&self, index: usize) -> String {
        self.tab_titles().into_iter().nth(index).unwrap_or_default()
    }

    /// The kind of document tab `index` holds (for its icon).
    pub fn tab_kind(&self, index: usize) -> Option<crate::vault::VaultFileKind> {
        let tab = self.state.tabs.tabs.get(index)?;
        self.note_for_path(&tab.path).map(|note| self.vault.notes[note].kind)
    }

    /// Whether tab `index` is the one whose document is open.
    pub fn tab_is_active(&self, index: usize) -> bool {
        self.state.tabs.active == index
    }

    // ---- keeping the tab list in step with the open document ---------------------------------------------

    /// Refresh the active tab's unsaved-changes flag (re-reading the file only when the buffer or the file
    /// changed since the last frame).
    pub fn tabs_refresh_modified(&mut self) {
        let active = self.state.tabs.active;
        let editing = self.editor.mode == Mode::Edit && !self.design_view_active();
        let key = (self.editor.revision(), self.current_note().map_or(0, |note| note.file_size), self.current_note().and_then(|note| note.modified_time));
        let Some(tab) = self.state.tabs.tabs.get(active) else { return };
        if !editing {
            if tab.modified {
                self.state.tabs.tabs[active].modified = false;
            }
            self.state.tabs.tabs[active].modified_key = None;
            return;
        }
        if tab.modified_key == Some(key) {
            return;
        }
        let path = self.state.tabs.tabs[active].path.clone();
        let modified = editor_differs_from_file(&self.editor, &path);
        let tab = &mut self.state.tabs.tabs[active];
        tab.modified = modified;
        tab.modified_key = Some(key);
        // Editing a preview tab makes it permanent, as in VS Code.
        if modified {
            tab.preview = false;
            self.state.tabs.dirty = true;
        }
    }

    /// Put the tab list in step with the open document, after anything may have changed it. Cheap when nothing
    /// did.
    pub fn tabs_reconcile(&mut self) {
        if !self.tabs_enabled() {
            return;
        }
        let Some(path) = self.current_note().and_then(|note| note.file_path.clone()) else {
            self.state.tabs.new_tab_requested = false;
            return;
        };
        if self.state.tabs.tabs.is_empty() {
            self.state.tabs.tabs.push(Tab::new(path.clone(), true));
            self.state.tabs.active = 0;
            self.state.tabs.dirty = true;
        } else if self.state.tabs.tabs.get(self.state.tabs.active).map(|tab| &tab.path) != Some(&path) {
            self.tabs_document_changed(path.clone());
        }
        self.state.tabs.active = self.state.tabs.active.min(self.state.tabs.tabs.len().saturating_sub(1));
        // Entering the editor makes a preview tab permanent.
        if self.editor.mode == Mode::Edit {
            if let Some(tab) = self.state.tabs.tabs.get_mut(self.state.tabs.active) {
                if tab.preview {
                    tab.preview = false;
                    self.state.tabs.dirty = true;
                }
            }
        }
        if self.state.tabs.pruned_at != self.vault.catalog_generation {
            self.state.tabs.pruned_at = self.vault.catalog_generation;
            self.tabs_prune_missing(&path);
        }
        self.tabs_refresh_modified();
    }

    /// The open document is now `path`, which is not the active tab's.
    fn tabs_document_changed(&mut self, path: std::path::PathBuf) {
        let new_tab = std::mem::take(&mut self.state.tabs.new_tab_requested);
        self.state.tabs.dirty = true;
        if let Some(existing) = self.state.tabs.position_of(&path) {
            // The file is already open: focus its tab. Where the navigation did not ask for a position (the
            // file tree, the next-note keys) the tab's own view comes back; a heading link keeps its target.
            self.state.tabs.active = existing;
            let at_start = self.document.content_cursor == 0 && self.document.content_scroll_offset <= 1 && self.editor.mode == Mode::Normal;
            if at_start {
                self.tab_restore_view(existing);
            }
            return;
        }
        let active = self.state.tabs.active;
        let replaceable = !new_tab && self.state.tabs.tabs.get(active).is_some_and(|tab| tab.preview && !tab.pinned);
        if replaceable {
            let tab = &mut self.state.tabs.tabs[active];
            *tab = Tab::new(path, true);
            return;
        }
        let at = (active + 1).max(self.state.tabs.pinned_count()).min(self.state.tabs.tabs.len());
        self.state.tabs.tabs.insert(at, Tab::new(path, !new_tab));
        self.state.tabs.active = at;
    }

    /// Drop tabs whose file is gone (never the open one).
    fn tabs_prune_missing(&mut self, open: &std::path::Path) {
        let before = self.state.tabs.tabs.len();
        let active_path = self.state.tabs.tabs.get(self.state.tabs.active).map(|tab| tab.path.clone());
        self.state.tabs.tabs.retain(|tab| tab.path == open || tab.path.exists() || self.vault.notes.iter().any(|note| note.file_path.as_deref() == Some(tab.path.as_path())));
        if self.state.tabs.tabs.len() != before {
            self.state.tabs.dirty = true;
            self.state.tabs.active = active_path.and_then(|path| self.state.tabs.position_of(&path)).unwrap_or(0);
        }
    }

    /// A file was renamed: its tab (and its place in "reopen") follows it.
    pub(crate) fn tabs_path_renamed(&mut self, old: &std::path::Path, new: &std::path::Path) {
        for tab in &mut self.state.tabs.tabs {
            if tab.path == old {
                tab.path = new.to_path_buf();
                self.state.tabs.dirty = true;
            }
        }
        for closed in &mut self.state.tabs.closed {
            if closed.path == old {
                closed.path = new.to_path_buf();
            }
        }
    }

    /// Make the active tab permanent (a double click on it or on its file).
    pub fn tab_make_permanent(&mut self, index: usize) {
        if let Some(tab) = self.state.tabs.tabs.get_mut(index) {
            if tab.preview {
                tab.preview = false;
                self.state.tabs.dirty = true;
            }
        }
    }

    // ---- remembering and restoring how a tab was left ----------------------------------------------------

    /// Take the edit session out of the editor (buffer, undo history, cursor), leaving the pane in view mode.
    /// `None` when not editing.
    fn stash_edit_session(&mut self) -> Option<Editor> {
        if self.editor.mode != Mode::Edit || self.design_view_active() {
            return None;
        }
        self.editor.cancel_selection();
        self.editor.helix_end();
        self.editor.helix.reset_transient();
        self.end_buffer_search();
        self.editor.vim.reset_pending();
        self.editor.vim.command_buffer.clear();
        self.editor.vim.mode = VimMode::Normal;
        self.editor.highlight_pending = false;
        self.editor.highlight_requested_rows = None;
        if let Some(ref worker) = self.workers.highlight {
            worker.cancel();
        }
        let blank = Editor::new_with_clipboard(vec![String::new()], Arc::clone(&self.dependencies.clipboard));
        let editor = self.editor.take_inner(blank);
        self.editor.mode = Mode::Normal;
        self.editor.edit_preview_position = None;
        self.editor.block_insert_state = None;
        self.editor.pending_operator = None;
        self.editor.pending_delete = None;
        self.editor.wiki_autocomplete = WikiAutocompleteState::None;
        Some(editor)
    }

    /// Remember how the open document is shown, in the tab that holds it. Called just before another document
    /// replaces it (`load_note_body`), while its state is intact; an edit session in progress moves into the tab.
    pub(crate) fn tabs_capture_outgoing(&mut self) {
        if !self.tabs_enabled() || self.state.tabs.tabs.is_empty() {
            return;
        }
        // The document being replaced is the one in `active_note_id`, which is the open note except while a
        // delete or rename is rearranging the list.
        let Some(open_id) = self.document.active_note_id else { return };
        let Some((note_id, kind, path)) = self.vault.notes.iter().find(|note| note.id == open_id).and_then(|note| note.file_path.clone().map(|path| (note.id, note.kind, path))) else { return };
        let Some(index) = self.state.tabs.position_of(&path) else { return };
        let fingerprint = self.document.active_fingerprint;
        let edit = self.stash_edit_session();
        let modified = edit.as_ref().is_some_and(|editor| editor_differs_from_file(editor, &path));
        let sheet = (kind == crate::vault::VaultFileKind::Sheet && self.structured.sheet.loaded_note == Some(note_id) && self.structured.sheet.workbook.is_some()).then(|| (self.structured.sheet.active, self.structured.sheet.cursors.clone()));
        let pdf = if kind == crate::vault::VaultFileKind::Pdf && self.structured.pdf.loaded_note == Some(note_id) { self.pdf_memento() } else { None };
        let csv = if kind == crate::vault::VaultFileKind::Csv && self.structured.csv.loaded_note == Some(note_id) { self.csv_memento() } else { None };
        let canvas = (kind == crate::vault::VaultFileKind::Canvas && self.structured.canvas.document.is_some()).then(|| {
            let canvas = &mut self.structured.canvas;
            CanvasCamera { viewport_x: canvas.viewport_x, viewport_y: canvas.viewport_y, zoom: canvas.zoom, selected_node: canvas.selected_node, fingerprint, undo: std::mem::take(&mut canvas.undo), redo: std::mem::take(&mut canvas.redo) }
        });
        let view = TabView {
            edit,
            content_cursor: self.document.content_cursor,
            content_scroll_offset: self.document.content_scroll_offset,
            content_scroll_rows: self.document.content_scroll_rows,
            content_viewport_pinned: self.document.content_viewport_pinned,
            selection: self.live_content_selection(),
            selected_link_index: self.document.selected_link_index,
            heading_folds: self.document.heading_fold_states.clone(),
            callout_folds: self.document.callout_fold_states.clone(),
            details_open: self.document.details_open_states.clone(),
            sheet,
            canvas,
            pdf,
            csv,
        };
        let tab = &mut self.state.tabs.tabs[index];
        tab.modified = modified;
        tab.modified_key = None;
        tab.view = view;
    }

    /// Bring back how tab `index` was left; the tab's document is already the open one.
    pub(crate) fn tab_restore_view(&mut self, index: usize) {
        let Some(tab) = self.state.tabs.tabs.get_mut(index) else { return };
        let view = std::mem::take(&mut tab.view);
        tab.modified = false;
        self.document.heading_fold_states = view.heading_folds;
        self.document.callout_fold_states = view.callout_folds;
        self.document.details_open_states = view.details_open;
        if let Some((active, cursors)) = view.sheet {
            if self.structured.sheet.workbook.is_some() && self.structured.sheet.loaded_note == self.current_note().map(|note| note.id) {
                self.structured.sheet.apply_restore(active, cursors);
                self.sync_sheet_outline();
            } else {
                self.structured.sheet.restore = Some((active, cursors));
            }
        }
        if let Some(memento) = view.pdf {
            let note = self.current_note().map(|note| note.id);
            match self.structured.pdf.view.as_mut().filter(|_| self.structured.pdf.loaded_note == note) {
                Some(open) => {
                    open.page = memento.page.min(open.pages.saturating_sub(1).max(memento.page));
                    open.invert = memento.invert;
                    if let Some(term) = memento.search {
                        open.set_search(&term);
                    }
                }
                None => self.structured.pdf.restore = Some(memento),
            }
        }
        if let Some(memento) = view.csv {
            let note = self.current_note().map(|note| note.id);
            match self.structured.csv.table.as_mut().filter(|_| self.structured.csv.loaded_note == note) {
                Some(table) => table.restore_position(memento.rows_from, memento.cols_skip, memento.wrap),
                None => self.structured.csv.restore = Some(memento),
            }
        }
        if let Some(camera) = view.canvas {
            let same_file = camera.fingerprint == self.document.active_fingerprint;
            let canvas = &mut self.structured.canvas;
            if let Some(document) = canvas.document.as_ref() {
                canvas.viewport_x = camera.viewport_x;
                canvas.viewport_y = camera.viewport_y;
                canvas.zoom = camera.zoom;
                canvas.selected_node = camera.selected_node.min(document.nodes.len().saturating_sub(1));
                canvas.needs_fit = false;
                if same_file {
                    canvas.undo = camera.undo;
                    canvas.redo = camera.redo;
                }
            }
        }
        if let Some(editor) = view.edit {
            self.enter_edit_mode();
            if self.editor.mode == Mode::Edit {
                self.editor.replace(editor);
                if self.state.config.editor.mode == EditingMode::Helix {
                    self.editor.helix_begin();
                }
                self.editor.set_cursor_shape(if self.state.config.editor.mode == EditingMode::Standard { CursorShape::Bar } else { CursorShape::Block });
                self.editor.editor_scroll_top = self.editor.scroll_offset();
                self.rebuild_editor_outline();
                self.update_editor_block();
                self.request_highlight_update();
            }
            self.document.content_cursor = view.content_cursor;
            self.document.content_scroll_offset = view.content_scroll_offset;
            return;
        }
        let max_cursor = self.document.content_items.len().saturating_sub(1);
        self.document.content_cursor = view.content_cursor.min(max_cursor);
        self.document.content_scroll_offset = view.content_scroll_offset.min(max_cursor);
        self.document.content_scroll_rows = view.content_scroll_rows;
        self.document.content_viewport_pinned = view.content_viewport_pinned;
        self.document.selected_link_index = view.selected_link_index;
        self.document.content_selection = view.selection.map(|selection| ContentSelection { generation: self.document.document_generation, ..selection });
        self.sync_outline_to_content();
    }

    // ---- switching ---------------------------------------------------------------------------------------

    /// Make tab `index` the open document and bring back how it was left. Returns false when it cannot be shown
    /// (its file is gone: the tab is dropped).
    pub fn tab_activate(&mut self, index: usize) -> bool {
        let Some(path) = self.state.tabs.tabs.get(index).map(|tab| tab.path.clone()) else { return false };
        let open = self.current_note().and_then(|note| note.file_path.as_deref()) == Some(path.as_path());
        if open {
            self.state.tabs.active = index;
            return true;
        }
        let Some(note_index) = self.note_for_path(&path) else {
            self.state.tabs.tabs.remove(index);
            self.state.tabs.active = self.state.tabs.active.min(self.state.tabs.tabs.len().saturating_sub(1));
            self.state.tabs.dirty = true;
            self.show_error_toast("That file is gone, its tab was closed");
            return false;
        };
        if self.editor.mode == Mode::Edit && self.design_view_active() {
            self.design_leave_documentation_edit(true);
        }
        self.state.tabs.active = index;
        self.state.tabs.dirty = true;
        if !self.go_to_note_without_history(note_index, Some(0), Some(0)) {
            return false;
        }
        self.tab_restore_view(index);
        self.state.needs_full_clear = true;
        true
    }

    /// Select the tab `delta` places from the active one, wrapping around.
    pub fn tab_step(&mut self, delta: isize) -> bool {
        let count = self.state.tabs.tabs.len();
        if count < 2 {
            return false;
        }
        let next = (self.state.tabs.active as isize + delta).rem_euclid(count as isize) as usize;
        self.tab_activate(next)
    }

    /// Select tab `n` (0-based; a number past the end selects the last tab, like browsers' Alt+9).
    pub fn tab_go_to(&mut self, n: usize) -> bool {
        let count = self.state.tabs.tabs.len();
        if count == 0 {
            return false;
        }
        self.tab_activate(n.min(count - 1))
    }

    // ---- closing -----------------------------------------------------------------------------------------

    /// Close tab `index`. A tab with unsaved changes is brought forward and the unsaved-changes dialog asks
    /// first (its answer finishes the close); the only tab is never closed. Returns whether it closed now.
    pub fn tab_close(&mut self, index: usize) -> bool {
        let Some(tab) = self.state.tabs.tabs.get(index) else { return false };
        if self.state.tabs.tabs.len() < 2 {
            self.show_toast("This is the only open document", ToastKind::Info);
            return false;
        }
        let path = tab.path.clone();
        let modified = tab.modified;
        if modified {
            if !self.tab_activate(index) {
                return false;
            }
            self.state.tabs.pending = Some(PendingTabAction::Close(path));
            self.state.dialog = DialogState::UnsavedChanges;
            return false;
        }
        self.tab_remove(index);
        true
    }

    /// Remove tab `index` (not modified, not the last) and show a neighbour if it was the active one.
    fn tab_remove(&mut self, index: usize) {
        let was_active = index == self.state.tabs.active;
        if was_active && self.editor.mode == Mode::Edit && !self.design_view_active() {
            // Closing the tab of the document in the editor: nothing unsaved (checked by the caller).
            self.cancel_edit();
        }
        let tab = self.state.tabs.tabs.remove(index);
        self.state.tabs.closed.push(ClosedTab { path: tab.path, pinned: tab.pinned, index });
        if self.state.tabs.closed.len() > CLOSED_HISTORY {
            self.state.tabs.closed.remove(0);
        }
        self.state.tabs.dirty = true;
        self.state.tabs.hover = None;
        if was_active {
            let next = index.min(self.state.tabs.tabs.len().saturating_sub(1));
            // The closed tab's document is still open but has no tab now, so nothing is captured from it.
            self.state.tabs.active = next;
            self.tab_show_active();
        } else if index < self.state.tabs.active {
            self.state.tabs.active -= 1;
        }
    }

    /// Make the active tab's document the open one (after the tab it replaced was closed).
    fn tab_show_active(&mut self) {
        let index = self.state.tabs.active;
        let Some(path) = self.state.tabs.tabs.get(index).map(|tab| tab.path.clone()) else { return };
        let Some(note_index) = self.note_for_path(&path) else { return };
        if self.go_to_note_without_history(note_index, Some(0), Some(0)) {
            self.tab_restore_view(index);
            self.state.needs_full_clear = true;
        }
    }

    pub fn tab_close_active(&mut self) -> bool {
        self.tab_close(self.state.tabs.active)
    }

    /// Close every tab but `keep` and the pinned ones. Tabs with unsaved changes stay (and are reported).
    pub fn tab_close_others(&mut self, keep: usize) {
        let Some(keep_path) = self.state.tabs.tabs.get(keep).map(|tab| tab.path.clone()) else { return };
        let paths: Vec<PathBuf> = self.state.tabs.tabs.iter().filter(|tab| tab.path != keep_path && !tab.pinned).map(|tab| tab.path.clone()).collect();
        self.tab_close_paths(&keep_path, paths);
    }

    /// Close the tabs to the right of `index` (pinned tabs are always on the left, so none is affected).
    pub fn tab_close_right(&mut self, index: usize) {
        let Some(keep_path) = self.state.tabs.tabs.get(index).map(|tab| tab.path.clone()) else { return };
        let paths: Vec<PathBuf> = self.state.tabs.tabs.iter().skip(index + 1).filter(|tab| !tab.pinned).map(|tab| tab.path.clone()).collect();
        self.tab_close_paths(&keep_path, paths);
    }

    fn tab_close_paths(&mut self, keep: &std::path::Path, paths: Vec<PathBuf>) {
        // The tab that stays becomes the open document first, so closing the others never moves the view.
        if let Some(index) = self.state.tabs.position_of(keep) {
            if !self.tab_activate(index) {
                return;
            }
        }
        let mut kept_modified = 0;
        for path in paths {
            let Some(index) = self.state.tabs.position_of(&path) else { continue };
            if self.state.tabs.tabs[index].modified {
                kept_modified += 1;
                continue;
            }
            self.tab_remove(index);
        }
        if kept_modified > 0 {
            self.show_toast(format!("{kept_modified} tab{} with unsaved changes stayed open", if kept_modified == 1 { "" } else { "s" }), ToastKind::Info);
        }
    }

    /// Open the tab closed last again, in its old place.
    pub fn tab_reopen(&mut self) -> bool {
        while let Some(closed) = self.state.tabs.closed.pop() {
            if !closed.path.exists() || self.note_for_path(&closed.path).is_none() {
                continue;
            }
            if let Some(existing) = self.state.tabs.position_of(&closed.path) {
                return self.tab_activate(existing);
            }
            let mut tab = Tab::new(closed.path, false);
            tab.pinned = closed.pinned;
            let at = if closed.pinned { closed.index.min(self.state.tabs.pinned_count()) } else { closed.index.clamp(self.state.tabs.pinned_count(), self.state.tabs.tabs.len()) };
            self.state.tabs.tabs.insert(at, tab);
            if at <= self.state.tabs.active && self.state.tabs.tabs.len() > 1 {
                self.state.tabs.active += 1;
            }
            self.state.tabs.dirty = true;
            return self.tab_activate(at);
        }
        false
    }

    /// Whether any open document has unsaved changes.
    pub fn tabs_any_modified(&self) -> bool {
        self.state.tabs.tabs.iter().any(|tab| tab.modified)
    }

    /// Before quitting: bring a tab with unsaved changes forward and ask. Returns true when it asked.
    pub fn tabs_guard_quit(&mut self) -> bool {
        let Some(index) = self.state.tabs.tabs.iter().position(|tab| tab.modified) else { return false };
        if !self.tab_activate(index) {
            return false;
        }
        self.state.tabs.pending = Some(PendingTabAction::Quit);
        self.state.dialog = DialogState::UnsavedChanges;
        true
    }

    /// The unsaved-changes dialog was answered (`resolved`: saved or discarded; otherwise it was cancelled):
    /// carry on with the close or quit that asked.
    pub fn tabs_resume_pending(&mut self, resolved: bool) {
        let Some(pending) = self.state.tabs.pending.take() else { return };
        if !resolved {
            return;
        }
        match pending {
            PendingTabAction::Close(path) => {
                if let Some(index) = self.state.tabs.position_of(&path) {
                    self.tabs_refresh_modified();
                    self.tab_close(index);
                }
            }
            PendingTabAction::Quit => {
                self.tabs_refresh_modified();
                if !self.tabs_guard_quit() {
                    self.state.menu_bar.quit_requested = true;
                }
            }
        }
    }

    // ---- pinning and moving ------------------------------------------------------------------------------

    /// Pin or unpin tab `index`. Pinned tabs gather at the left, in the order they were pinned.
    pub fn tab_toggle_pin(&mut self, index: usize) {
        if index >= self.state.tabs.tabs.len() {
            return;
        }
        let active_path = self.state.tabs.tabs.get(self.state.tabs.active).map(|tab| tab.path.clone());
        let mut tab = self.state.tabs.tabs.remove(index);
        tab.pinned = !tab.pinned;
        if tab.pinned {
            tab.preview = false;
        }
        let at = self.state.tabs.pinned_count();
        self.state.tabs.tabs.insert(at, tab);
        self.state.tabs.active = active_path.and_then(|path| self.state.tabs.position_of(&path)).unwrap_or(0);
        self.state.tabs.dirty = true;
    }

    /// Move tab `from` to place `to` (within its pinned or unpinned group).
    pub fn tab_move(&mut self, from: usize, to: usize) -> usize {
        let count = self.state.tabs.tabs.len();
        if from >= count {
            return from;
        }
        let pinned = self.state.tabs.pinned_count();
        let (low, high) = if self.state.tabs.tabs[from].pinned { (0, pinned.saturating_sub(1)) } else { (pinned, count - 1) };
        let to = to.clamp(low, high.max(low));
        if to == from {
            return from;
        }
        let active_path = self.state.tabs.tabs.get(self.state.tabs.active).map(|tab| tab.path.clone());
        let tab = self.state.tabs.tabs.remove(from);
        self.state.tabs.tabs.insert(to, tab);
        self.state.tabs.active = active_path.and_then(|path| self.state.tabs.position_of(&path)).unwrap_or(0);
        self.state.tabs.dirty = true;
        to
    }

    // ---- file tree and clipboard -------------------------------------------------------------------------

    /// Select tab `index`'s file in the file tree (expanding its folders) without opening it.
    pub fn tab_reveal_in_tree(&mut self, index: usize) {
        let Some(path) = self.state.tabs.tabs.get(index).map(|tab| tab.path.clone()) else { return };
        let Some(note_index) = self.note_for_path(&path) else { return };
        self.expand_note_ancestors(note_index);
        let note_id = self.vault.notes[note_index].id;
        if let Some(row) = self.vault.sidebar_items.iter().position(|item| matches!(item.kind, SidebarItemKind::Note { note_id: id } if id == note_id)) {
            self.vault.selected_sidebar_index = row;
            self.state.focus = Focus::Sidebar;
        }
    }

    pub fn tab_copy_path(&mut self, index: usize) {
        if let Some(path) = self.state.tabs.tabs.get(index).map(|tab| tab.path.to_string_lossy().to_string()) {
            self.copy_text_to_clipboard(&path, "the path");
        }
    }

    pub fn tab_path(&self, index: usize) -> Option<&std::path::Path> {
        self.state.tabs.tabs.get(index).map(|tab| tab.path.as_path())
    }

    /// The menu target for tab `index`.
    pub fn tab_context_target(&self, index: usize) -> Option<ContextTarget> {
        let tab = self.state.tabs.tabs.get(index)?;
        let others = self.state.tabs.tabs.iter().enumerate().any(|(other, tab)| other != index && !tab.pinned);
        let right = self.state.tabs.tabs.iter().skip(index + 1).any(|tab| !tab.pinned);
        Some(ContextTarget::Tab { index, pinned: tab.pinned, can_close: self.state.tabs.tabs.len() > 1, can_close_others: others, can_close_right: right })
    }

    // ---- persistence -------------------------------------------------------------------------------------

    /// Write the open tabs to the cache folder when they changed.
    pub fn tabs_save(&mut self) {
        if !self.tabs_enabled() || !std::mem::take(&mut self.state.tabs.dirty) {
            return;
        }
        self.tabs_write();
    }

    /// Write the open tabs now.
    pub fn tabs_write(&self) {
        if !self.tabs_enabled() || self.state.tabs.tabs.is_empty() {
            return;
        }
        let saved = SavedTabs { vault: self.state.config.notes_path().to_string_lossy().to_string(), active: self.state.tabs.active, tabs: self.state.tabs.tabs.iter().map(|tab| SavedTab { path: tab.path.to_string_lossy().to_string(), pinned: tab.pinned, preview: tab.preview }).collect() };
        if let Ok(json) = serde_json::to_string(&saved) {
            let cache = &self.dependencies.cache_dir;
            if std::fs::create_dir_all(cache).is_ok() {
                let _ = std::fs::write(tabs_file(cache), json);
            }
        }
    }

    /// Reopen the tabs of the last session: those of this folder whose files still exist (the others are
    /// dropped without a word). The document opened at start-up stays the open one; it joins the list when the
    /// saved tabs did not hold it.
    pub fn tabs_restore(&mut self) {
        if !self.tabs_enabled() {
            return;
        }
        let saved: Option<SavedTabs> = std::fs::read_to_string(tabs_file(&self.dependencies.cache_dir)).ok().and_then(|text| serde_json::from_str(&text).ok());
        let open = self.current_note().and_then(|note| note.file_path.clone());
        if let Some(saved) = saved.filter(|saved| std::path::Path::new(&saved.vault) == self.state.config.notes_path()) {
            let mut tabs: Vec<Tab> = Vec::new();
            for entry in &saved.tabs {
                let path = PathBuf::from(&entry.path);
                if tabs.iter().any(|tab| tab.path == path) || !path.exists() || self.note_for_path(&path).is_none() {
                    continue;
                }
                let mut tab = Tab::new(path, entry.preview && !entry.pinned);
                tab.pinned = entry.pinned;
                tabs.push(tab);
            }
            // Pinned tabs first, whatever the file said.
            tabs.sort_by_key(|tab| !tab.pinned);
            let active_path = saved.tabs.get(saved.active).map(|entry| PathBuf::from(&entry.path));
            self.state.tabs.tabs = tabs;
            self.state.tabs.active = open.as_ref().or(active_path.as_ref()).and_then(|path| self.state.tabs.position_of(path)).unwrap_or(0);
        }
        self.tabs_reconcile();
        self.state.tabs.dirty = false;
    }
}
