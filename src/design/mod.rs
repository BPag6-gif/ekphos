//! Design files: an ASCII / Unicode box-drawing diagram editor (developer mode).
//!
//! A design file is `Name.design.md`: a Markdown note whose first block is a fenced ```` ```asciiflow ````
//! code block holding the drawing as a plain-text grid, followed by free Markdown documentation (see
//! [`format`]). When developer mode is on, ekphos replaces the content pane with this editor and the
//! outline pane with a live Markdown editor of the documentation.
//!
//! The drawing model and tools are a Rust re-implementation of **asciiflow**
//! (<https://github.com/lewish/asciiflow>) by Lewis Hemens: the committed grid plus a scratch layer
//! previewed during a drag, the box / elbow-line / arrow / freeform / text / erase tools, and the
//! box-drawing connection ("snap") logic that merges junctions where lines and boxes meet. The glyph
//! connection tables and the snap algorithm in [`glyphs`] and [`snap`] are ported from asciiflow's
//! `characters.ts` and `snap.ts`. asciiflow is distributed under the MIT License:
//!
//! ```text
//! MIT License
//!
//! Copyright (c) 2021 Lewis Hemens
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE.
//! ```
//!
//! This module is pure (no terminal or app state); `app::state::design_state`, `ui::design_view` and
//! `event::handler::design` wire it into ekphos.

pub mod editor;
pub mod format;
pub mod glyphs;
pub mod grid;
pub mod snap;

pub use editor::{DesignEditor, Tool};
pub use format::DesignFile;
pub use grid::{Grid, Layer};

/// A grid cell: `(column, row)`. The canvas lives in the non-negative quadrant (see [`MAX_COLS`]).
pub type Pos = (i32, i32);

/// Canvas bounds ("infinite-ish", like asciiflow's fixed-size grid).
pub const MAX_COLS: i32 = 4000;
pub const MAX_ROWS: i32 = 2000;

/// Clamp a position onto the canvas.
pub fn clamp(pos: Pos) -> Pos {
    (pos.0.clamp(0, MAX_COLS - 1), pos.1.clamp(0, MAX_ROWS - 1))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

impl Dir {
    pub const ALL: [Dir; 4] = [Dir::Up, Dir::Down, Dir::Left, Dir::Right];

    pub const fn opposite(self) -> Dir {
        match self {
            Dir::Up => Dir::Down,
            Dir::Down => Dir::Up,
            Dir::Left => Dir::Right,
            Dir::Right => Dir::Left,
        }
    }

    pub const fn bit(self) -> u8 {
        match self {
            Dir::Up => 1,
            Dir::Down => 2,
            Dir::Left => 4,
            Dir::Right => 8,
        }
    }

    pub const fn step(self, pos: Pos) -> Pos {
        match self {
            Dir::Up => (pos.0, pos.1 - 1),
            Dir::Down => (pos.0, pos.1 + 1),
            Dir::Left => (pos.0 - 1, pos.1),
            Dir::Right => (pos.0 + 1, pos.1),
        }
    }
}
