//! Spreadsheets as a read-only cell grid: the data model, cell formatting and TSV copying.
//!
//! The look and feel (column letters over a row-number gutter, a cell cursor, an address and content bar for the
//! current cell, vim-style movement, fixed-width columns with truncated cells, `v` to select a range and `y` to
//! yank it) follows [maaslalani/sheets](https://github.com/maaslalani/sheets), a Go terminal spreadsheet (MIT).
//! No code is shared with it: this is an independent Rust implementation of the same interaction design.
//!
//! [`load`] reads `.xlsx`/`.xlsm`/`.xls`/`.ods` (calamine) and `.csv`/`.tsv` (csv) into a [`Workbook`] off the
//! UI thread. Cached values are shown; a formula, when the file stores one, appears in the content bar as written.
//! Nothing is evaluated and nothing is ever written back.
use std::borrow::Cow;
use std::collections::HashMap;

use unicode_width::UnicodeWidthChar;

pub mod load;

#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod tests;

/// Narrowest and widest a column is drawn, in terminal cells.
pub const MIN_COLUMN_WIDTH: u16 = 4;
pub const MAX_COLUMN_WIDTH: u16 = 30;
/// Rows from the top that decide a column's width, so a huge sheet opens at once.
pub const WIDTH_SAMPLE_ROWS: usize = 200;

/// One cell's value.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum CellValue {
    #[default]
    Empty,
    Text(String),
    Number(f64),
    /// A number shown as written (an integer too big for `f64`, or a number in a CSV file).
    Numeric(String),
    Bool(bool),
    /// A date or time, already formatted (ISO 8601).
    Date(String),
    /// A spreadsheet error such as `#DIV/0!`.
    Error(String),
}

impl CellValue {
    /// The cell as drawn: numbers trimmed of float noise, booleans as `TRUE`/`FALSE`, control characters as spaces.
    pub fn display(&self) -> Cow<'_, str> {
        match self {
            Self::Empty => Cow::Borrowed(""),
            Self::Text(text) | Self::Numeric(text) | Self::Date(text) | Self::Error(text) => one_line(text),
            Self::Number(number) => Cow::Owned(format_number(*number)),
            Self::Bool(true) => Cow::Borrowed("TRUE"),
            Self::Bool(false) => Cow::Borrowed("FALSE"),
        }
    }

    /// Numbers and dates sit against the right edge of their column, text against the left.
    pub const fn is_right_aligned(&self) -> bool {
        matches!(self, Self::Number(_) | Self::Numeric(_) | Self::Date(_))
    }

    pub const fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    /// The value in full precision, as the content bar shows it when the cell holds no formula.
    pub fn raw(&self) -> Cow<'_, str> {
        match self {
            Self::Number(number) => Cow::Owned(number.to_string()),
            Self::Text(text) => Cow::Borrowed(text),
            other => other.display(),
        }
    }
}

/// Text with tabs and line breaks turned into spaces, so a cell is always one terminal row.
fn one_line(text: &str) -> Cow<'_, str> {
    if text.chars().any(char::is_control) {
        Cow::Owned(text.chars().map(|character| if character.is_control() { ' ' } else { character }).collect())
    } else {
        Cow::Borrowed(text)
    }
}

/// A float without noise: whole numbers without a fraction, others to at most ten decimals.
pub fn format_number(number: f64) -> String {
    if !number.is_finite() {
        return number.to_string();
    }
    if number.fract() == 0.0 && number.abs() < 1e15 {
        return format!("{number:.0}");
    }
    if number != 0.0 && !(1e-6..1e15).contains(&number.abs()) {
        return format!("{number:e}");
    }
    let fixed = format!("{number:.10}");
    fixed.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A sheet's cells.
#[derive(Clone, Debug, Default)]
pub struct SheetData {
    pub name: String,
    /// Rows from the first row of the sheet; each is trimmed of trailing empty cells.
    pub rows: Vec<Vec<CellValue>>,
    /// Columns in the widest row.
    pub columns: usize,
    /// Formulas by `(row, column)`, without a leading `=`.
    pub formulas: HashMap<(u32, u32), String>,
    /// Drawn width of each column.
    pub widths: Vec<u16>,
}

static EMPTY: CellValue = CellValue::Empty;

impl SheetData {
    pub fn new(name: impl Into<String>, rows: Vec<Vec<CellValue>>, formulas: HashMap<(u32, u32), String>) -> Self {
        let mut sheet = Self { name: name.into(), rows, columns: 0, formulas, widths: Vec::new() };
        sheet.finish();
        sheet
    }

    /// Trim the rows, count the columns and work out the column widths.
    fn finish(&mut self) {
        for row in &mut self.rows {
            while row.last().is_some_and(CellValue::is_empty) {
                row.pop();
            }
        }
        while self.rows.last().is_some_and(Vec::is_empty) {
            self.rows.pop();
        }
        let formula_columns = self.formulas.keys().map(|(_, column)| *column as usize + 1).max().unwrap_or(0);
        self.columns = self.rows.iter().map(Vec::len).max().unwrap_or(0).max(formula_columns);
        let formula_rows = self.formulas.keys().map(|(row, _)| *row as usize + 1).max().unwrap_or(0);
        if formula_rows > self.rows.len() {
            self.rows.resize(formula_rows, Vec::new());
        }
        self.widths = (0..self.columns).map(|column| self.measure_column(column)).collect();
    }

    fn measure_column(&self, column: usize) -> u16 {
        let widest = self.rows.iter().take(WIDTH_SAMPLE_ROWS).filter_map(|row| row.get(column)).map(|cell| text_width(&cell.display())).max().unwrap_or(0);
        let label = column_label(column).len();
        (widest.max(label).min(usize::from(MAX_COLUMN_WIDTH)) as u16).max(MIN_COLUMN_WIDTH)
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn column_count(&self) -> usize {
        self.columns
    }

    pub fn cell(&self, row: usize, column: usize) -> &CellValue {
        self.rows.get(row).and_then(|cells| cells.get(column)).unwrap_or(&EMPTY)
    }

    /// The width a column is drawn at; columns past the data take the minimum.
    pub fn width_of(&self, column: usize) -> u16 {
        self.widths.get(column).copied().unwrap_or(MIN_COLUMN_WIDTH + 4)
    }

    /// A column's width on screen: its cells, a space before them and the `│` after.
    pub fn drawn_width(&self, column: usize) -> u16 {
        self.width_of(column) + 2
    }

    /// What the content bar shows for a cell: its formula (with `=`) when the file stores one, else its value.
    pub fn raw(&self, row: usize, column: usize) -> String {
        match self.formulas.get(&(row as u32, column as u32)) {
            Some(formula) => format!("={formula}"),
            None => self.cell(row, column).raw().into_owned(),
        }
    }

    /// The cells of `range` as tab-separated lines, as spreadsheets copy them.
    pub fn tsv(&self, range: CellRange) -> String {
        let mut text = String::new();
        for row in range.top..=range.bottom {
            if row > range.top {
                text.push('\n');
            }
            for column in range.left..=range.right {
                if column > range.left {
                    text.push('\t');
                }
                text.push_str(&self.cell(row, column).display());
            }
        }
        text
    }
}

/// A rectangle of cells, inclusive on every side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRange {
    pub top: usize,
    pub left: usize,
    pub bottom: usize,
    pub right: usize,
}

impl CellRange {
    /// The rectangle between two corners given in any order.
    pub fn between(first: (usize, usize), second: (usize, usize)) -> Self {
        Self { top: first.0.min(second.0), left: first.1.min(second.1), bottom: first.0.max(second.0), right: first.1.max(second.1) }
    }

    pub fn contains(&self, row: usize, column: usize) -> bool {
        (self.top..=self.bottom).contains(&row) && (self.left..=self.right).contains(&column)
    }

    pub fn is_single(&self) -> bool {
        self.top == self.bottom && self.left == self.right
    }

    pub fn cell_count(&self) -> usize {
        (self.bottom - self.top + 1) * (self.right - self.left + 1)
    }

    /// `B2` or `B2:D5`.
    pub fn label(&self) -> String {
        if self.is_single() {
            address(self.top, self.left)
        } else {
            format!("{}:{}", address(self.top, self.left), address(self.bottom, self.right))
        }
    }
}

/// A workbook: the sheets of a file, in order.
#[derive(Clone, Debug, Default)]
pub struct Workbook {
    pub sheets: Vec<SheetData>,
}

/// `A`, `B`, ..., `Z`, `AA`, ... for a zero-based column.
pub fn column_label(mut column: usize) -> String {
    let mut label = Vec::new();
    loop {
        label.push(b'A' + (column % 26) as u8);
        if column < 26 {
            break;
        }
        column = column / 26 - 1;
    }
    label.reverse();
    String::from_utf8(label).unwrap_or_default()
}

/// `B3` for zero-based `(row, column)` = `(2, 1)`.
pub fn address(row: usize, column: usize) -> String {
    format!("{}{}", column_label(column), row + 1)
}

/// Terminal cells `text` takes.
pub fn text_width(text: &str) -> usize {
    text.chars().map(|character| character.width().unwrap_or(0)).sum()
}

/// `text` cut to `width` terminal cells, ending in `…` when something was cut.
pub fn truncate(text: &str, width: usize) -> String {
    if text_width(text) <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let mut cut = String::new();
    let mut used = 0;
    for character in text.chars() {
        let advance = character.width().unwrap_or(0);
        if used + advance > width - 1 {
            break;
        }
        used += advance;
        cut.push(character);
    }
    cut.push('…');
    cut
}
