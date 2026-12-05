//! The PDF view's state and keys (tdf's `tui.rs` logic, without MuPDF): which page is shown, the goto and search
//! prompts, the search hits the worker has found, the finished page images, and how the pane is cut into page
//! slots. MuPDF lives behind [`super::Engine`]; everything here is plain data, so it is always built and tested.
use std::collections::HashMap;
use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui_image::picker::Picker;

use super::engine::{Engine, EngineEvent, PageImage, ViewParams};
use crate::ui::row_viewport::{self, RowGeometry, RowViewport, WheelQueue};
use crate::ui::scroll::WHEEL_STEP;

/// Pages whose images are kept either side of the view; farther ones are dropped (the worker re-renders them if
/// the view comes back).
const KEEP_AROUND: usize = 6;

/// A prompt on the bottom row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PdfInput {
    /// Digits of a page number, `Enter` jumps.
    Goto(String),
    /// A search term, `Enter` starts the search.
    Search(String),
}

/// The pages as `row_viewport` units, `WHEEL_STEP` rows each, so that one wheel notch moves exactly one page
/// through the shared scroll code.
struct Pages(usize);

impl RowGeometry for Pages {
    fn unit_count(&self) -> usize {
        self.0
    }
    fn unit_height(&self, _unit: usize) -> usize {
        WHEEL_STEP
    }
}

pub struct PdfView {
    pub path: PathBuf,
    engine: Option<Engine>,
    /// Page count (0 until the file has opened).
    pub pages: usize,
    /// Width over height of the first page, to choose between one and two pages across.
    pub aspect: f32,
    /// The page shown first (0-based).
    pub page: usize,
    /// Pages across (1 or 2), decided from the pane's shape each frame.
    pub spread: usize,
    pub invert: bool,
    pub input: Option<PdfInput>,
    /// The active search term.
    pub search: Option<String>,
    /// Search hits per page (`None`: not looked at yet).
    pub hits: Vec<Option<usize>>,
    pub images: HashMap<usize, PageImage>,
    /// Why the file cannot be shown, and a one-off note for the bottom row.
    pub error: Option<String>,
    pub message: Option<String>,
    pub loading: bool,
    pub wheel: WheelQueue,
    /// Where the page slots were drawn in the last frame.
    pub slots: Vec<Rect>,
    /// The pane the pages are drawn in (last frame), for the mouse.
    pub area: Rect,
    last_params: Option<ViewParams>,
}

impl PdfView {
    /// Start reading `path`.
    pub fn open(path: PathBuf, picker: Picker) -> Self {
        let engine = Engine::spawn(path.clone(), picker);
        Self {
            path,
            engine: Some(engine),
            pages: 0,
            aspect: 0.7,
            page: 0,
            spread: 1,
            invert: false,
            input: None,
            search: None,
            hits: Vec::new(),
            images: HashMap::new(),
            error: None,
            message: None,
            loading: true,
            wheel: WheelQueue::default(),
            slots: Vec::new(),
            area: Rect::default(),
            last_params: None,
        }
    }

    /// Stop the worker and drop every image: nothing of this document is left to draw (tab switch, close).
    pub fn close(&mut self) {
        self.engine = None;
        self.images.clear();
        self.slots.clear();
        self.last_params = None;
    }

    pub fn is_open(&self) -> bool {
        self.engine.is_some()
    }

    /// Take what the worker has finished. Returns whether anything on screen changed.
    pub fn poll(&mut self) -> bool {
        let Some(engine) = self.engine.as_ref() else { return false };
        let mut changed = false;
        for event in engine.poll() {
            changed = true;
            match event {
                EngineEvent::Opened { pages, aspect } => {
                    self.pages = pages;
                    self.aspect = aspect;
                    self.hits = vec![None; pages];
                    self.page = self.page.min(pages.saturating_sub(1));
                    self.loading = false;
                    if let Some(term) = self.search.clone() {
                        engine.set_search(Some(term));
                    }
                }
                EngineEvent::Page(image) => {
                    let current = self.last_params.is_some_and(|params| params.render_key() == image.render_key);
                    if current {
                        if let Some(slot) = self.hits.get_mut(image.page) {
                            *slot = Some(image.hits);
                        }
                        self.images.insert(image.page, image);
                    }
                }
                EngineEvent::Hits { page, count } => {
                    if let Some(slot) = self.hits.get_mut(page) {
                        *slot = Some(count);
                    }
                }
                EngineEvent::Failed(message) => {
                    if self.pages == 0 {
                        self.error = Some(message);
                        self.loading = false;
                    } else {
                        self.message = Some(message);
                    }
                }
            }
        }
        changed
    }

    /// Whether the worker still has something to report (drives the redraw poll).
    pub fn busy(&self) -> bool {
        // Waiting for pages: until a page fails (a note says so) or there is no pane to draw them in, nothing is awaited.
        self.engine.is_some() && (self.loading || (self.last_params.is_some() && self.message.is_none() && !self.view_is_drawn()))
    }

    /// Every page of the view has its image.
    fn view_is_drawn(&self) -> bool {
        (self.page..(self.page + self.spread).min(self.pages)).all(|page| self.images.contains_key(&page))
    }

    /// Lay the pane out for this frame: choose one or two pages across, cut `area` into slots, and tell the worker
    /// what to render. `font` is the terminal's cell size in pixels. Returns the slot rectangles.
    pub fn layout(&mut self, area: Rect, font: (u16, u16)) -> Vec<Rect> {
        self.area = area;
        let (font_w, font_h) = (u32::from(font.0.max(1)), u32::from(font.1.max(1)));
        let (width_px, height_px) = (u32::from(area.width) * font_w, u32::from(area.height) * font_h);
        // Two pages across when both fit at the size one page would get: the pane is at least two pages wide.
        let two = self.pages > 1 && height_px > 0 && width_px as f32 / height_px as f32 >= 2.0 * self.aspect.max(0.1);
        self.spread = if two { 2 } else { 1 };
        let slot_w = area.width / self.spread as u16;
        self.slots = (0..self.spread).map(|index| Rect::new(area.x + index as u16 * slot_w, area.y, if index + 1 == self.spread { area.width - slot_w * (self.spread as u16 - 1) } else { slot_w }, area.height)).collect();
        let params = ViewParams { slot_px: (u32::from(slot_w) * font_w, height_px), slot_cells: (slot_w, area.height), page: self.page, spread: self.spread, invert: self.invert };
        if params.slot_px.0 > 0 && params.slot_px.1 > 0 && self.last_params != Some(params) {
            let key_changed = self.last_params.is_none_or(|last| last.render_key() != params.render_key());
            if key_changed {
                // A resize (or invert): every image is for another size now.
                self.images.clear();
            }
            self.last_params = Some(params);
            if let Some(engine) = self.engine.as_ref() {
                engine.set_view(params);
            }
        }
        let (low, high) = (self.page.saturating_sub(KEEP_AROUND), self.page + self.spread + KEEP_AROUND);
        self.images.retain(|page, _| (low..high).contains(page));
        self.slots.clone()
    }

    /// Apply the wheel notches that arrived since the last frame: one notch turns one page, through the shared
    /// scroll code (`row_viewport`).
    pub fn apply_wheel(&mut self) {
        if let Some(delta) = self.wheel.take() {
            let moved = row_viewport::apply_wheel(&Pages(self.pages), RowViewport::at(self.page * WHEEL_STEP), delta, self.spread.max(1) * WHEEL_STEP);
            self.page = (moved.top / WHEEL_STEP.max(1)).min(self.pages.saturating_sub(1));
        }
    }

    /// Wheel notches from the mouse (`down` turns forward).
    pub fn wheel_notch(&mut self, down: bool) {
        self.wheel.push(down);
    }

    pub fn go_to(&mut self, page: usize) {
        self.page = page.min(self.pages.saturating_sub(1));
        self.message = None;
    }

    pub fn turn(&mut self, delta: isize) {
        self.go_to(self.page.saturating_add_signed(delta));
    }

    /// Page `n` (1-based, as typed). Returns whether it exists.
    pub fn go_to_number(&mut self, number: usize) -> bool {
        if number == 0 || number > self.pages {
            self.message = Some(format!("There is no page {number}; the document has {} pages", self.pages));
            return false;
        }
        self.go_to(number - 1);
        true
    }

    pub fn start_goto(&mut self) {
        self.input = Some(PdfInput::Goto(String::new()));
    }

    pub fn start_search(&mut self) {
        self.input = Some(PdfInput::Search(String::new()));
    }

    pub fn toggle_invert(&mut self) {
        self.invert = !self.invert;
    }

    /// Search for `term` (empty clears the search and its highlights).
    pub fn set_search(&mut self, term: &str) {
        self.search = (!term.is_empty()).then(|| term.to_string());
        self.hits = vec![None; self.pages];
        self.message = None;
        if let Some(engine) = self.engine.as_ref() {
            engine.set_search(self.search.clone());
        }
    }

    /// The next (or previous) page with a search hit, among the pages the worker has looked at. Moves there.
    pub fn next_hit(&mut self, forward: bool) -> bool {
        if self.search.is_none() {
            self.message = Some("No search yet: press / to search".to_string());
            return false;
        }
        let found = if forward { (self.page + 1..self.pages).find(|&page| self.hits[page].is_some_and(|count| count > 0)) } else { (0..self.page).rev().find(|&page| self.hits[page].is_some_and(|count| count > 0)) };
        match found {
            Some(page) => {
                self.go_to(page);
                true
            }
            None => {
                self.message = Some(format!("No more results {} (searched {}%)", if forward { "after this page" } else { "before this page" }, self.searched_percent()));
                false
            }
        }
    }

    pub fn searched_percent(&self) -> usize {
        if self.hits.is_empty() {
            return 0;
        }
        self.hits.iter().filter(|hits| hits.is_some()).count() * 100 / self.hits.len()
    }

    pub fn total_hits(&self) -> usize {
        self.hits.iter().flatten().sum()
    }

    /// `page x/y` for the status bar (the pages in view are `x` and `x+1` when two are shown).
    pub fn status(&self) -> String {
        if self.pages == 0 {
            return String::new();
        }
        if self.spread == 2 && self.page + 1 < self.pages {
            format!("pages {}-{}/{}", self.page + 1, self.page + 2, self.pages)
        } else {
            format!("page {}/{}", self.page + 1, self.pages)
        }
    }

    /// The bottom row: the prompt being typed, else a note, else the search summary.
    pub fn bottom_line(&self) -> String {
        match &self.input {
            Some(PdfInput::Goto(digits)) => format!("Go to page: {digits}"),
            Some(PdfInput::Search(term)) => format!("/{term}"),
            None => match (&self.message, &self.search) {
                (Some(message), _) => message.clone(),
                (None, Some(term)) => format!("Results for '{term}': {} (searched {}%)   n/N next/previous", self.total_hits(), self.searched_percent()),
                (None, None) => String::new(),
            },
        }
    }

    /// A key while the PDF has the content pane. Returns whether it was used (otherwise the application sees it:
    /// Tab, menus, tab shortcuts and everything with Ctrl/Alt/Super).
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) {
            return false;
        }
        match self.input.clone() {
            Some(PdfInput::Goto(digits)) => {
                match key.code {
                    KeyCode::Char(digit) if digit.is_ascii_digit() => self.input = Some(PdfInput::Goto(format!("{digits}{digit}"))),
                    KeyCode::Backspace => self.input = Some(PdfInput::Goto(digits[..digits.len().saturating_sub(1)].to_string())),
                    KeyCode::Enter => {
                        self.input = None;
                        if let Ok(number) = digits.parse::<usize>() {
                            self.go_to_number(number);
                        }
                    }
                    KeyCode::Esc => self.input = None,
                    _ => {}
                }
                true
            }
            Some(PdfInput::Search(term)) => {
                match key.code {
                    KeyCode::Char(character) => self.input = Some(PdfInput::Search(format!("{term}{character}"))),
                    KeyCode::Backspace => {
                        let mut term = term;
                        term.pop();
                        self.input = Some(PdfInput::Search(term));
                    }
                    KeyCode::Enter => {
                        self.input = None;
                        self.set_search(&term);
                    }
                    KeyCode::Esc => self.input = None,
                    _ => {}
                }
                true
            }
            None => self.handle_normal_key(key),
        }
    }

    fn handle_normal_key(&mut self, key: KeyEvent) -> bool {
        let spread = self.spread.max(1) as isize;
        match key.code {
            KeyCode::Char('l') | KeyCode::Right => self.turn(1),
            KeyCode::Char('h') | KeyCode::Left => self.turn(-1),
            KeyCode::Char('j') | KeyCode::Down | KeyCode::PageDown | KeyCode::Char(' ') => self.turn(spread),
            KeyCode::Char('k') | KeyCode::Up | KeyCode::PageUp => self.turn(-spread),
            KeyCode::Char('g') | KeyCode::Home => self.go_to(0),
            KeyCode::Char('G') | KeyCode::End => self.go_to(usize::MAX),
            KeyCode::Char(digit) if digit.is_ascii_digit() => self.input = Some(PdfInput::Goto(digit.to_string())),
            KeyCode::Char('/') => self.start_search(),
            KeyCode::Char('n') => {
                self.next_hit(true);
            }
            KeyCode::Char('N') => {
                self.next_hit(false);
            }
            KeyCode::Char('i') => self.toggle_invert(),
            KeyCode::Esc if self.search.is_some() || self.message.is_some() => {
                self.message = None;
                if self.search.is_some() {
                    self.set_search("");
                }
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
pub(crate) fn test_view(pages: usize) -> PdfView {
    let mut view = PdfView::open(PathBuf::from("/nonexistent.pdf"), Picker::halfblocks());
    view.close();
    view.pages = pages;
    view.hits = vec![None; pages];
    view.loading = false;
    view
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEventKind, KeyEventState};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent { code, modifiers: KeyModifiers::NONE, kind: KeyEventKind::Press, state: KeyEventState::NONE }
    }

    fn press(view: &mut PdfView, text: &str) {
        for character in text.chars() {
            view.handle_key(key(KeyCode::Char(character)));
        }
    }

    #[test]
    fn page_keys_move_by_one_or_by_a_spread() {
        let mut view = test_view(10);
        press(&mut view, "l");
        assert_eq!(view.page, 1);
        view.spread = 2;
        press(&mut view, "j");
        assert_eq!(view.page, 3);
        view.handle_key(key(KeyCode::PageUp));
        assert_eq!(view.page, 1);
        view.handle_key(key(KeyCode::Left));
        assert_eq!(view.page, 0);
        press(&mut view, "h");
        assert_eq!(view.page, 0, "stops at the first page");
        press(&mut view, "G");
        assert_eq!(view.page, 9);
        press(&mut view, "l");
        assert_eq!(view.page, 9, "stops at the last page");
        press(&mut view, "g");
        assert_eq!(view.page, 0);
    }

    #[test]
    fn a_page_number_then_enter_jumps_and_a_bad_one_says_so() {
        let mut view = test_view(10);
        press(&mut view, "7");
        assert_eq!(view.input, Some(PdfInput::Goto("7".into())));
        view.handle_key(key(KeyCode::Enter));
        assert_eq!((view.page, view.input.clone()), (6, None));
        press(&mut view, "42");
        view.handle_key(key(KeyCode::Enter));
        assert_eq!(view.page, 6);
        assert!(view.message.as_deref().unwrap().contains("no page 42"));
        press(&mut view, "3");
        view.handle_key(key(KeyCode::Esc));
        assert_eq!(view.input, None);
    }

    #[test]
    fn search_hits_drive_n_and_big_n() {
        let mut view = test_view(10);
        press(&mut view, "/cat");
        assert_eq!(view.input, Some(PdfInput::Search("cat".into())));
        view.handle_key(key(KeyCode::Enter));
        assert_eq!(view.search.as_deref(), Some("cat"));
        view.hits = vec![Some(0), Some(0), Some(2), None, Some(1), None, None, None, Some(3), None];
        press(&mut view, "n");
        assert_eq!(view.page, 2);
        press(&mut view, "n");
        assert_eq!(view.page, 4);
        press(&mut view, "N");
        assert_eq!(view.page, 2);
        press(&mut view, "nnn");
        assert_eq!(view.page, 8);
        assert!(view.message.as_deref().unwrap().contains("No more results"));
        view.handle_key(key(KeyCode::Esc));
        assert_eq!(view.search, None, "Esc clears the search");
    }

    #[test]
    fn keys_with_modifiers_and_unknown_keys_are_left_to_the_application() {
        let mut view = test_view(3);
        assert!(!view.handle_key(KeyEvent { code: KeyCode::Char('w'), modifiers: KeyModifiers::CONTROL, kind: KeyEventKind::Press, state: KeyEventState::NONE }));
        assert!(!view.handle_key(key(KeyCode::Tab)));
        assert!(!view.handle_key(key(KeyCode::Char('x'))));
        assert!(view.handle_key(key(KeyCode::Char('i'))));
        assert!(view.invert);
    }

    #[test]
    fn wheel_notches_turn_pages_through_row_viewport() {
        let mut view = test_view(5);
        view.wheel_notch(true);
        view.wheel_notch(true);
        view.apply_wheel();
        assert_eq!(view.page, 2);
        view.wheel_notch(false);
        view.apply_wheel();
        assert_eq!(view.page, 1);
        for _ in 0..20 {
            view.wheel_notch(true);
        }
        view.apply_wheel();
        assert_eq!(view.page, 4, "never past the last page");
    }

    #[test]
    fn a_wide_pane_shows_two_pages_and_a_narrow_one_shows_one() {
        let mut view = test_view(4);
        view.aspect = 0.7;
        let slots = view.layout(Rect::new(0, 0, 160, 40), (8, 16));
        assert_eq!((view.spread, slots.len()), (2, 2));
        assert_eq!(slots[0].width + slots[1].width, 160);
        let slots = view.layout(Rect::new(0, 0, 60, 40), (8, 16));
        assert_eq!((view.spread, slots.len()), (1, 1));
        assert_eq!(view.status(), "page 1/4");
    }

    #[test]
    fn status_names_the_pages_in_view() {
        let mut view = test_view(8);
        view.spread = 2;
        view.page = 2;
        assert_eq!(view.status(), "pages 3-4/8");
        view.page = 7;
        assert_eq!(view.status(), "page 8/8");
    }
}
