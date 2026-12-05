//! The PDF viewer's place in the application (see `crate::pdf`): one viewer for the open document, opened when a
//! PDF becomes the active document and closed (worker stopped, every image dropped) as soon as anything else does.
//! The viewer takes over the content and outline panes (`VaultFileKind::takes_over_outline`).
use super::*;
use crate::pdf::PdfView;

/// How a PDF tab was left, to put back when it returns (the viewer itself is closed while another tab is shown).
#[derive(Clone, Debug, PartialEq)]
pub struct PdfMemento {
    pub page: usize,
    pub invert: bool,
    pub search: Option<String>,
}

#[derive(Default)]
pub struct PdfViewState {
    pub view: Option<PdfView>,
    pub(crate) loaded_note: Option<NoteId>,
    loaded_fingerprint: Option<crate::vault::FileFingerprint>,
    /// What to put back once the file has opened (a tab coming back).
    pub(crate) restore: Option<PdfMemento>,
}

impl App {
    /// The open PDF's viewer, when a PDF is the open document.
    pub fn pdf_view(&self) -> Option<&PdfView> {
        self.structured.pdf.view.as_ref().filter(|_| self.active_document_kind() == Some(crate::vault::VaultFileKind::Pdf))
    }

    pub fn pdf_view_mut(&mut self) -> Option<&mut PdfView> {
        if self.active_document_kind() != Some(crate::vault::VaultFileKind::Pdf) {
            return None;
        }
        self.structured.pdf.view.as_mut()
    }

    /// Open the active PDF (a changed file opens again at the same page).
    pub(crate) fn refresh_pdf(&mut self) {
        let Some((note_id, path)) = self.current_note().and_then(|note| note.file_path.clone().map(|path| (note.id, path))) else {
            return;
        };
        let fingerprint = self.vault.fingerprint(note_id);
        let state = &self.structured.pdf;
        if state.view.as_ref().is_some_and(PdfView::is_open) && state.loaded_note == Some(note_id) && state.loaded_fingerprint == fingerprint {
            return;
        }
        let same_note = state.loaded_note == Some(note_id);
        let kept = if same_note { self.pdf_memento() } else { None };
        self.close_pdf();
        let picker = self.images.picker.clone().unwrap_or_else(Picker::halfblocks);
        let mut view = PdfView::open(path, picker);
        if let Some(memento) = kept.or_else(|| self.structured.pdf.restore.take()) {
            view.page = memento.page;
            view.invert = memento.invert;
            if let Some(term) = memento.search {
                view.set_search(&term);
            }
        }
        self.structured.pdf.view = Some(view);
        self.structured.pdf.loaded_note = Some(note_id);
        self.structured.pdf.loaded_fingerprint = fingerprint;
    }

    /// Stop the worker and drop every page image (tab switch, another document, close).
    pub(crate) fn close_pdf(&mut self) {
        if let Some(mut view) = self.structured.pdf.view.take() {
            view.close();
        }
        self.structured.pdf.loaded_note = None;
        self.structured.pdf.loaded_fingerprint = None;
    }

    /// How the open PDF is being shown, for a tab to remember.
    pub fn pdf_memento(&self) -> Option<PdfMemento> {
        let view = self.structured.pdf.view.as_ref()?;
        Some(PdfMemento { page: view.page, invert: view.invert, search: view.search.clone() })
    }

    /// Take what the renderer has finished. Returns true when the screen changed.
    pub(crate) fn poll_pdf(&mut self) -> bool {
        match self.structured.pdf.view.as_mut() {
            Some(view) => view.poll(),
            None => false,
        }
    }

    pub(crate) fn pdf_busy(&self) -> bool {
        self.structured.pdf.view.as_ref().is_some_and(PdfView::busy)
    }

    /// A key for the PDF viewer. Returns whether it was used.
    pub fn pdf_key(&mut self, key: crossterm::event::KeyEvent) -> bool {
        self.pdf_view_mut().is_some_and(|view| view.handle_key(key))
    }

    /// Go menu: turn the page by `delta` (the view's own page, not a spread).
    pub fn pdf_turn(&mut self, delta: isize) {
        if let Some(view) = self.pdf_view_mut() {
            view.turn(delta);
        }
    }

    /// Go menu: open the "Go to page" prompt.
    pub fn pdf_start_goto(&mut self) {
        if let Some(view) = self.pdf_view_mut() {
            view.start_goto();
        }
    }

    pub fn pdf_wheel(&mut self, down: bool) {
        if let Some(view) = self.pdf_view_mut() {
            view.wheel_notch(down);
        }
    }

    pub fn pdf_page_status(&self) -> Option<String> {
        self.pdf_view().map(PdfView::status).filter(|status| !status.is_empty())
    }
}
