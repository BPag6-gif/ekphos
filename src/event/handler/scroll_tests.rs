//! Row-granular wheel scrolling of the rendered note: viewport position, clamping, hit-testing, keyboard follow.
use super::*;
use crate::app::AppDependencies;
use ratatui::backend::TestBackend;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

struct ScrollApp {
    app: App,
    root: PathBuf,
    terminal: Terminal<TestBackend>,
}

impl ScrollApp {
    fn new(content: &str, height: u16) -> Self {
        let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ekphos-scroll-{}-{id}", std::process::id()));
        let vault = root.join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        let note = vault.join("Scroll.md");
        std::fs::write(&note, content).unwrap();
        let config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, ..Default::default() };
        let mut app = App::new_injected(config, vault, None, AppDependencies::headless(root.join("config"), root.join("cache")));
        app.state.show_welcome = false;
        app.state.show_changelog = false;
        app.state.dialog = DialogState::None;
        assert!(app.select_note_by_path(&note));
        app.state.focus = Focus::Content;
        let mut fixture = Self { app, root, terminal: Terminal::new(TestBackend::new(110, height)).unwrap() };
        fixture.draw();
        fixture
    }

    fn draw(&mut self) {
        self.terminal.draw(|frame| crate::ui::render(frame, &mut self.app)).unwrap();
    }

    /// Text of each content row (indicator and scrollbar columns left out).
    fn rows(&self) -> Vec<String> {
        let area = self.app.state.content_area;
        let buffer = self.terminal.backend().buffer();
        (area.y..area.bottom()).map(|y| (area.x + 2..area.right().saturating_sub(2)).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>().replace(" Open ↗", "").trim_end().to_string()).collect()
    }

    fn wheel(&mut self, down: bool, times: usize) {
        let area = self.app.state.content_area;
        let kind = if down { MouseEventKind::ScrollDown } else { MouseEventKind::ScrollUp };
        for _ in 0..times {
            handle_mouse_event(&mut self.app, crossterm::event::MouseEvent { kind, column: area.x + 3, row: area.y + 1, modifiers: KeyModifiers::NONE });
        }
        self.draw();
    }

    fn press(&mut self, character: char) {
        handle_key_event(&mut self.app, crossterm::event::KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE)).unwrap();
        self.draw();
    }
}

impl Drop for ScrollApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn tall_paragraph(words: usize) -> String {
    (0..words).map(|i| format!("w{i:03}")).collect::<Vec<_>>().join(" ")
}

fn tall_note() -> String {
    let mut note = format!("{} [docs](https://example.test)\n\nSecond paragraph\n\nThird paragraph\n\n", tall_paragraph(120));
    note.push_str(&(0..40).map(|i| format!("Line {i}\n\n")).collect::<String>());
    note.push_str("THE END\n");
    note
}

#[test]
fn wheel_moves_a_tall_first_paragraph_one_row_per_notch() {
    let mut fixture = ScrollApp::new(&tall_note(), 12);
    let before = fixture.rows();
    assert!(before[0].starts_with("w000"), "{before:?}");
    assert!(before[before.len() - 1].starts_with("w"), "first paragraph must fill the viewport: {before:?}");
    for notches in 1..=4usize {
        fixture.wheel(true, 1);
        let after = fixture.rows();
        assert_eq!(fixture.app.state.content_top_clip as usize, notches);
        let shown = before.len() - notches;
        assert_eq!(after[..shown], before[notches..], "after {notches} notches the paragraph must be shifted, not jumped");
    }
    assert_eq!(fixture.app.document.content_scroll_offset, 1, "still inside the first item");
}

#[test]
fn wheel_clamps_row_exactly_at_the_end_and_returns_to_row_zero() {
    let mut fixture = ScrollApp::new(&tall_note(), 12);
    let top = fixture.rows();
    fixture.wheel(true, 3000);
    let end = fixture.rows();
    assert_eq!(end.last().unwrap(), "THE END", "last document row must sit at the bottom: {end:?}");
    fixture.wheel(true, 5);
    assert_eq!(fixture.rows(), end, "scrolling further must not move");
    fixture.wheel(false, 1);
    let one_up = fixture.rows();
    assert_eq!(one_up[1..], end[..end.len() - 1], "one notch up moves exactly one row");
    fixture.wheel(false, 3000);
    assert_eq!(fixture.rows(), top);
    assert_eq!(fixture.app.state.content_top_clip, 0);
}

#[test]
fn clicks_on_a_clipped_top_item_hit_that_item_and_its_links() {
    let mut fixture = ScrollApp::new(&tall_note(), 16);
    fixture.wheel(true, 3);
    let (item, rect) = fixture.app.state.content_item_rects[0];
    let clip = fixture.app.state.content_top_clip;
    assert_eq!((item, clip), (0, 3));
    assert_ne!(fixture.app.document.content_cursor, 0, "the wheel pulls the cursor to the first fully visible item");
    handle_mouse_event(&mut fixture.app, crossterm::event::MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: rect.x + 4, row: rect.y + 1, modifiers: KeyModifiers::NONE });
    assert_eq!(fixture.app.document.content_cursor, 0);
    // The link sits on the paragraph's last row; map a click on it through the clipped item.
    let rows = fixture.rows();
    let row = rows.iter().position(|text| text.contains("docs")).expect("link row visible") as u16;
    let column = rows[row as usize].find("docs").unwrap() as u16 + fixture.app.state.content_area.x + 2;
    let y = fixture.app.state.content_area.y + row;
    let rendered = crate::ui::content_item_click_col(&fixture.app, 0, rect, column, y + clip).expect("click maps to a column");
    assert_eq!(fixture.app.find_clicked_link_at_col(0, rendered).as_deref(), Some("https://example.test"));
    // The same click without the clip correction lands three rows too low and misses the link.
    let missed = crate::ui::content_item_click_col(&fixture.app, 0, rect, column, y).and_then(|col| fixture.app.find_clicked_link_at_col(0, col));
    assert_eq!(missed, None);
}

#[test]
fn keyboard_navigation_keeps_the_cursor_item_fully_visible() {
    let mut note = String::new();
    for i in 0..30 {
        note.push_str(&format!("{}\n\n", tall_paragraph(if i % 3 == 0 { 40 } else { 3 })));
    }
    let heights: Vec<(usize, u16)> = {
        let mut tall = ScrollApp::new(&note, 120);
        tall.draw();
        tall.app.state.content_item_rects.clone().into_iter().map(|(index, rect)| (index, rect.height)).collect()
    };
    let mut fixture = ScrollApp::new(&note, 16);
    let check = |fixture: &ScrollApp| {
        let cursor = fixture.app.document.content_cursor;
        let (position, (_, rect)) = fixture.app.state.content_item_rects.iter().enumerate().find(|(_, (index, _))| *index == cursor).expect("cursor item rendered");
        let full = heights.iter().find(|(index, _)| *index == cursor).unwrap().1;
        assert_eq!(rect.height, full, "cursor item {cursor} clipped at the bottom");
        assert!(position != 0 || fixture.app.state.content_top_clip == 0, "cursor item {cursor} clipped at the top");
    };
    for _ in 0..25 {
        fixture.press('j');
        check(&fixture);
    }
    fixture.wheel(false, 7);
    for _ in 0..12 {
        fixture.press('k');
        check(&fixture);
    }
    fixture.wheel(true, 9);
    for _ in 0..6 {
        fixture.press('j');
        check(&fixture);
    }
}

#[test]
fn a_partly_scrolled_off_math_block_shifts_up_one_row_per_notch() {
    let note = "$$\n\\frac{a}{b} + \\frac{c}{d} + \\sqrt{x}\n$$\n\nafter\n\n".to_string() + &(0..30).map(|i| format!("Line {i}\n\n")).collect::<String>();
    let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("ekphos-scroll-math-{}-{id}", std::process::id()));
    let vault = root.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    let path = vault.join("Math.md");
    std::fs::write(&path, &note).unwrap();
    let config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, ..Default::default() };
    let mut app = App::new_injected(config, vault, None, AppDependencies::headless(root.join("config"), root.join("cache")));
    app.state.show_welcome = false;
    app.state.show_changelog = false;
    app.state.dialog = DialogState::None;
    assert!(app.select_note_by_path(&path));
    app.images.picker = Some(ratatui_image::picker::Picker::halfblocks());
    app.state.focus = Focus::Content;
    let mut fixture = ScrollApp { app, root, terminal: Terminal::new(TestBackend::new(110, 16)).unwrap() };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        fixture.draw();
        if !fixture.app.image_has_background_work() || std::time::Instant::now() > deadline {
            break;
        }
        fixture.app.poll_pending_images();
        std::thread::yield_now();
    }
    fixture.draw();
    // Halfblocks terminals draw math as Unicode text; its rows must slide up one per notch.
    let painted = |fixture: &ScrollApp| {
        let area = fixture.app.state.content_area;
        let buffer = fixture.terminal.backend().buffer();
        (area.y..area.bottom()).map(|y| (area.x + 2..area.right() - 2).map(|x| buffer[(x, y)].symbol()).collect::<String>().trim_end().to_string()).collect::<Vec<_>>()
    };
    let before = painted(&fixture);
    assert!(before.iter().any(|row| row.contains('√')), "math not painted: {before:?}");
    let first_painted = before.iter().position(|row| !row.trim().is_empty()).unwrap();
    fixture.wheel(true, 1);
    assert_eq!(fixture.app.state.content_top_clip, 1);
    let after = painted(&fixture);
    assert_eq!(after[..before.len() - 1], before[1..], "the math must shift up with the block, not vanish or stay: {before:?} vs {after:?} (first painted row {first_painted})");
}
