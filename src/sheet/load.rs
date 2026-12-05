//! Reading spreadsheet files into a [`Workbook`], on a worker thread.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use calamine::{Data, Reader};

use super::{CellValue, SheetData, Workbook};

/// What a worker sends back: the generation it was started for, and the workbook or why it could not be read.
pub type LoadResult = (u64, Result<Workbook, String>);

/// The magic bytes of an OLE compound file, which is what an encrypted `.xlsx` is.
const COMPOUND_FILE_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// Read `path` on a new thread and send the result, tagged with `generation`, to `sender`.
pub fn spawn_load(path: PathBuf, generation: u64, sender: Sender<LoadResult>) {
    let failed = sender.clone();
    let started = std::thread::Builder::new().name("ekphos-sheet".to_string()).spawn(move || {
        let result = std::panic::catch_unwind(|| load_workbook(&path)).unwrap_or_else(|_| Err("Couldn't read this spreadsheet: the file is damaged".to_string()));
        let _ = sender.send((generation, result));
    });
    if started.is_err() {
        let _ = failed.send((generation, Err("Couldn't start reading the spreadsheet".to_string())));
    }
}

/// Read a spreadsheet file. `Err` is a sentence for the viewer, never a panic.
pub fn load_workbook(path: &Path) -> Result<Workbook, String> {
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_ascii_lowercase();
    let workbook = match extension.as_str() {
        "csv" => load_delimited(path, b','),
        "tsv" => load_delimited(path, b'\t'),
        _ => load_calamine(path),
    }
    .map_err(|error| format!("Couldn't read this spreadsheet: {error}"))?;
    if workbook.sheets.is_empty() {
        return Err("Couldn't read this spreadsheet: it has no sheets".to_string());
    }
    Ok(workbook)
}

fn load_calamine(path: &Path) -> Result<Workbook, String> {
    let mut head = [0u8; 8];
    let read = std::fs::File::open(path).and_then(|mut file| std::io::Read::read(&mut file, &mut head)).map_err(|error| error.to_string())?;
    let is_xml_workbook = path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| ["xlsx", "xlsm"].iter().any(|xml| extension.eq_ignore_ascii_case(xml)));
    if read == head.len() && head == COMPOUND_FILE_MAGIC && is_xml_workbook {
        return Err("the workbook is password-protected (encrypted)".to_string());
    }
    let mut book = calamine::open_workbook_auto(path).map_err(|error| error.to_string())?;
    let mut sheets = Vec::new();
    for name in book.sheet_names() {
        let range = book.worksheet_range(&name).map_err(|error| format!("sheet \"{name}\": {error}"))?;
        let (origin_row, origin_column) = range.start().unwrap_or((0, 0));
        let mut rows: Vec<Vec<CellValue>> = vec![Vec::new(); origin_row as usize];
        for cells in range.rows() {
            let mut row = vec![CellValue::Empty; origin_column as usize];
            row.extend(cells.iter().map(convert));
            rows.push(row);
        }
        let mut formulas = HashMap::new();
        if let Ok(range) = book.worksheet_formula(&name) {
            let (formula_row, formula_column) = range.start().unwrap_or((0, 0));
            for (row, column, formula) in range.cells() {
                if !formula.is_empty() {
                    formulas.insert((formula_row + row as u32, formula_column + column as u32), formula.trim_start_matches('=').to_string());
                }
            }
        }
        sheets.push(SheetData::new(name, rows, formulas));
    }
    Ok(Workbook { sheets })
}

fn convert(data: &Data) -> CellValue {
    match data {
        Data::Empty => CellValue::Empty,
        Data::String(text) if text.is_empty() => CellValue::Empty,
        Data::String(text) => CellValue::Text(text.clone()),
        Data::Int(number) => CellValue::Numeric(number.to_string()),
        Data::Float(number) => CellValue::Number(*number),
        Data::Bool(value) => CellValue::Bool(*value),
        Data::DateTime(date) => match date.as_datetime() {
            _ if date.is_duration() => CellValue::Date(duration_text(date.as_f64())),
            Some(moment) if (0.0..1.0).contains(&date.as_f64()) => CellValue::Date(moment.format("%H:%M:%S").to_string()),
            Some(moment) if moment.time() == chrono::NaiveTime::MIN => CellValue::Date(moment.format("%Y-%m-%d").to_string()),
            Some(moment) => CellValue::Date(moment.format("%Y-%m-%d %H:%M:%S").to_string()),
            None => CellValue::Number(date.as_f64()),
        },
        Data::DateTimeIso(text) => CellValue::Date(text.clone()),
        Data::DurationIso(text) => CellValue::Text(text.clone()),
        Data::Error(error) => CellValue::Error(error.to_string()),
    }
}

/// A duration given in days as `h:mm:ss` (hours may pass 24).
fn duration_text(days: f64) -> String {
    let seconds = (days * 86_400.0).round() as i64;
    let sign = if seconds < 0 { "-" } else { "" };
    let seconds = seconds.abs();
    format!("{sign}{}:{:02}:{:02}", seconds / 3600, seconds % 3600 / 60, seconds % 60)
}

fn load_delimited(path: &Path, delimiter: u8) -> Result<Workbook, String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    let name = path.file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or_else(|| "Sheet1".to_string());
    Ok(Workbook { sheets: vec![parse_delimited(&name, bytes, delimiter)?] })
}

/// A delimited text file as one sheet. Cells that read as numbers keep their text and align right.
pub fn parse_delimited(name: &str, bytes: &[u8], delimiter: u8) -> Result<SheetData, String> {
    let mut reader = csv::ReaderBuilder::new().has_headers(false).flexible(true).delimiter(delimiter).from_reader(bytes);
    let mut rows = Vec::new();
    for record in reader.byte_records() {
        let record = record.map_err(|error| error.to_string())?;
        rows.push(record.iter().map(|field| cell_from_text(&String::from_utf8_lossy(field))).collect());
    }
    Ok(SheetData::new(name, rows, HashMap::new()))
}

fn cell_from_text(text: &str) -> CellValue {
    if text.is_empty() {
        return CellValue::Empty;
    }
    let trimmed = text.trim();
    let padded_integer = trimmed.len() > 1 && trimmed.starts_with('0') && !trimmed.starts_with("0.");
    if !padded_integer && trimmed.parse::<f64>().is_ok_and(f64::is_finite) {
        return CellValue::Numeric(trimmed.to_string());
    }
    CellValue::Text(text.to_string())
}
