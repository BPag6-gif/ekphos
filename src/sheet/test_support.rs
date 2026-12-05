//! Spreadsheet files built in memory for tests.
use rust_xlsxwriter::{ExcelDateTime, Format, Formula, Workbook};

/// A two-sheet workbook. `Sales` is `Item | Qty | Date | Done | Total` with a header row and two data rows, the
/// totals being formulas with cached values; `Notes` holds one text cell.
pub(crate) fn sample_xlsx() -> Vec<u8> {
    let mut book = Workbook::new();
    let date = Format::new().set_num_format("yyyy-mm-dd");
    let moment = Format::new().set_num_format("yyyy-mm-dd hh:mm:ss");
    let sales = book.add_worksheet();
    sales.set_name("Sales").unwrap();
    for (column, title) in ["Item", "Qty", "Date", "Done", "Total"].into_iter().enumerate() {
        sales.write_string(0, column as u16, title).unwrap();
    }
    sales.write_string(1, 0, "Apples").unwrap();
    sales.write_number(1, 1, 3.0).unwrap();
    sales.write_datetime_with_format(1, 2, ExcelDateTime::from_ymd(2024, 3, 5).unwrap(), &date).unwrap();
    sales.write_boolean(1, 3, true).unwrap();
    sales.write_formula(1, 4, Formula::new("=B2*2").set_result("6")).unwrap();
    sales.write_string(2, 0, "Pears").unwrap();
    sales.write_number(2, 1, 1234.5).unwrap();
    sales.write_datetime_with_format(2, 2, ExcelDateTime::from_ymd(2024, 3, 6).unwrap().and_hms(13, 45, 30).unwrap(), &moment).unwrap();
    sales.write_boolean(2, 3, false).unwrap();
    sales.write_formula(2, 4, Formula::new("=B3*2").set_result("2469")).unwrap();
    let notes = book.add_worksheet();
    notes.set_name("Notes").unwrap();
    notes.write_string(0, 0, "hello").unwrap();
    book.save_to_buffer().unwrap()
}

/// A workbook with one sheet of `rows` rows: `n | row n | n * 1.5`.
pub(crate) fn tall_xlsx(rows: u32) -> Vec<u8> {
    let mut book = Workbook::new();
    let sheet = book.add_worksheet();
    sheet.set_name("Big").unwrap();
    for row in 0..rows {
        sheet.write_number(row, 0, f64::from(row + 1)).unwrap();
        sheet.write_string(row, 1, format!("row {}", row + 1)).unwrap();
        sheet.write_number(row, 2, f64::from(row + 1) * 1.5).unwrap();
    }
    book.save_to_buffer().unwrap()
}
