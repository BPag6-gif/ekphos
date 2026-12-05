//! PDF viewing, after tdf (<https://github.com/itsjunetime/tdf>, AGPL-3.0, by June Welker).
//!
//! tdf could not be depended on as a crate: its library target installs a global allocator (mimalloc), owns the
//! terminal and its own kitty transfer code, and is documented as existing only for benchmarks. So the parts that
//! make tdf what it is were taken over here, under the `pdf` Cargo feature (on by default):
//!
//! - [`engine`] (the MuPDF side, from tdf's `renderer.rs` and `skip.rs`): a worker thread that opens the file,
//!   renders pages to fit the pane, pre-renders the neighbours of the page in view, counts and highlights search
//!   hits, and hands every finished page to the UI as a `ratatui-image` protocol (kitty graphics where the
//!   terminal speaks them, the usual fallback elsewhere);
//! - [`state`] (the keys, page and search logic of tdf's `tui.rs`): everything that needs no MuPDF, so it is
//!   always built and tested.
//!
//! Source files here are MIT like the rest of Ekphos except `engine.rs`, which is adapted from tdf and carries
//! its AGPL-3.0 header. A build with the `pdf` feature links MuPDF and tdf-derived code and is therefore
//! AGPL-3.0 as a whole (README, "Licence note"); `--no-default-features` gives the pure-MIT build, in which a PDF
//! shows [`NOT_BUILT_MESSAGE`].
pub mod engine;
pub mod state;

pub use engine::{Engine, EngineEvent, PageImage, ViewParams};
pub use state::{PdfInput, PdfView};

/// Shown instead of the pages when Ekphos was built without the `pdf` feature.
pub const NOT_BUILT_MESSAGE: &str = "PDF support not built in";
