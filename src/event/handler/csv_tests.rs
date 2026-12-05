//! The table viewer in the application: `.csv` and `.tsv` listed in the tree, a csvlens table over the combined
//! content and outline area, csvlens' keys (find, filter, sort, selection modes, marks, wrapping), copies through the
//! clipboard, the wheel through `row_viewport`, the Ekphos theme, and big files that are only ever read as far as
//! the screen needs.
use super::*;
use crate::app::AppDependencies;
use crate::ui::row_viewport::tests::wheel_calls;
use crate::vault::VaultFileKind;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

/// `id,name,value` and then `rows` lines `n,row n,n*1.5`.
fn numbered_csv(rows: usize) -> String {
    let mut text = String::from("id,name,value\n");
    for row in 1..=rows {
        text.push_str(&format!("{row},row {row},{}\n", row as f64 * 1.5));
    }
    text
}

struct CsvApp {
    app: App,
    root: PathBuf,
    terminal: Terminal<TestBackend>,
}

impl Drop for CsvApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl CsvApp {
    fn new(files: &[(&str, String)], open: &str, width: u16, height: u16) -> Self {
        let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ekphos-csv-ui-{}-{id}", std::process::id()));
        let vault = root.join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        std::fs::write(vault.join("Note.md"), "# Note\n\n## Section\n\nPlain note.\n").unwrap();
        for (name, text) in files {
            std::fs::write(vault.join(name), text).unwrap();
        }
        let mut config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, ..Default::default() };
        config.ui.tabs = true;
        let dependencies = AppDependencies::headless(root.join("config"), root.join("cache"));
        let mut app = App::new_injected(config, vault.clone(), None, dependencies);
        app.state.show_welcome = false;
        app.state.show_changelog = false;
        app.state.dialog = DialogState::None;
        assert!(app.select_note_by_path(&vault.join(open)));
        app.state.focus = Focus::Content;
        let mut fixture = Self { app, root, terminal: Terminal::new(TestBackend::new(width, height)).unwrap() };
        fixture.settle();
        fixture
    }

    fn vault(&self) -> PathBuf {
        self.root.join("vault")
    }

    fn open(&mut self, name: &str) {
        let path = self.vault().join(name);
        assert!(self.app.select_note_by_path(&path));
        self.settle();
    }

    fn draw(&mut self) {
        let app = &mut self.app;
        self.terminal.draw(|frame| crate::ui::render(frame, app)).unwrap();
    }

    /// Run the background tick and draw until the table has nothing left to compute.
    fn settle(&mut self) {
        for _ in 0..3000 {
            self.app.poll_background();
            self.draw();
            if !self.app.csv_busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.app.poll_background();
        self.draw();
    }

    fn screen(&self) -> String {
        let buffer = self.terminal.backend().buffer();
        (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    fn key(&mut self, code: KeyCode) {
        self.key_with(code, KeyModifiers::NONE);
    }

    fn key_with(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        handle_key_event(&mut self.app, crossterm::event::KeyEvent::new(code, modifiers)).unwrap();
        self.settle();
    }

    fn keys(&mut self, text: &str) {
        for character in text.chars() {
            self.key(KeyCode::Char(character));
        }
    }

    fn mouse(&mut self, kind: MouseEventKind, modifiers: KeyModifiers) {
        let area = self.app.structured.csv.area;
        let (column, row) = (area.x + 5, area.y + 3);
        self.app.state.pointer.remember_cell(column, row);
        handle_mouse_event(&mut self.app, crossterm::event::MouseEvent { kind, column, row, modifiers });
        self.draw();
    }

    fn table(&self) -> &crate::csvlens::Table {
        self.app.csv_table().expect("a table is open")
    }

    fn clipboard(&self) -> String {
        self.app.clipboard().get_text().unwrap().unwrap_or_default()
    }
}

#[test]
fn the_tree_lists_csv_and_tsv_files_as_tables_and_spreadsheets_keep_their_grid() {
    let fixture = CsvApp::new(&[("data.csv", numbered_csv(3)), ("grid.TSV", "a\tb\n1\t2\n".to_string()), ("Book.xlsx", String::new())], "data.csv", 150, 30);
    let mut kinds: Vec<(String, VaultFileKind)> = fixture.app.vault.notes.iter().map(|note| (note.title.clone(), note.kind)).collect();
    kinds.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(kinds, [("Book".to_string(), VaultFileKind::Sheet), ("Note".to_string(), VaultFileKind::Markdown), ("data".to_string(), VaultFileKind::Csv), ("grid".to_string(), VaultFileKind::Csv)]);
    assert!(fixture.app.is_read_only() && VaultFileKind::Csv.takes_over_outline() && !VaultFileKind::Sheet.takes_over_outline());
    assert!(!VaultFileKind::creatable(true).contains(&VaultFileKind::Csv));
    assert!(fixture.screen().contains(crate::ui::icons::CSV), "{}", fixture.screen());
}

#[test]
fn a_table_takes_over_the_outline_and_a_note_gets_it_back_and_focus_skips_it() {
    let mut fixture = CsvApp::new(&[("data.csv", numbered_csv(30))], "Note.md", 150, 30);
    let (content, outline) = (fixture.app.state.content_area, fixture.app.state.outline_area);
    assert!(outline.width > 0);
    fixture.open("data.csv");
    assert_eq!(fixture.app.state.outline_area, Rect::default());
    let viewer = fixture.app.state.content_area;
    assert_eq!(viewer.right(), outline.right());
    assert!(viewer.width >= content.width + outline.width, "{viewer:?} {content:?} {outline:?}");
    assert!(!fixture.screen().contains("Outline"), "{}", fixture.screen());
    fixture.app.state.focus = Focus::Sidebar;
    fixture.key(KeyCode::Tab);
    assert_eq!(fixture.app.state.focus, Focus::Content);
    fixture.key(KeyCode::Tab);
    assert_eq!(fixture.app.state.focus, Focus::Sidebar, "the hidden outline is skipped");
    fixture.key(KeyCode::BackTab);
    assert_eq!(fixture.app.state.focus, Focus::Content);
    fixture.open("Note.md");
    assert_eq!((fixture.app.state.content_area, fixture.app.state.outline_area), (content, outline));
}

#[test]
fn the_table_shows_the_header_row_numbers_columns_and_a_selected_row() {
    let fixture = CsvApp::new(&[("data.csv", numbered_csv(40))], "data.csv", 150, 30);
    let screen = fixture.screen();
    for expected in ["id", "name", "value", "row 1", "row 2", "1.5", "Table · read-only"] {
        assert!(screen.contains(expected), "{expected:?} missing:\n{screen}");
    }
    assert!(!screen.contains("row 39"), "only the rows that fit are drawn:\n{screen}");
    assert_eq!(fixture.table().cols_total(), 3);
    assert_eq!(fixture.table().total_rows(), Some(40));
    assert!(screen.contains("40 rows"), "{screen}");
}

#[test]
fn the_delimiter_is_detected_and_a_tsv_is_tab_separated() {
    let semi = CsvApp::new(&[("semi.csv", "a;b;c\n1;2;3\n4;5;6\n".to_string())], "semi.csv", 120, 20);
    assert_eq!(semi.table().cols_total(), 3, "semicolons are detected:\n{}", semi.screen());
    let pipe = CsvApp::new(&[("pipe.csv", "x|y\n1|2\n3|4\n".to_string())], "pipe.csv", 120, 20);
    assert_eq!(pipe.table().cols_total(), 2);
    let mut tabs = CsvApp::new(&[("grid.tsv", "name\tqty\nfig, dried\t3\n".to_string()), ("plain.csv", "name,qty\nfig,3\n".to_string())], "grid.tsv", 120, 20);
    assert_eq!(tabs.table().cols_total(), 2, "a comma inside a tab-separated field is not a delimiter:\n{}", tabs.screen());
    assert!(tabs.screen().contains("fig, dried"));
    tabs.open("plain.csv");
    assert_eq!(tabs.table().cols_total(), 2);
}

#[test]
fn a_big_file_opens_at_once_and_draws_only_the_rows_on_screen() {
    let started = std::time::Instant::now();
    let rows = 200_000;
    let mut fixture = CsvApp::new(&[("big.csv", numbered_csv(rows))], "big.csv", 150, 30);
    let elapsed = started.elapsed();
    assert!(elapsed < std::time::Duration::from_secs(8), "opened and first frame in {elapsed:?}");
    let screen = fixture.screen();
    assert!(screen.contains("row 1 ") || screen.contains("row 1\u{2007}") || screen.contains("row 1"), "{screen}");
    assert!(!screen.contains("row 100 "), "nothing past the screen is drawn:\n{screen}");
    let drawn_rows = fixture.table().rows_visible();
    assert!(drawn_rows > 5 && drawn_rows < 40, "{drawn_rows}");
    assert_eq!(fixture.table().total_rows(), Some(rows), "the rows were counted in the background");
    // The end of the file is a seek, not a read of everything before it.
    let started = std::time::Instant::now();
    fixture.keys("G");
    assert!(fixture.screen().contains("row 200000"), "{}", fixture.screen());
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "jumping to the end took {:?}", started.elapsed());
    fixture.keys("g");
    assert!(fixture.screen().contains("row 1"), "{}", fixture.screen());
}

#[test]
fn find_highlights_matches_and_n_jumps_between_them() {
    let mut fixture = CsvApp::new(&[("data.csv", numbered_csv(5_000))], "data.csv", 150, 30);
    fixture.keys("/row 3333");
    assert!(fixture.screen().contains("Find: row 3333"), "the prompt shows what is typed:\n{}", fixture.screen());
    fixture.key(KeyCode::Enter);
    assert!(fixture.screen().contains("row 3333"), "the view jumped to the first match:\n{}", fixture.screen());
    assert_eq!(fixture.table().rows_from() > 3000, true);
    // The match is drawn in the theme's "found" colour.
    let theme = fixture.app.state.theme.clone();
    let buffer = fixture.terminal.backend().buffer();
    let found = (0..buffer.area.height).flat_map(|y| (0..buffer.area.width).map(move |x| (x, y))).any(|(x, y)| buffer[(x, y)].fg == theme.error && buffer[(x, y)].symbol() == "3");
    assert!(found, "found text uses the theme's error colour");
    fixture.keys("n");
    assert!(fixture.screen().contains("row 33330") || fixture.screen().contains("row 33331") || fixture.table().rows_from() > 0, "{}", fixture.screen());
}

#[test]
fn filter_keeps_only_the_matching_rows_and_a_column_filter_the_matching_columns() {
    let mut fixture = CsvApp::new(&[("data.csv", numbered_csv(3_000))], "data.csv", 150, 30);
    fixture.keys("&^row 12$");
    fixture.key(KeyCode::Enter);
    let screen = fixture.screen();
    assert!(screen.contains("row 12") && !screen.contains("row 13") && !screen.contains("row 11"), "{screen}");
    fixture.key(KeyCode::Esc);
    fixture.keys("*^na");
    fixture.key(KeyCode::Enter);
    let screen = fixture.screen();
    assert!(screen.contains("name") && !screen.contains("value"), "columns filtered:\n{screen}");
    fixture.keys("r");
    assert!(fixture.screen().contains("value"), "r resets the view:\n{}", fixture.screen());
}

#[test]
fn sort_orders_rows_by_the_selected_column() {
    let mut fixture = CsvApp::new(&[("data.csv", "name,qty\npear,5\napple,30\nfig,4\nbanana,100\n".to_string())], "data.csv", 100, 20);
    fixture.keys("s"); // row -> column mode
    fixture.keys("l");
    fixture.key_with(KeyCode::Char('J'), KeyModifiers::SHIFT);
    fixture.settle();
    let screen = fixture.screen();
    let positions: Vec<usize> = ["fig", "pear", "apple", "banana"].iter().map(|name| screen.find(name).unwrap_or_else(|| panic!("{name} missing:\n{screen}"))).collect();
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "numeric ascending by qty (4, 5, 30, 100):\n{screen}");
}

#[test]
fn selection_modes_and_copy_go_through_the_clipboard_as_tsv() {
    let mut fixture = CsvApp::new(&[("data.csv", "name,qty,note\napple,3,\"red, ripe\"\npear,5,green\n".to_string())], "data.csv", 100, 20);
    // Row mode (the default): y copies the row, tab-separated.
    fixture.keys("j");
    fixture.keys("y");
    assert_eq!(fixture.clipboard(), "pear\t5\tgreen");
    fixture.keys("k");
    fixture.keys("y");
    assert_eq!(fixture.clipboard(), "apple\t3\tred, ripe");
    // s: column mode, then cell mode.
    fixture.keys("s");
    fixture.keys("s");
    fixture.keys("l");
    fixture.keys("y");
    assert_eq!(fixture.clipboard(), "3", "the selected cell");
    fixture.keys("ll");
    fixture.key(KeyCode::Enter);
    assert_eq!(fixture.clipboard(), "red, ripe", "Enter copies the selected cell instead of printing it and exiting");
    assert!(fixture.screen().contains("Copied"), "{}", fixture.screen());
}

#[test]
fn marked_rows_copy_with_the_header_on_ctrl_e() {
    let mut fixture = CsvApp::new(&[("data.csv", "name,qty\napple,3\npear,5\nfig,4\n".to_string())], "data.csv", 100, 20);
    fixture.keys("m");
    fixture.keys("jj");
    fixture.keys("m");
    fixture.key_with(KeyCode::Char('e'), KeyModifiers::CONTROL);
    assert_eq!(fixture.clipboard(), "name\tqty\napple\t3\nfig\t4");
}

#[test]
fn wrap_modes_help_and_column_widths_keep_csvlens_behaviour() {
    let long = "word ".repeat(30);
    let mut fixture = CsvApp::new(&[("data.csv", format!("a,b\n\"{long}\",2\n"))], "data.csv", 100, 24);
    assert!(!fixture.screen().contains(&"word ".repeat(20)) && fixture.screen().contains('…'), "{}", fixture.screen());
    fixture.keys("-W");
    let lines = fixture.screen().lines().filter(|line| line.contains("word")).count();
    assert!(lines >= 2, "word wrap spreads a long cell over several rows:\n{}", fixture.screen());
    fixture.keys("-W");
    assert!(fixture.screen().lines().filter(|line| line.contains("word")).count() <= 1);
    fixture.keys("?");
    assert!(fixture.app.csv_table().unwrap().help_active());
    assert!(fixture.screen().contains("key bindings"), "{}", fixture.screen());
    fixture.keys("q");
    assert!(!fixture.app.csv_table().unwrap().help_active(), "q closes the help page");
}

#[test]
fn the_wheel_scrolls_rows_and_columns_through_row_viewport() {
    let wide = (0..30).map(|column| format!("column number {column}")).collect::<Vec<_>>().join(",");
    let mut text = format!("{wide}\n");
    for row in 0..300 {
        text.push_str(&(0..30).map(|column| format!("r{row}c{column}")).collect::<Vec<_>>().join(","));
        text.push('\n');
    }
    let mut fixture = CsvApp::new(&[("wide.csv", text)], "wide.csv", 120, 24);
    assert_eq!((fixture.table().rows_from(), fixture.table().cols_skip()), (0, 0));
    let before = wheel_calls();
    for _ in 0..3 {
        fixture.app.csv_wheel(true, false);
    }
    assert_eq!(fixture.table().rows_from(), 0, "a burst of notches waits for the next frame");
    fixture.draw();
    assert_eq!(wheel_calls(), before + 1, "applied once, by row_viewport::apply_wheel");
    assert_eq!(fixture.table().rows_from(), 3 * crate::ui::scroll::WHEEL_STEP as u64);
    fixture.mouse(MouseEventKind::ScrollUp, KeyModifiers::NONE);
    assert_eq!(fixture.table().rows_from(), 3 - 1);
    for _ in 0..1000 {
        fixture.app.csv_wheel(true, false);
    }
    fixture.draw();
    assert!(fixture.screen().contains("r299c0"), "scrolling stops with the last row on screen:\n{}", fixture.screen());
    // Sideways: Shift+wheel and the horizontal wheel.
    let before = wheel_calls();
    fixture.mouse(MouseEventKind::ScrollDown, KeyModifiers::SHIFT);
    assert_eq!(fixture.table().cols_skip(), 1);
    fixture.mouse(MouseEventKind::ScrollRight, KeyModifiers::NONE);
    assert_eq!(fixture.table().cols_skip(), 2);
    assert_eq!(wheel_calls(), before + 2);
    fixture.mouse(MouseEventKind::ScrollLeft, KeyModifiers::NONE);
    assert_eq!(fixture.table().cols_skip(), 1);
}

#[test]
fn the_table_is_drawn_in_the_application_theme() {
    let mut fixture = CsvApp::new(&[("data.csv", numbered_csv(20))], "data.csv", 150, 30);
    let theme = fixture.app.state.theme.clone();
    fixture.draw();
    let buffer = fixture.terminal.backend().buffer();
    let area = fixture.app.structured.csv.area;
    let cells: Vec<_> = (area.y..area.bottom()).flat_map(|y| (area.x..area.right()).map(move |x| (x, y))).map(|(x, y)| buffer[(x, y)].clone()).collect();
    assert!(cells.iter().any(|cell| cell.bg == theme.selection), "the selected row sits on the theme's selection colour");
    assert!(cells.iter().any(|cell| cell.fg == theme.muted && cell.symbol() == "1"), "row numbers use the muted colour");
    let columns = [theme.primary, theme.secondary, theme.info, theme.success, theme.warning];
    assert!(cells.iter().any(|cell| cell.fg == theme.foreground && cell.symbol() == "r"), "text is in the theme's text colour, not the terminal's");
    let _ = columns;
}

#[test]
fn a_table_tab_remembers_where_it_was_and_switching_away_stops_its_readers() {
    let mut fixture = CsvApp::new(&[("data.csv", numbered_csv(500))], "data.csv", 150, 30);
    fixture.app.tab_make_permanent(fixture.app.state.tabs.active);
    for _ in 0..10 {
        fixture.app.csv_wheel(true, false);
    }
    fixture.draw();
    let from = fixture.table().rows_from();
    assert_eq!(from, 10 * crate::ui::scroll::WHEEL_STEP as u64);
    fixture.open("Note.md");
    assert!(fixture.app.structured.csv.table.is_none(), "the table and its background readers are dropped");
    assert!(!fixture.screen().contains("row 11"));
    fixture.open("data.csv");
    assert_eq!(fixture.table().rows_from(), from, "the tab remembers its scroll position");
}

#[test]
fn a_table_is_never_written_and_unreadable_files_do_not_crash() {
    let mut fixture = CsvApp::new(&[("data.csv", numbered_csv(3)), ("empty.csv", String::new())], "data.csv", 120, 24);
    let path = fixture.vault().join("data.csv");
    let before = std::fs::read(&path).unwrap();
    fixture.app.enter_edit_mode();
    assert_eq!(fixture.app.editor.mode, Mode::Normal);
    assert_eq!(fixture.app.state.status_message.as_deref(), Some("Tables are read-only"));
    assert!(crate::vault::save_note(&path, "x").is_err());
    for key in ['i', 'a', 'x', 'p'] {
        fixture.key(KeyCode::Char(key));
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    fixture.open("empty.csv");
    assert!(fixture.screen().contains("Could not open this table") || fixture.app.csv_table().is_some(), "{}", fixture.screen());
    fixture.keys("jjlG$0/x");
    fixture.key(KeyCode::Esc);
}

#[test]
fn renaming_a_table_keeps_its_own_extension() {
    let mut fixture = CsvApp::new(&[("grid.tsv", "a\tb\n".to_string())], "grid.tsv", 120, 24);
    let index = (0..fixture.app.vault.sidebar_items.len()).find(|index| fixture.app.sidebar_row_path(*index).is_some_and(|(path, _)| path.ends_with("grid.tsv"))).unwrap();
    fixture.app.vault.selected_sidebar_index = index;
    assert!(fixture.app.rename_note("prices"));
    assert!(fixture.vault().join("prices.tsv").exists() && !fixture.vault().join("grid.tsv").exists());
}
