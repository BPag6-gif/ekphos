// SPDX-License-Identifier: AGPL-3.0-only
//
// Adapted from tdf (https://github.com/itsjunetime/tdf), src/renderer.rs, src/converter.rs and src/skip.rs,
// Copyright (C) June Welker, licensed AGPL-3.0-only. Changes: std threads and channels instead of flume and
// tokio; the converter step folded into the worker (it hands over a ready `ratatui-image` protocol instead of
// kitty transfer data); the page order is a plain "nearest first" walk; no file watching, rotation or zoom.
//
//! The MuPDF worker. The UI sends [`ViewParams`] (what to render, how big) and a search term, and reads
//! [`EngineEvent`]s back; MuPDF itself never leaves the worker thread (its handles are not `Send`).
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};

use ratatui_image::{picker::Picker, protocol::Protocol};

/// What the viewer asks for: the pixel box each page must fit, the page the view starts at and how many pages are
/// shown side by side, and the colour treatment. A change of anything but `page` re-renders every page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewParams {
    /// Pixel box of one page slot.
    pub slot_px: (u32, u32),
    /// The same box in terminal cells (the protocol's size limit).
    pub slot_cells: (u16, u16),
    /// First page of the view (0-based).
    pub page: usize,
    /// Pages shown at once (1 or 2).
    pub spread: usize,
    pub invert: bool,
}

impl ViewParams {
    /// What a rendered page depends on.
    pub fn render_key(&self) -> (u32, u32, bool) {
        (self.slot_px.0, self.slot_px.1, self.invert)
    }
}

/// A rendered page, ready to draw.
pub struct PageImage {
    pub page: usize,
    /// What the image was rendered for (see `ViewParams::render_key`); an image for other settings is stale.
    pub render_key: (u32, u32, bool),
    pub protocol: Protocol,
    /// The image's size in cells.
    pub cells: (u16, u16),
    /// Search hits on the page (they are highlighted in the image).
    pub hits: usize,
}

pub enum EngineEvent {
    /// The file opened: its page count and the first page's width over height.
    Opened {
        pages: usize,
        aspect: f32,
    },
    Page(PageImage),
    /// A page's search hit count, found without rendering it.
    Hits {
        page: usize,
        count: usize,
    },
    /// The file could not be shown (corrupt, encrypted, unreadable, or no PDF support built in).
    Failed(String),
}

#[cfg_attr(not(feature = "pdf"), allow(dead_code))]
enum Command {
    View(ViewParams),
    Search(Option<String>),
}

/// A running worker. Dropping it stops the thread.
pub struct Engine {
    commands: Sender<Command>,
    events: Receiver<EngineEvent>,
}

impl Engine {
    /// Start reading `path`. Nothing blocks: the result arrives as [`EngineEvent`]s.
    pub fn spawn(path: PathBuf, picker: Picker) -> Self {
        let (command_tx, command_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        spawn_worker(path, picker, command_rx, event_tx);
        Self { commands: command_tx, events: event_rx }
    }

    pub fn set_view(&self, params: ViewParams) {
        let _ = self.commands.send(Command::View(params));
    }

    /// Highlight (and count) `term`; `None` or an empty term clears the search.
    pub fn set_search(&self, term: Option<String>) {
        let _ = self.commands.send(Command::Search(term.filter(|term| !term.is_empty())));
    }

    pub fn poll(&self) -> Vec<EngineEvent> {
        self.events.try_iter().collect()
    }

    /// Block for the next event, up to `timeout` (tests).
    pub fn wait(&self, timeout: std::time::Duration) -> Option<EngineEvent> {
        self.events.recv_timeout(timeout).ok()
    }
}

#[cfg(not(feature = "pdf"))]
fn spawn_worker(_path: PathBuf, _picker: Picker, _commands: Receiver<Command>, events: Sender<EngineEvent>) {
    let _ = events.send(EngineEvent::Failed(super::NOT_BUILT_MESSAGE.to_string()));
}

#[cfg(feature = "pdf")]
fn spawn_worker(path: PathBuf, picker: Picker, commands: Receiver<Command>, events: Sender<EngineEvent>) {
    let spawned = std::thread::Builder::new().name("ekphos-pdf".into()).spawn({
        let events = events.clone();
        move || {
            // MuPDF is C; a panic must end as a message, never take the application down.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| worker::run(&path, &picker, &commands, &events)));
            if result.is_err() {
                let _ = events.send(EngineEvent::Failed("The PDF renderer stopped unexpectedly".to_string()));
            }
        }
    });
    if let Err(error) = spawned {
        let _ = events.send(EngineEvent::Failed(format!("Could not start the PDF renderer: {error}")));
    }
}

/// Pages in the order to render them: the view's own pages first, then alternately below and above, nearest first,
/// at most `window` pages away (tdf's `InterleavedAroundWithMax`, without the wrap-around).
pub fn render_order(first: usize, spread: usize, count: usize, window: usize) -> Vec<usize> {
    if count == 0 {
        return Vec::new();
    }
    let first = first.min(count - 1);
    let mut order: Vec<usize> = (first..(first + spread.max(1)).min(count)).collect();
    let last_shown = *order.last().unwrap_or(&first);
    for distance in 1..=window {
        if last_shown + distance < count {
            order.push(last_shown + distance);
        }
        if first >= distance {
            order.push(first - distance);
        }
    }
    order
}

/// Fit `(width, height)` into `(box_w, box_h)`, keeping the shape (tdf's `scale_img_for_area`, `Fit`). Returns the scale.
pub fn fit_scale(page: (f32, f32), slot: (f32, f32)) -> f32 {
    if page.0 <= 0.0 || page.1 <= 0.0 {
        return 1.0;
    }
    (slot.0 / page.0).min(slot.1 / page.1)
}

#[cfg(feature = "pdf")]
mod worker {
    use super::*;
    use image::DynamicImage;
    use mupdf::{text_page::SearchHitResponse, Colorspace, Document, Matrix, Page, Quad, TextPageFlags};
    use ratatui_image::Resize;
    use std::path::Path;
    use std::sync::mpsc::TryRecvError;

    /// Most pixels along one edge of a rendered page (kitty's limit is 10 000).
    const MAX_EDGE_PX: f32 = 10_000.0;
    /// How far from the viewed page pages are rendered ahead of time.
    const PRERENDER: usize = 3;
    /// How many pages one burst of search counting covers before commands are looked at again.
    const SEARCH_BATCH: usize = 8;
    /// MuPDF's `white` / `black` for [`mupdf::Pixmap::tint`] (0x00RRGGBB).
    const BLACK: i32 = 0;
    const WHITE: i32 = 0x00ff_ffff;

    #[derive(Clone, Copy, Default)]
    struct PageState {
        /// `(render key, search version)` the last sent image was made for.
        rendered: Option<((u32, u32, bool), u64)>,
        hits: Option<usize>,
    }

    pub fn run(path: &Path, picker: &Picker, commands: &Receiver<Command>, events: &Sender<EngineEvent>) {
        let document = match Document::open(path) {
            Ok(document) => document,
            Err(error) => return fail(events, commands, format!("Could not open this PDF: {error}")),
        };
        if document.needs_password().unwrap_or(false) {
            return fail(events, commands, "This PDF is encrypted (password protected) and cannot be shown".to_string());
        }
        let pages = match document.page_count() {
            Ok(count) if count > 0 => count as usize,
            Ok(_) => return fail(events, commands, "This PDF has no pages".to_string()),
            Err(error) => return fail(events, commands, format!("Could not read this PDF: {error}")),
        };
        let aspect = match document.load_page(0).and_then(|page| page.bounds()) {
            Ok(bounds) if bounds.y1 > bounds.y0 => (bounds.x1 - bounds.x0) / (bounds.y1 - bounds.y0),
            Ok(_) => 0.7,
            Err(error) => return fail(events, commands, format!("Could not read the first page: {error}")),
        };
        if events.send(EngineEvent::Opened { pages, aspect }).is_err() {
            return;
        }
        let mut params: Option<ViewParams> = None;
        let mut term: Option<String> = None;
        let mut version = 0u64;
        let mut states = vec![PageState::default(); pages];
        loop {
            // Take every waiting command; with nothing to do, wait for one.
            loop {
                let received = match commands.try_recv() {
                    Ok(command) => Some(command),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => return,
                };
                let Some(command) = received else { break };
                match command {
                    Command::View(next) => params = Some(next),
                    Command::Search(next) => {
                        version += 1;
                        term = next;
                        for state in &mut states {
                            state.hits = None;
                        }
                    }
                }
            }
            let Some(view) = params else {
                match commands.recv() {
                    Ok(command) => {
                        apply_now(command, &mut params, &mut term, &mut version, &mut states);
                        continue;
                    }
                    Err(_) => return,
                }
            };
            // 1. A page near the view that is not rendered for the current settings.
            let key = view.render_key();
            let next_render = render_order(view.page, view.spread, pages, PRERENDER).into_iter().find(|&page| states[page].rendered != Some((key, version)));
            if let Some(page) = next_render {
                let count = render_one(&document, picker, &view, page, term.as_deref(), version, &mut states[page], events);
                if count.is_err() {
                    return;
                }
                continue;
            }
            // 2. Search hits of pages not looked at yet (cheap: no rendering), nearest the view first.
            if let Some(term) = term.as_deref() {
                let mut batch = 0;
                for page in render_order(view.page, 1, pages, pages) {
                    if states[page].hits.is_some() {
                        continue;
                    }
                    let count = document.load_page(page as i32).and_then(|loaded| count_hits(&loaded, term)).unwrap_or(0);
                    states[page].hits = Some(count);
                    if count == 0 && states[page].rendered.is_some_and(|(render, _)| render == key) {
                        // Rendered without highlights and has none to add: it is current for this search.
                        states[page].rendered = Some((key, version));
                    }
                    if events.send(EngineEvent::Hits { page, count }).is_err() {
                        return;
                    }
                    batch += 1;
                    if batch >= SEARCH_BATCH {
                        break;
                    }
                }
                if batch > 0 {
                    continue;
                }
            }
            // 3. Everything is up to date: wait for the next command.
            match commands.recv() {
                Ok(command) => apply_now(command, &mut params, &mut term, &mut version, &mut states),
                Err(_) => return,
            }
        }
    }

    fn apply_now(command: Command, params: &mut Option<ViewParams>, term: &mut Option<String>, version: &mut u64, states: &mut [PageState]) {
        match command {
            Command::View(next) => *params = Some(next),
            Command::Search(next) => {
                *version += 1;
                *term = next;
                for state in states {
                    state.hits = None;
                }
            }
        }
    }

    /// Report a failure, then idle until the viewer goes away (the file stays unusable).
    fn fail(events: &Sender<EngineEvent>, commands: &Receiver<Command>, message: String) {
        let _ = events.send(EngineEvent::Failed(message));
        while commands.recv().is_ok() {}
    }

    #[allow(clippy::too_many_arguments)]
    fn render_one(document: &Document, picker: &Picker, view: &ViewParams, page_number: usize, term: Option<&str>, version: u64, state: &mut PageState, events: &Sender<EngineEvent>) -> Result<(), ()> {
        let outcome = document.load_page(page_number as i32).map_err(|error| error.to_string()).and_then(|page| render_page(&page, picker, view, term, state.hits));
        match outcome {
            Ok((image, hits)) => {
                state.rendered = Some((view.render_key(), version));
                state.hits = Some(hits);
                let (cells, protocol) = image;
                events.send(EngineEvent::Page(PageImage { page: page_number, render_key: view.render_key(), protocol, cells, hits })).map_err(|_| ())
            }
            Err(message) => {
                // A page that cannot be drawn is reported once and not retried until something changes.
                state.rendered = Some((view.render_key(), version));
                events.send(EngineEvent::Failed(format!("Page {} could not be shown: {message}", page_number + 1))).map_err(|_| ())
            }
        }
    }

    type Rendered = ((u16, u16), Protocol);

    fn render_page(page: &Page, picker: &Picker, view: &ViewParams, term: Option<&str>, known_hits: Option<usize>) -> Result<(Rendered, usize), String> {
        let bounds = page.bounds().map_err(|error| error.to_string())?;
        let (page_w, page_h) = (bounds.x1 - bounds.x0, bounds.y1 - bounds.y0);
        let mut scale = fit_scale((page_w, page_h), (view.slot_px.0 as f32, view.slot_px.1 as f32));
        if page_w * scale > MAX_EDGE_PX || page_h * scale > MAX_EDGE_PX {
            scale = (MAX_EDGE_PX / page_w).min(MAX_EDGE_PX / page_h);
        }
        let quads: Vec<Quad> = match (term, known_hits) {
            (Some(term), hits) if hits != Some(0) => search_quads(page, term).map_err(|error| error.to_string())?,
            _ => Vec::new(),
        };
        let matrix = Matrix::new_scale(scale, scale);
        let mut pixmap = page.to_pixmap(&matrix, &Colorspace::device_rgb(), false, false).map_err(|error| error.to_string())?;
        if view.invert {
            pixmap.tint(WHITE, BLACK).map_err(|error| error.to_string())?;
        }
        let (width, height, channels, stride) = (pixmap.width() as usize, pixmap.height() as usize, pixmap.n() as usize, pixmap.stride().unsigned_abs());
        if width == 0 || height == 0 || channels < 3 {
            return Err("empty page".to_string());
        }
        let samples = pixmap.samples();
        let mut rgb = Vec::with_capacity(width * height * 3);
        for row in 0..height {
            let line = &samples[row * stride..row * stride + width * channels];
            for pixel in line.chunks_exact(channels) {
                rgb.extend_from_slice(&pixel[..3]);
            }
        }
        let mut image = image::RgbImage::from_raw(width as u32, height as u32, rgb).ok_or("bad pixmap")?;
        // Highlight hits like tdf: drop the blue of everything under a hit, so black text on white shows as yellow.
        for quad in &quads {
            let (left, right) = ((quad.ul.x.min(quad.ll.x) * scale).max(0.0) as u32, (quad.ur.x.max(quad.lr.x) * scale).max(0.0) as u32);
            let (top, bottom) = ((quad.ul.y.min(quad.ur.y) * scale).max(0.0) as u32, (quad.ll.y.max(quad.lr.y) * scale).max(0.0) as u32);
            for y in top.min(image.height())..bottom.min(image.height()) {
                for x in left.min(image.width())..right.min(image.width()) {
                    let pixel = image.get_pixel_mut(x, y);
                    pixel.0[2] = pixel.0[2].saturating_sub(u8::MAX / 2);
                }
            }
        }
        let hits = quads.len();
        let size = ratatui::layout::Size::new(view.slot_cells.0.max(1), view.slot_cells.1.max(1));
        let protocol = picker.new_protocol(DynamicImage::ImageRgb8(image), size, Resize::Fit(None)).map_err(|error| error.to_string())?;
        let cells = protocol.size();
        Ok((((cells.width, cells.height), protocol), hits))
    }

    fn search_quads(page: &Page, term: &str) -> Result<Vec<Quad>, mupdf::error::Error> {
        let text = page.to_text_page(TextPageFlags::empty())?;
        let mut quads = Vec::new();
        text.search_cb(term, &mut quads, |quads, found| {
            quads.extend(found.iter().cloned());
            SearchHitResponse::ContinueSearch
        })?;
        Ok(quads)
    }

    fn count_hits(page: &Page, term: &str) -> Result<usize, mupdf::error::Error> {
        let text = page.to_text_page(TextPageFlags::empty())?;
        let mut count = 0usize;
        text.search_cb(term, &mut count, |count, found| {
            *count += found.len();
            SearchHitResponse::ContinueSearch
        })?;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_order_is_the_view_then_alternating_neighbours() {
        assert_eq!(render_order(5, 1, 20, 3), [5, 6, 4, 7, 3, 8, 2]);
        assert_eq!(render_order(5, 2, 20, 2), [5, 6, 7, 4, 8, 3]);
        assert_eq!(render_order(0, 1, 3, 5), [0, 1, 2]);
        assert_eq!(render_order(9, 1, 10, 2), [9, 8, 7]);
        assert!(render_order(0, 1, 0, 3).is_empty());
    }

    #[test]
    fn fit_scale_fits_the_tighter_side() {
        assert!((fit_scale((100.0, 200.0), (100.0, 100.0)) - 0.5).abs() < 1e-6);
        assert!((fit_scale((200.0, 100.0), (100.0, 100.0)) - 0.5).abs() < 1e-6);
    }
}
