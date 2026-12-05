use super::load::{load_workbook, parse_delimited};
use super::test_support::{sample_xlsx, tall_xlsx};
use super::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A file with `bytes` in a fresh temp folder.
fn file(name: &str, bytes: &[u8]) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("ekphos-sheet-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn forget(path: &std::path::Path) {
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn an_xlsx_file_loads_every_sheet_with_typed_cells() {
    let path = file("Book.xlsx", &sample_xlsx());
    let book = load_workbook(&path).unwrap();
    forget(&path);
    assert_eq!(book.sheets.iter().map(|sheet| sheet.name.as_str()).collect::<Vec<_>>(), ["Sales", "Notes"]);
    let sales = &book.sheets[0];
    assert_eq!((sales.row_count(), sales.column_count()), (3, 5));
    assert_eq!(sales.cell(0, 0), &CellValue::Text("Item".into()));
    assert!(sales.cell(1, 1).is_right_aligned() && sales.cell(1, 1).display() == "3", "{:?}", sales.cell(1, 1));
    assert_eq!(sales.cell(2, 1).display(), "1234.5");
    assert_eq!(sales.cell(1, 2), &CellValue::Date("2024-03-05".into()));
    assert_eq!(sales.cell(2, 2), &CellValue::Date("2024-03-06 13:45:30".into()));
    assert_eq!(sales.cell(1, 3), &CellValue::Bool(true));
    assert_eq!(sales.cell(2, 3).display(), "FALSE");
    assert_eq!(sales.cell(5, 5), &CellValue::Empty, "beyond the data is empty");
    assert_eq!(book.sheets[1].cell(0, 0), &CellValue::Text("hello".into()));
}

#[test]
fn formulas_show_in_the_bar_and_their_cached_values_in_the_cells() {
    let path = file("Book.xlsx", &sample_xlsx());
    let book = load_workbook(&path).unwrap();
    forget(&path);
    let sales = &book.sheets[0];
    assert_eq!(sales.cell(1, 4).display(), "6");
    assert_eq!(sales.raw(1, 4), "=B2*2");
    assert_eq!(sales.raw(2, 4), "=B3*2");
    assert_eq!(sales.raw(1, 1), "3", "a plain cell shows its value");
    assert_eq!(sales.raw(1, 0), "Apples");
}

#[test]
fn delimited_text_keeps_numbers_as_written_and_ragged_rows() {
    let sheet = parse_delimited("Data", b"name,qty,code\n\"Smith, J\",1.50,007\nx,-2\n\n", b',').unwrap();
    assert_eq!(sheet.name, "Data");
    assert_eq!(sheet.cell(1, 0), &CellValue::Text("Smith, J".into()));
    assert_eq!(sheet.cell(1, 1), &CellValue::Numeric("1.50".into()));
    assert_eq!(sheet.cell(1, 2), &CellValue::Text("007".into()), "zero-padded codes stay text");
    assert_eq!(sheet.cell(2, 1).display(), "-2");
    assert_eq!(sheet.cell(2, 2), &CellValue::Empty);
    assert_eq!((sheet.row_count(), sheet.column_count()), (3, 3), "blank lines are skipped by the reader");
    let tabs = parse_delimited("T", b"a\tb\n1\t2", b'\t').unwrap();
    assert_eq!(tabs.cell(1, 1).display(), "2");
}

#[test]
fn csv_and_tsv_files_load_through_the_file_loader() {
    let csv = file("Prices.csv", "\u{feff}item,price\nTea,3.5\n".as_bytes());
    let book = load_workbook(&csv).unwrap();
    forget(&csv);
    assert_eq!(book.sheets[0].name, "Prices");
    assert_eq!(book.sheets[0].cell(0, 0), &CellValue::Text("item".into()), "a byte order mark is dropped");
    assert!(book.sheets[0].cell(1, 1).is_right_aligned());
    let tsv = file("Grid.TSV", b"a\tb\n");
    let book = load_workbook(&tsv).unwrap();
    forget(&tsv);
    assert_eq!(book.sheets[0].cell(0, 1), &CellValue::Text("b".into()));
}

#[test]
fn unreadable_files_give_a_message_not_a_panic() {
    let junk = file("Broken.xlsx", b"this is not a workbook");
    let message = load_workbook(&junk).unwrap_err();
    forget(&junk);
    assert!(message.starts_with("Couldn't read this spreadsheet: "), "{message}");
    let encrypted = file("Locked.xlsx", &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0, 0, 0]);
    let message = load_workbook(&encrypted).unwrap_err();
    forget(&encrypted);
    assert!(message.contains("password-protected"), "{message}");
    let truncated = file("Cut.xlsx", &sample_xlsx()[..200]);
    assert!(load_workbook(&truncated).unwrap_err().starts_with("Couldn't read"));
    forget(&truncated);
    assert!(load_workbook(std::path::Path::new("/nonexistent/none.xlsx")).is_err());
}

#[test]
fn column_widths_follow_the_first_rows_and_are_clamped() {
    let mut rows = vec![vec![CellValue::Text("ab".into()), CellValue::Text("x".repeat(80)), CellValue::Text("a medium cell".into())]];
    rows.extend((0..300).map(|_| vec![CellValue::Empty, CellValue::Empty, CellValue::Empty]));
    rows[250][0] = CellValue::Text("a very long cell far below the sampled rows".into());
    let sheet = SheetData::new("S", rows, HashMap::new());
    assert_eq!(sheet.width_of(0), MIN_COLUMN_WIDTH, "short content is widened to the minimum; rows past the first 200 do not count");
    assert_eq!(sheet.width_of(1), MAX_COLUMN_WIDTH, "long content is clamped");
    assert_eq!(sheet.width_of(2), 13);
    assert_eq!(sheet.drawn_width(2), 15, "a space before and the separator after");
}

#[test]
fn truncation_ends_in_an_ellipsis_and_counts_terminal_cells() {
    assert_eq!(truncate("abcdefghij", 5), "abcd…");
    assert_eq!(truncate("abc", 5), "abc");
    assert_eq!(truncate("abcdef", 6), "abcdef");
    assert_eq!(truncate("日本語です", 5), "日本…", "wide characters take two cells");
    assert_eq!(truncate("abc", 0), "");
}

#[test]
fn columns_are_lettered_like_spreadsheets() {
    assert_eq!([0, 1, 25, 26, 27, 51, 52, 701, 702].map(column_label), ["A", "B", "Z", "AA", "AB", "AZ", "BA", "ZZ", "AAA"]);
    assert_eq!(address(2, 1), "B3");
    assert_eq!(CellRange::between((4, 3), (1, 1)).label(), "B2:D5");
}

#[test]
fn numbers_are_shown_without_float_noise() {
    assert_eq!(format_number(3.0), "3");
    assert_eq!(format_number(0.1 + 0.2), "0.3");
    assert_eq!(format_number(1234.5), "1234.5");
    assert_eq!(format_number(-0.25), "-0.25");
    assert_eq!(format_number(1.5e20), "1.5e20");
    assert_eq!(format_number(0.0), "0");
}

#[test]
fn a_range_copies_as_tab_separated_text() {
    let sheet = parse_delimited("S", b"a,b,c\n1,\"two\nlines\",3\n4,5,6\n", b',').unwrap();
    assert_eq!(sheet.tsv(CellRange::between((0, 0), (0, 2))), "a\tb\tc");
    assert_eq!(sheet.tsv(CellRange::between((1, 2), (0, 1))), "b\tc\ntwo lines\t3", "corners in any order, line breaks flattened");
    assert_eq!(sheet.tsv(CellRange::between((2, 2), (2, 2))), "6");
    assert_eq!(sheet.tsv(CellRange::between((2, 1), (3, 4))), "5\t6\t\t\n\t\t\t", "past the data is empty");
}

#[test]
fn a_big_sheet_loads_with_all_its_rows() {
    let path = file("Tall.xlsx", &tall_xlsx(20_000));
    let book = load_workbook(&path).unwrap();
    forget(&path);
    assert_eq!(book.sheets[0].row_count(), 20_000);
    assert_eq!(book.sheets[0].cell(19_999, 1).display(), "row 20000");
    assert_eq!(book.sheets[0].cell(1, 2).display(), "3");
}
