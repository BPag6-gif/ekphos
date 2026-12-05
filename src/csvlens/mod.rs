//! The table viewer for `.csv` and `.tsv` files, a port of csvlens (<https://github.com/YS-L/csvlens>, MIT,
//! Copyright (c) 2022 Yung Siang Liau; its licence text is in `LICENSE` next to this file).
//!
//! csvlens' `run_csvlens` owns the terminal and its modules are private, so it cannot be driven from inside a
//! pane as a dependency. The modules are ported here, and kept as close to the originals as the embedding allows:
//!
//! - kept unchanged (apart from `crate::` paths, and `if let` chains rewritten for edition 2021): `csv` (the
//!   record reader that seeks in the file and counts rows in the background, so a file of any size opens at
//!   once), `view` (the rows on screen, selection, marks, sorting and filtering state), `find` (background regex
//!   search), `sort` (background column sort), `columns_filter`, `wrap`, `history`, `ui` (the table widget),
//!   `help`, `common`;
//! - changed: `app` (no terminal loop: keys and wheel notches go in, a rectangle of a buffer is drawn into,
//!   copies come out as text), `input` (the key table; Tab is `s`, see below), `theme` (colours from the Ekphos
//!   theme instead of a terminal background query), `delimiter` (detection only);
//! - dropped: reading from stdin and its streaming, the file watcher and auto-reload (Ekphos reopens a changed
//!   file), the command line and the `--prompt`, `--echo-column` and `--color-columns` options, and csvlens'
//!   own tests, which need its data files and its terminal.
//!
//! Key remaps (csvlens binds Tab and uses `q` to quit; the application owns both): `s` toggles the selection
//! mode (row, column, cell) where csvlens has Tab; `q` only leaves the help page; Enter copies the selected cell
//! (csvlens prints it and exits) and Ctrl+E copies the marked rows.
#![allow(dead_code, clippy::all)]

mod app;
mod columns_filter;
mod common;
mod csv;
mod delimiter;
pub mod errors;
mod find;
mod help;
mod history;
mod input;
mod sort;
mod theme;
mod ui;
mod view;
mod wrap;

pub use app::{App as Table, WrapMode};
pub use delimiter::sniff_delimiter;
pub use theme::Theme;
