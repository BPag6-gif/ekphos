//! Spreadsheets in the app: listed in the tree, shown as a cell grid, moved through by keys, mouse and wheel,
//! copied as TSV, and never written.
use super::*;
use crate::app::{AppDependencies, ContextAction, ContextTarget};
use crate::sheet::test_support::sample_xlsx;
use crate::ui::regions::Target;
use crate::ui::row_viewport::tests::wheel_calls;
use crate::vault::VaultFileKind;
use ratatui::backend::TestBackend;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

const SPREADSHEET_READ_ONLY: &str = "Spreadsheets are read-only";

struct SheetApp {
    app: App,
    root: PathBuf,
    terminal: Terminal<TestBackend>,
}

impl Drop for SheetApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A header (`id | name | value`) and then `n | row n | n * 1.5` rows, as a workbook.
fn numbered_xlsx(rows: usize) -> Vec<u8> {
    numbered_xlsx_with(rows, None)
}

/// [`numbered_xlsx`], with the name of row `edited.0` replaced by `edited.1`.
fn numbered_xlsx_with(rows: usize, edited: Option<(usize, &str)>) -> Vec<u8> {
    let mut book = rust_xlsxwriter::Workbook::new();
    let sheet = book.add_worksheet();
    for (column, title) in ["id", "name", "value"].into_iter().enumerate() {
        sheet.write_string(0, column as u16, title).unwrap();
    }
    for row in 1..=rows {
        sheet.write_number(row as u32, 0, row as f64).unwrap();
        match edited {
            Some((edited_row, text)) if edited_row == row => sheet.write_string(row as u32, 1, text).unwrap(),
            _ => sheet.write_string(row as u32, 1, format!("row {row}")).unwrap(),
        };
        sheet.write_number(row as u32, 2, row as f64 * 1.5).unwrap();
    }
    book.save_to_buffer().unwrap()
}

/// One sheet holding the given rows of text cells.
fn text_xlsx(rows: &[Vec<String>]) -> Vec<u8> {
    let mut book = rust_xlsxwriter::Workbook::new();
    let sheet = book.add_worksheet();
    for (row, cells) in rows.iter().enumerate() {
        for (column, text) in cells.iter().enumerate() {
            sheet.write_string(row as u32, column as u16, text).unwrap();
        }
    }
    book.save_to_buffer().unwrap()
}

impl SheetApp {
    /// A vault holding `Note.md` and the given files, with `open` selected, in a terminal `height` rows tall.
    fn sized(files: &[(&str, Vec<u8>)], open: &str, height: u16) -> Self {
        let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ekphos-sheet-ui-{}-{id}", std::process::id()));
        let vault = root.join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        std::fs::write(vault.join("Note.md"), "# Note\n\nPlain note.\n").unwrap();
        for (name, bytes) in files {
            std::fs::write(vault.join(name), bytes).unwrap();
        }
        let config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, ..Default::default() };
        let dependencies = AppDependencies::headless(root.join("config"), root.join("cache"));
        let mut app = App::new_injected(config, vault.clone(), None, dependencies);
        app.state.show_welcome = false;
        app.state.show_changelog = false;
        app.state.dialog = DialogState::None;
        assert!(app.select_note_by_path(&vault.join(open)));
        app.state.focus = Focus::Content;
        let mut fixture = Self { app, root, terminal: Terminal::new(TestBackend::new(220, height)).unwrap() };
        fixture.settle();
        fixture
    }

    fn new(files: &[(&str, Vec<u8>)], open: &str) -> Self {
        Self::sized(files, open, 30)
    }

    /// Wait for the background read, then draw.
    fn settle(&mut self) {
        for _ in 0..6000 {
            self.app.poll_background();
            if !self.app.sheet_loading() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.draw();
    }

    fn vault(&self) -> PathBuf {
        self.root.join("vault")
    }

    fn draw(&mut self) {
        let app = &mut self.app;
        self.terminal.draw(|frame| crate::ui::render(frame, app)).unwrap();
    }

    fn screen(&self) -> String {
        let buffer = self.terminal.backend().buffer();
        (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    fn mouse(&mut self, kind: MouseEventKind, column: u16, row: u16) {
        self.app.state.pointer.remember_cell(column, row);
        handle_mouse_event(&mut self.app, crossterm::event::MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
        self.draw();
    }

    fn key(&mut self, code: KeyCode) {
        self.key_with(code, KeyModifiers::NONE);
    }

    fn key_with(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        handle_key_event(&mut self.app, crossterm::event::KeyEvent::new(code, modifiers)).unwrap();
        self.draw();
    }

    fn keys(&mut self, text: &str) {
        for character in text.chars() {
            self.key(KeyCode::Char(character));
        }
    }

    fn cursor(&self) -> (usize, usize) {
        let cursor = self.app.structured.sheet.cursor();
        (cursor.row, cursor.column)
    }

    fn top(&self) -> usize {
        self.app.structured.sheet.cursor().top
    }

    /// The screen position of the middle of cell `(row, column)`, which must be on screen.
    fn cell_position(&self, row: usize, column: usize) -> (u16, u16) {
        let view = &self.app.structured.sheet.view;
        let drawn = view.columns.iter().find(|drawn| drawn.column == column).unwrap_or_else(|| panic!("column {column} is not drawn:\n{}", self.screen()));
        (drawn.x + 2, view.body.y + (row - self.top()) as u16)
    }

    fn find_text(&self, needle: &str) -> (u16, u16) {
        let buffer = self.terminal.backend().buffer();
        for y in 0..buffer.area.height {
            let row: String = (0..buffer.area.width).map(|x| buffer[(x, y)].symbol().to_string()).collect();
            if let Some(byte) = row.find(needle) {
                return (row[..byte].chars().count() as u16, y);
            }
        }
        panic!("{needle:?} not drawn:\n{}", self.screen());
    }

    fn menu_actions(&self) -> Vec<ContextAction> {
        self.app.state.context_menu.as_ref().map(|menu| menu.items.iter().map(|item| item.action).collect()).unwrap_or_default()
    }

    fn clipboard(&self) -> String {
        self.app.clipboard().get_text().unwrap().unwrap_or_default()
    }

    fn titles(&self) -> Vec<String> {
        let mut titles: Vec<String> = self.app.vault.notes.iter().map(|note| note.title.clone()).collect();
        titles.sort();
        titles
    }
}

#[test]
fn the_tree_lists_spreadsheets_and_skips_lock_files() {
    let fixture = SheetApp::new(
        &[("Book.xlsx", sample_xlsx()), ("~$Book.xlsx", b"owner".to_vec()), (".~lock.Calc.ods#", b"lock".to_vec()), ("Old.xls", vec![0; 8]), ("Open.ods", vec![0; 8]), ("Macro.XLSM", vec![0; 8]), ("Skip.xlsb", vec![0; 8])],
        "Book.xlsx",
    );
    assert_eq!(fixture.titles(), ["Book", "Macro", "Note", "Old", "Open"]);
    assert!(fixture.app.vault.notes.iter().filter(|note| note.title != "Note").all(|note| note.kind == VaultFileKind::Sheet));
    assert!(fixture.screen().contains(crate::ui::icons::SHEET), "the spreadsheet icon is drawn in the tree:\n{}", fixture.screen());
    assert!(crate::vault::VaultFileKind::Sheet.is_read_only() && !VaultFileKind::Sheet.is_markdown() && !VaultFileKind::Sheet.renders_as_markdown());
    assert!(!VaultFileKind::creatable(true).contains(&VaultFileKind::Sheet), "the create dialog never offers spreadsheets");
}

#[test]
fn a_workbook_opens_as_a_grid_with_letters_numbers_bar_and_tabs() {
    let fixture = SheetApp::new(&[("Book.xlsx", sample_xlsx())], "Book.xlsx");
    assert_eq!(fixture.app.active_document_kind(), Some(VaultFileKind::Sheet));
    assert_eq!(fixture.app.current_body(), Some(""));
    let screen = fixture.screen();
    for expected in ["Book.xlsx", " A1 ", "Item", "Apples", "Pears", "2024-03-05", "2024-03-06 13:45:30", "TRUE", "FALSE", "1234.5", "Spreadsheet · read-only", "Sales", "Notes"] {
        assert!(screen.contains(expected), "{expected:?} missing:\n{screen}");
    }
    let header = fixture.find_text("Qty");
    let letters = fixture.find_text(" A ");
    assert_eq!(letters.1 + 1, header.1, "the column letters sit directly above the first row:\n{screen}");
    assert!(screen.contains("│"), "{screen}");
    let sheet = fixture.app.structured.sheet.sheet().unwrap();
    assert_eq!(sheet.name, "Sales");
    assert!(!fixture.app.document.outline.is_empty() && fixture.app.document.outline.len() == 2, "the sheets are the outline");
}

#[test]
fn the_bar_shows_the_address_and_the_formula_of_the_current_cell() {
    let mut fixture = SheetApp::new(&[("Book.xlsx", sample_xlsx())], "Book.xlsx");
    fixture.keys("j");
    fixture.keys("llll");
    assert_eq!(fixture.cursor(), (1, 4));
    let screen = fixture.screen();
    assert!(screen.contains(" E2 ") && screen.contains("=B2*2"), "the bar names the cell and its formula:\n{screen}");
    assert!(screen.contains('6'), "the cell itself shows the cached value:\n{screen}");
    fixture.keys("h");
    assert!(fixture.screen().contains(" D2 "), "{}", fixture.screen());
}

#[test]
fn vim_keys_and_arrows_move_the_cell_cursor() {
    let mut fixture = SheetApp::sized(&[("Data.xlsx", numbered_xlsx(60))], "Data.xlsx", 16);
    fixture.keys("jjj");
    assert_eq!(fixture.cursor(), (3, 0));
    fixture.keys("l");
    fixture.key(KeyCode::Right);
    assert_eq!(fixture.cursor(), (3, 2));
    fixture.key(KeyCode::Right);
    assert_eq!(fixture.cursor(), (3, 2), "the last column stops the cursor");
    fixture.key(KeyCode::Left);
    fixture.keys("k");
    fixture.key(KeyCode::Up);
    assert_eq!(fixture.cursor(), (1, 1));
    fixture.keys("$");
    assert_eq!(fixture.cursor(), (1, 2));
    fixture.keys("0");
    assert_eq!(fixture.cursor(), (1, 0));
    fixture.key(KeyCode::End);
    assert_eq!(fixture.cursor(), (1, 2));
    fixture.key(KeyCode::Home);
    assert_eq!(fixture.cursor(), (1, 0));
    fixture.keys("G");
    assert_eq!(fixture.cursor(), (60, 0), "G goes to the last row");
    fixture.keys("gg");
    assert_eq!(fixture.cursor(), (0, 0), "gg goes to the first row");
    fixture.key(KeyCode::PageDown);
    let page = fixture.app.structured.sheet.view.rows_visible;
    assert_eq!(fixture.cursor().0, page);
    fixture.key(KeyCode::PageUp);
    assert_eq!(fixture.cursor().0, 0);
    fixture.key_with(KeyCode::Char('d'), KeyModifiers::CONTROL);
    assert_eq!(fixture.cursor().0, (page as f32 / 2.0).round() as usize, "Ctrl+D moves half a page");
    fixture.key_with(KeyCode::Char('u'), KeyModifiers::CONTROL);
    assert_eq!(fixture.cursor().0, 0);
}

#[test]
fn the_view_follows_the_cursor_at_the_edges() {
    let mut fixture = SheetApp::sized(&[("Data.xlsx", numbered_xlsx(60))], "Data.xlsx", 16);
    let rows = fixture.app.structured.sheet.view.rows_visible;
    assert!(rows >= 5 && rows < 30, "{rows}");
    for _ in 0..rows - 1 {
        fixture.keys("j");
    }
    assert_eq!(fixture.top(), 0, "the cursor on the last visible row does not scroll");
    fixture.keys("j");
    assert_eq!(fixture.top(), 1, "one step past the bottom edge scrolls one row");
    assert_eq!(fixture.cursor().0, rows);
    fixture.keys("kkk");
    assert_eq!(fixture.top(), 1, "moving up inside the view does not scroll");
    for _ in 0..rows {
        fixture.keys("k");
    }
    assert_eq!(fixture.top(), 0, "past the top edge it scrolls back");
    assert!(fixture.screen().contains("row 1"), "{}", fixture.screen());
    fixture.keys("G");
    assert_eq!(fixture.top(), 61 - rows, "the last row sits on the bottom row");
    assert!(fixture.screen().contains("row 60"), "{}", fixture.screen());
}

#[test]
fn the_view_follows_the_cursor_across_columns() {
    let wide: Vec<String> = (0..40).map(|column| format!("column number {column}")).collect();
    let mut fixture = SheetApp::new(&[("Wide.xlsx", text_xlsx(&[wide.clone(), wide]))], "Wide.xlsx");
    assert_eq!(fixture.app.structured.sheet.cursor().left, 0);
    for _ in 0..39 {
        fixture.keys("l");
    }
    assert_eq!(fixture.cursor(), (0, 39));
    assert!(fixture.app.structured.sheet.cursor().left > 0);
    let drawn: Vec<usize> = fixture.app.structured.sheet.view.columns.iter().map(|drawn| drawn.column).collect();
    assert!(drawn.contains(&39), "the cursor's column is drawn: {drawn:?}");
    assert!(fixture.screen().contains("AN"), "column letters past Z read AA, AB, ...:\n{}", fixture.screen());
    fixture.keys("0");
    assert_eq!(fixture.app.structured.sheet.cursor().left, 0);
}

#[test]
fn numbers_sit_against_the_right_edge_of_their_column_and_text_against_the_left() {
    let fixture = SheetApp::new(&[("Book.xlsx", sample_xlsx())], "Book.xlsx");
    let view = &fixture.app.structured.sheet.view;
    let buffer = fixture.terminal.backend().buffer();
    let qty = view.columns.iter().find(|drawn| drawn.column == 1).unwrap();
    let item = view.columns.iter().find(|drawn| drawn.column == 0).unwrap();
    let sheet = fixture.app.structured.sheet.sheet().unwrap();
    let y = view.body.y + 2; // "Pears | 1234.5"
    let number_end = qty.x + 1 + sheet.width_of(1);
    let last_digit = buffer[(number_end - 1, y)].symbol().to_string();
    assert_eq!(last_digit, "5", "1234.5 ends on the column's last cell:\n{}", fixture.screen());
    let text_start = buffer[(item.x + 1, y)].symbol().to_string();
    assert_eq!(text_start, "P", "text starts on the column's first cell");
    // A short number in the same column is right-aligned too.
    let short = buffer[(number_end - 1, y - 1)].symbol().to_string();
    assert_eq!(short, "3");
}

#[test]
fn long_cells_are_cut_with_an_ellipsis() {
    let long = "x".repeat(60);
    let fixture = SheetApp::new(&[("Long.xlsx", text_xlsx(&[vec![long, "short".to_string()]]))], "Long.xlsx");
    let screen = fixture.screen();
    let row = screen.lines().find(|line| line.contains(" 1│")).expect("the first row is drawn");
    assert!(row.contains(&format!("│ {}…│", "x".repeat(29))), "30 cells wide, the last an ellipsis: {row}");
    assert!(!row.contains(&"x".repeat(31)));
    assert!(row.contains("short"));
    assert!(screen.contains(&"x".repeat(60)), "the bar shows the whole content:\n{screen}");
}

#[test]
fn sheets_switch_by_key_and_by_click_and_from_the_outline() {
    let mut fixture = SheetApp::new(&[("Book.xlsx", sample_xlsx())], "Book.xlsx");
    assert_eq!(fixture.app.structured.sheet.active, 0);
    fixture.keys("]");
    assert_eq!(fixture.app.structured.sheet.active, 1);
    assert!(fixture.screen().contains("hello") && !fixture.screen().contains("Apples"), "{}", fixture.screen());
    assert!(fixture.screen().contains(" A1 "), "the other sheet has its own cursor:\n{}", fixture.screen());
    fixture.keys("]");
    assert_eq!(fixture.app.structured.sheet.active, 0, "switching wraps around");
    fixture.keys("[");
    assert_eq!(fixture.app.structured.sheet.active, 1);
    fixture.key_with(KeyCode::PageUp, KeyModifiers::CONTROL);
    assert_eq!(fixture.app.structured.sheet.active, 0);
    fixture.key_with(KeyCode::PageDown, KeyModifiers::CONTROL);
    assert_eq!(fixture.app.structured.sheet.active, 1);
    // By click: the tab named Sales.
    let (x, y) = fixture.find_text("Sales");
    fixture.mouse(MouseEventKind::Down(MouseButton::Left), x + 1, y);
    assert_eq!(fixture.app.structured.sheet.active, 0);
    assert!(fixture.screen().contains("Apples"));
    // By the outline: it lists the sheet names, and clicking one shows it.
    assert_eq!(fixture.app.document.outline_state.selected(), Some(0), "the outline follows the active sheet");
    let (x, y) = fixture.find_text("Notes");
    let outline_row = (0..fixture.terminal.backend().buffer().area.height).filter_map(|row| fixture.app.state.regions.hit(x, row).map(|target| (row, target.clone()))).find(|(_, target)| matches!(target, Target::OutlineItem(1)));
    let (row, _) = outline_row.unwrap_or_else(|| panic!("no outline row for Notes (tab at {x},{y}):\n{}", fixture.screen()));
    let outline = fixture.app.state.outline_area;
    fixture.mouse(MouseEventKind::Down(MouseButton::Left), outline.x + 3, row);
    assert_eq!(fixture.app.structured.sheet.active, 1, "clicking a sheet in the outline switches to it");
    assert_eq!(fixture.app.state.focus, Focus::Content);
}

#[test]
fn the_wheel_scrolls_through_the_shared_viewport_code() {
    let mut fixture = SheetApp::sized(&[("Data.xlsx", numbered_xlsx(200))], "Data.xlsx", 16);
    let rows = fixture.app.structured.sheet.view.rows_visible;
    let (x, y) = fixture.cell_position(2, 1);
    let before = wheel_calls();
    for _ in 0..3 {
        fixture.app.state.pointer.remember_cell(x, y);
        handle_mouse_event(&mut fixture.app, crossterm::event::MouseEvent { kind: MouseEventKind::ScrollDown, column: x, row: y, modifiers: KeyModifiers::NONE });
    }
    assert_eq!(fixture.top(), 0, "a burst of notches waits for the next frame");
    fixture.draw();
    assert_eq!(wheel_calls(), before + 1, "the burst is applied once, by row_viewport::apply_wheel");
    assert_eq!(fixture.top(), 3 * crate::ui::scroll::WHEEL_STEP);
    assert_eq!(fixture.cursor(), (0, 0), "the wheel moves the view, not the cursor");
    fixture.mouse(MouseEventKind::ScrollUp, x, y);
    assert_eq!(fixture.top(), 3 - 1);
    for _ in 0..400 {
        fixture.app.sheet_wheel(true, false);
    }
    fixture.draw();
    assert_eq!(fixture.top(), 201 - rows, "scrolling stops with the last row on the bottom row");
    for _ in 0..400 {
        fixture.app.sheet_wheel(false, false);
    }
    fixture.draw();
    assert_eq!(fixture.top(), 0);
    // Sideways, through the same code.
    let wide: Vec<String> = (0..30).map(|column| format!("column {column}")).collect();
    let mut wide = SheetApp::new(&[("Wide.xlsx", text_xlsx(&[wide]))], "Wide.xlsx");
    let (x, y) = wide.cell_position(0, 0);
    let before = wheel_calls();
    wide.mouse(MouseEventKind::ScrollRight, x, y);
    assert_eq!(wide.app.structured.sheet.cursor().left, 1);
    wide.app.state.pointer.remember_cell(x, y);
    handle_mouse_event(&mut wide.app, crossterm::event::MouseEvent { kind: MouseEventKind::ScrollDown, column: x, row: y, modifiers: KeyModifiers::SHIFT });
    wide.draw();
    assert_eq!(wide.app.structured.sheet.cursor().left, 2, "Shift+wheel scrolls sideways");
    assert_eq!(wheel_calls(), before + 2);
    wide.mouse(MouseEventKind::ScrollLeft, x, y);
    assert_eq!(wide.app.structured.sheet.cursor().left, 1);
}

#[test]
fn a_huge_sheet_lays_out_only_the_cells_on_screen() {
    let mut fixture = SheetApp::sized(&[("Huge.xlsx", numbered_xlsx(100_000))], "Huge.xlsx", 20);
    let view = &fixture.app.structured.sheet.view;
    let on_screen = view.rows_visible * view.columns.len();
    assert!(on_screen > 0 && on_screen < 100, "{on_screen}");
    let before = crate::ui::sheet_view::CELLS_DRAWN.with(std::cell::Cell::get);
    fixture.draw();
    let drawn = crate::ui::sheet_view::CELLS_DRAWN.with(std::cell::Cell::get) - before;
    assert_eq!(drawn, on_screen, "one frame touches exactly the visible cells of a 100000-row sheet");
    fixture.keys("G");
    assert_eq!(fixture.cursor().0, 100_000);
    assert!(fixture.screen().contains(" 100001│") && fixture.screen().contains(" A100001 "), "{}", fixture.screen());
    let before = crate::ui::sheet_view::CELLS_DRAWN.with(std::cell::Cell::get);
    fixture.draw();
    assert_eq!(crate::ui::sheet_view::CELLS_DRAWN.with(std::cell::Cell::get) - before, fixture.app.structured.sheet.view.rows_visible * fixture.app.structured.sheet.view.columns.len());
}

#[test]
fn a_range_is_selected_by_v_or_a_drag_and_copied_as_tsv() {
    let mut fixture = SheetApp::new(&[("Book.xlsx", sample_xlsx())], "Book.xlsx");
    // `v`, move, `y`.
    fixture.keys("jvjll");
    assert_eq!(fixture.app.structured.sheet.cursor().range(), crate::sheet::CellRange::between((1, 0), (2, 2)));
    assert!(fixture.screen().contains("A2:C3"), "the bar names the range:\n{}", fixture.screen());
    fixture.keys("y");
    assert_eq!(fixture.clipboard(), "Apples\t3\t2024-03-05\nPears\t1234.5\t2024-03-06 13:45:30");
    fixture.key(KeyCode::Esc);
    assert!(fixture.app.structured.sheet.cursor().range().is_single());
    // A single cell copies as itself, by `y` and by Ctrl+C.
    fixture.keys("gg0");
    fixture.keys("y");
    assert_eq!(fixture.clipboard(), "Item");
    fixture.keys("l");
    fixture.key_with(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(fixture.clipboard(), "Qty");
    // Shift+arrows select without `v`; a plain arrow after drops the range.
    fixture.key_with(KeyCode::Down, KeyModifiers::SHIFT);
    fixture.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    assert_eq!(fixture.app.structured.sheet.cursor().range(), crate::sheet::CellRange::between((0, 1), (1, 2)));
    fixture.key(KeyCode::Down);
    assert!(fixture.app.structured.sheet.cursor().range().is_single());
    // A drag selects the rectangle, and releasing copies it.
    fixture.keys("gg");
    fixture.keys("0");
    let (x0, y0) = fixture.cell_position(1, 0);
    let (x1, y1) = fixture.cell_position(2, 1);
    fixture.mouse(MouseEventKind::Down(MouseButton::Left), x0, y0);
    assert_eq!(fixture.cursor(), (1, 0), "a click selects the cell under the pointer");
    fixture.mouse(MouseEventKind::Drag(MouseButton::Left), x1, y1);
    assert_eq!(fixture.app.structured.sheet.cursor().range(), crate::sheet::CellRange::between((1, 0), (2, 1)));
    fixture.mouse(MouseEventKind::Up(MouseButton::Left), x1, y1);
    assert_eq!(fixture.clipboard(), "Apples\t3\nPears\t1234.5");
}

#[test]
fn the_context_menu_copies_the_selected_cells() {
    let mut fixture = SheetApp::new(&[("Book.xlsx", sample_xlsx())], "Book.xlsx");
    let (x, y) = fixture.cell_position(2, 0);
    fixture.mouse(MouseEventKind::Down(MouseButton::Right), x, y);
    assert_eq!(fixture.menu_actions(), [ContextAction::CopyCells]);
    assert!(matches!(fixture.app.state.context_menu.as_ref().map(|menu| &menu.target), Some(ContextTarget::SheetCells { row: 2, column: 0 })));
    assert_eq!(fixture.cursor(), (2, 0), "the cell under the pointer is selected");
    let menu = fixture.app.state.context_menu.as_ref().unwrap().clone();
    let rect = fixture.app.state.regions.area_of(&Target::ContextItem(0)).unwrap_or_else(|| panic!("no menu item registered for {:?}", menu.area));
    fixture.mouse(MouseEventKind::Down(MouseButton::Left), rect.x + 1, rect.y);
    assert_eq!(fixture.clipboard(), "Pears");
}

#[test]
fn find_jumps_the_cursor_to_the_matching_cell() {
    let mut fixture = SheetApp::new(&[("Book.xlsx", sample_xlsx())], "Book.xlsx");
    fixture.keys("/");
    assert!(fixture.app.search.buffer_search.active);
    fixture.keys("pears");
    assert_eq!(fixture.cursor(), (2, 0), "matching ignores case");
    assert_eq!(fixture.app.search.buffer_search.matches.len(), 1);
    fixture.key(KeyCode::Esc);
    assert!(!fixture.app.search.buffer_search.active);
    fixture.key_with(KeyCode::Char('f'), KeyModifiers::CONTROL);
    fixture.keys("true");
    assert_eq!(fixture.cursor(), (1, 3), "booleans are found by what they show");
    fixture.key(KeyCode::Esc);
}

#[test]
fn spreadsheets_are_never_written_and_every_edit_is_refused() {
    let mut fixture = SheetApp::new(&[("Book.xlsx", sample_xlsx()), ("Data.xlsx", numbered_xlsx(3))], "Book.xlsx");
    let path = fixture.vault().join("Book.xlsx");
    let before = std::fs::read(&path).unwrap();
    assert!(fixture.app.is_read_only());
    fixture.app.enter_edit_mode();
    assert_eq!(fixture.app.editor.mode, Mode::Normal);
    assert_eq!(fixture.app.state.status_message.as_deref(), Some(SPREADSHEET_READ_ONLY));
    fixture.app.state.status_message = None;
    fixture.key(KeyCode::Char('e'));
    assert_eq!(fixture.app.editor.mode, Mode::Normal);
    assert!(fixture.screen().contains(SPREADSHEET_READ_ONLY), "the message is shown:\n{}", fixture.screen());
    fixture.app.state.status_message = None;
    assert!(!fixture.app.highlight_current_selection(crate::app::HighlightColor::Yellow, None));
    assert_eq!(fixture.app.state.status_message.as_deref(), Some(SPREADSHEET_READ_ONLY));
    assert!(!fixture.app.annotations_available());
    assert!(!fixture.app.persist_active_body("overwritten".to_string()));
    assert_eq!(crate::vault::save_note(&path, "overwritten").unwrap_err().to_string(), SPREADSHEET_READ_ONLY);
    assert!(crate::vault::save_note(&fixture.vault().join("Data.xlsx"), "x").is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before, "the workbook was never written");
    assert_eq!(std::fs::read(fixture.vault().join("Data.xlsx")).unwrap(), numbered_xlsx(3));
    // Letters that edit in a spreadsheet program do nothing here.
    for key in ['i', 'a', 'x', 'd', 'p'] {
        fixture.key(KeyCode::Char(key));
    }
    assert_eq!(fixture.app.editor.mode, Mode::Normal);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    // Word documents keep their own message.
    assert_eq!(VaultFileKind::Word.read_only_message(), crate::app::READ_ONLY_MESSAGE);
}

#[test]
fn the_menu_offers_a_spreadsheet_in_the_tree_nothing_that_moves_or_edits_it() {
    use ContextAction as A;
    let mut fixture = SheetApp::new(&[("Book.xlsx", sample_xlsx())], "Book.xlsx");
    let index = (0..fixture.app.vault.sidebar_items.len()).find(|index| fixture.app.sidebar_row_path(*index).is_some_and(|(path, _)| path.ends_with("Book.xlsx"))).unwrap();
    let rect = fixture.app.state.regions.area_of(&Target::SidebarItem(index)).unwrap();
    fixture.mouse(MouseEventKind::Down(MouseButton::Right), rect.x + 3, rect.y);
    assert!(matches!(fixture.app.state.context_menu.as_ref().map(|menu| &menu.target), Some(ContextTarget::SidebarNote { kind: VaultFileKind::Sheet, .. })));
    assert_eq!(fixture.menu_actions(), [A::Open, A::Rename, A::Duplicate, A::CopyPath, A::Reveal, A::Properties, A::Delete]);
}

#[test]
fn renaming_a_spreadsheet_keeps_its_own_extension() {
    let mut fixture = SheetApp::new(&[("Data.xlsx", numbered_xlsx(3))], "Data.xlsx");
    let index = (0..fixture.app.vault.sidebar_items.len()).find(|index| fixture.app.sidebar_row_path(*index).is_some_and(|(path, _)| path.ends_with("Data.xlsx"))).unwrap();
    fixture.app.vault.selected_sidebar_index = index;
    assert!(fixture.app.rename_note("Prices"));
    assert!(fixture.vault().join("Prices.xlsx").exists() && !fixture.vault().join("Data.xlsx").exists());
}

#[test]
fn a_file_that_cannot_be_read_shows_why_in_the_viewer() {
    let fixture = SheetApp::new(&[("Broken.xlsx", b"not really a workbook".to_vec()), ("Locked.xlsx", vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0, 0, 0])], "Broken.xlsx");
    let screen = fixture.screen();
    assert!(screen.contains("Could not open this spreadsheet") && screen.contains("Couldn't read this spreadsheet"), "{screen}");
    let mut locked = fixture;
    assert!(locked.app.select_note_by_path(&locked.vault().join("Locked.xlsx")));
    locked.settle();
    assert!(locked.screen().contains("password-protected"), "{}", locked.screen());
    // Moving off a broken file and back to a good one recovers.
    assert!(locked.app.select_note_by_path(&locked.vault().join("Note.md")));
    locked.draw();
    assert!(locked.screen().contains("Plain note."));
}

#[test]
fn a_changed_file_is_read_again_and_the_cursor_stays() {
    let mut fixture = SheetApp::new(&[("Data.xlsx", numbered_xlsx(5))], "Data.xlsx");
    fixture.keys("jjl");
    assert_eq!(fixture.cursor(), (2, 1));
    std::fs::write(fixture.vault().join("Data.xlsx"), numbered_xlsx_with(5, Some((2, "edited elsewhere")))).unwrap();
    fixture.app.reload_on_focus();
    fixture.settle();
    assert!(fixture.screen().contains("edited elsewhere"), "{}", fixture.screen());
    assert_eq!(fixture.cursor(), (2, 1));
}

#[test]
fn pane_focus_keys_still_work_from_a_spreadsheet() {
    let mut fixture = SheetApp::new(&[("Book.xlsx", sample_xlsx())], "Book.xlsx");
    fixture.key(KeyCode::Tab);
    assert_ne!(fixture.app.state.focus, Focus::Content, "Tab leaves the grid");
    fixture.key(KeyCode::BackTab);
    assert_eq!(fixture.app.state.focus, Focus::Content);
}

#[test]
fn an_empty_file_is_an_empty_sheet_and_the_keys_are_harmless() {
    let mut fixture = SheetApp::new(&[("Empty.xlsx", text_xlsx(&[]))], "Empty.xlsx");
    assert!(fixture.screen().contains("This sheet is empty"), "{}", fixture.screen());
    fixture.keys("jjlllG$0vy");
    fixture.key(KeyCode::PageDown);
    fixture.key(KeyCode::Esc);
    assert_eq!(fixture.cursor(), (0, 0));
    assert!(!fixture.app.sheet_copy(), "there is nothing to copy");
}

#[test]
fn an_unchanged_file_is_not_read_again() {
    let mut fixture = SheetApp::new(&[("Data.xlsx", numbered_xlsx(5))], "Data.xlsx");
    let generation = fixture.app.structured.sheet.generation;
    fixture.app.reload_on_focus();
    fixture.settle();
    assert_eq!(fixture.app.structured.sheet.generation, generation, "same fingerprint, no new read");
}
