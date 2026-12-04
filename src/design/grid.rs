//! The committed drawing ([`Grid`]) and sparse overlays ([`Layer`]: a drag's scratch preview, an undo
//! diff, a snap correction). A space is an empty cell; a layer entry of `' '` erases.

use std::collections::BTreeMap;

use super::{glyphs, Pos};

/// Dense rows of characters anchored at (0, 0). Rows grow on demand; trailing spaces are not significant.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Grid {
    rows: Vec<Vec<char>>,
}

impl Grid {
    /// Parse a plain-text grid (one line per row; `\r` and trailing spaces dropped; tabs become spaces).
    pub fn from_text(text: &str) -> Self {
        let mut rows: Vec<Vec<char>> = text.split('\n').map(|line| line.trim_end_matches('\r').chars().map(|c| if c == '\t' { ' ' } else { c }).collect()).collect();
        for row in &mut rows {
            while row.last() == Some(&' ') {
                row.pop();
            }
        }
        while rows.last().is_some_and(Vec::is_empty) {
            rows.pop();
        }
        Self { rows }
    }

    /// The grid as text: each row right-trimmed, trailing empty rows dropped, `\n` between rows and no
    /// final newline. `ascii` renders box drawing as `+-|<>^v`.
    pub fn to_text(&self, ascii: bool) -> String {
        let mut lines: Vec<String> = self.rows.iter().map(|row| row.iter().map(|&c| if ascii { glyphs::to_ascii(c) } else { c }).collect::<String>().trim_end().to_string()).collect();
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        lines.join("\n")
    }

    pub fn get(&self, (x, y): Pos) -> char {
        if x < 0 || y < 0 {
            return ' ';
        }
        self.rows.get(y as usize).and_then(|row| row.get(x as usize)).copied().unwrap_or(' ')
    }

    pub fn set(&mut self, (x, y): Pos, c: char) {
        if x < 0 || y < 0 {
            return;
        }
        let (x, y) = (x as usize, y as usize);
        if c == ' ' && self.get((x as i32, y as i32)) == ' ' {
            return;
        }
        if self.rows.len() <= y {
            self.rows.resize_with(y + 1, Vec::new);
        }
        let row = &mut self.rows[y];
        if row.len() <= x {
            row.resize(x + 1, ' ');
        }
        row[x] = c;
        if c == ' ' {
            while row.last() == Some(&' ') {
                row.pop();
            }
        }
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// The width of the widest row.
    pub fn width(&self) -> usize {
        self.rows.iter().map(Vec::len).max().unwrap_or(0)
    }

    /// Apply `layer` and return the diff that undoes it (only cells whose value changed).
    pub fn apply(&mut self, layer: &Layer) -> Layer {
        let mut undo = Layer::default();
        for (&pos, &c) in layer.iter() {
            let old = self.get(pos);
            if old != c {
                undo.set(pos, old);
                self.set(pos, c);
            }
        }
        undo
    }
}

/// A sparse set of cell writes, ordered for determinism. `' '` means "erase this cell".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Layer {
    cells: BTreeMap<Pos, char>,
}

impl Layer {
    pub fn set(&mut self, pos: Pos, c: char) {
        self.cells.insert(pos, c);
    }

    pub fn get(&self, pos: Pos) -> Option<char> {
        self.cells.get(&pos).copied()
    }

    pub fn has(&self, pos: Pos) -> bool {
        self.cells.contains_key(&pos)
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn clear(&mut self) {
        self.cells.clear();
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Pos, &char)> {
        self.cells.iter()
    }

    pub fn positions(&self) -> Vec<Pos> {
        self.cells.keys().copied().collect()
    }

    /// Overwrite this layer's cells with `other`'s.
    pub fn set_from(&mut self, other: &Layer) {
        for (&pos, &c) in other.iter() {
            self.cells.insert(pos, c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_round_trip_trims_trailing_spaces_and_rows() {
        let grid = Grid::from_text("┌─┐  \r\n│ │\n└─┘\n\n   \n");
        assert_eq!(grid.to_text(false), "┌─┐\n│ │\n└─┘");
        assert_eq!(grid.to_text(true), "+-+\n| |\n+-+");
    }

    #[test]
    fn apply_returns_an_undo_diff_of_only_the_changed_cells() {
        let mut grid = Grid::from_text("ab");
        let mut layer = Layer::default();
        layer.set((0, 0), 'a');
        layer.set((1, 0), ' ');
        layer.set((3, 1), 'z');
        let undo = grid.apply(&layer);
        assert_eq!(grid.to_text(false), "a\n   z");
        assert_eq!(undo.len(), 2);
        grid.apply(&undo);
        assert_eq!(grid.to_text(false), "ab");
    }
}
