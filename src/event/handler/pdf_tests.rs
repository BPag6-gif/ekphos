//! The PDF viewer in the application: listed in the tree, taking over the content and outline panes, paged by
//! keys, menu and wheel, searched, and closed (graphics dropped) when another document is shown. The PDFs are built
//! here by hand (a few objects and an xref table), so the tests need no fixture files.
use super::*;
use crate::app::AppDependencies;
use crate::vault::VaultFileKind;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use ratatui_image::picker::Picker;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

/// A PDF with one page per entry of `pages`, each showing its text large (so the page rasterises with ink).
fn pdf_bytes(pages: &[&str]) -> Vec<u8> {
    let mut objects: Vec<String> = vec![String::new(); 3 + pages.len() * 2];
    objects[0] = "<< /Type /Catalog /Pages 2 0 R >>".to_string();
    let kids: Vec<String> = (0..pages.len()).map(|index| format!("{} 0 R", 4 + index * 2)).collect();
    objects[1] = format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), pages.len());
    objects[2] = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string();
    for (index, text) in pages.iter().enumerate() {
        let content = format!("BT /F1 40 Tf 40 400 Td ({text}) Tj ET");
        objects[3 + index * 2] = format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>", 5 + index * 2);
        objects[4 + index * 2] = format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    out
}

struct PdfApp {
    app: App,
    root: PathBuf,
    terminal: Terminal<TestBackend>,
}

impl Drop for PdfApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[cfg_attr(not(feature = "pdf"), allow(dead_code))]
impl PdfApp {
    fn new(files: &[(&str, Vec<u8>)], open: &str, width: u16, height: u16) -> Self {
        let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ekphos-pdf-ui-{}-{id}", std::process::id()));
        let vault = root.join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        std::fs::write(vault.join("Note.md"), "# Note\n\n## Section\n\nPlain note.\n").unwrap();
        for (name, bytes) in files {
            std::fs::write(vault.join(name), bytes).unwrap();
        }
        let mut config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, ..Default::default() };
        config.ui.tabs = true;
        let dependencies = AppDependencies::headless(root.join("config"), root.join("cache"));
        let mut app = App::new_injected(config, vault.clone(), None, dependencies);
        app.state.show_welcome = false;
        app.state.show_changelog = false;
        app.state.dialog = DialogState::None;
        app.images.picker = Some(Picker::halfblocks());
        assert!(app.select_note_by_path(&vault.join(open)));
        app.state.focus = Focus::Content;
        let mut fixture = Self { app, root, terminal: Terminal::new(TestBackend::new(width, height)).unwrap() };
        fixture.draw();
        fixture
    }

    fn vault(&self) -> PathBuf {
        self.root.join("vault")
    }

    fn open(&mut self, name: &str) {
        let path = self.vault().join(name);
        assert!(self.app.select_note_by_path(&path));
        self.draw();
    }

    fn draw(&mut self) {
        let app = &mut self.app;
        self.terminal.draw(|frame| crate::ui::render(frame, app)).unwrap();
    }

    /// Draw until `done` holds (the renderer is a thread).
    fn wait(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        for _ in 0..1500 {
            self.app.poll_background();
            self.draw();
            if done(&self.app) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("timed out waiting for {what}:\n{}", self.screen());
    }

    fn screen(&self) -> String {
        let buffer = self.terminal.backend().buffer();
        (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    /// Page images drawn: halfblock cells in the content pane.
    fn image_cells(&self) -> usize {
        let buffer = self.terminal.backend().buffer();
        let area = self.app.state.content_area;
        (area.y..area.bottom()).flat_map(|y| (area.x..area.right()).map(move |x| (x, y))).filter(|&(x, y)| matches!(buffer[(x, y)].symbol(), "▀" | "▄")).count()
    }

    fn key(&mut self, code: KeyCode) {
        handle_key_event(&mut self.app, crossterm::event::KeyEvent::new(code, KeyModifiers::NONE)).unwrap();
        self.draw();
    }

    fn keys(&mut self, text: &str) {
        for character in text.chars() {
            self.key(KeyCode::Char(character));
        }
    }

    fn mouse(&mut self, kind: MouseEventKind, column: u16, row: u16) {
        self.app.state.pointer.remember_cell(column, row);
        handle_mouse_event(&mut self.app, crossterm::event::MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
        self.draw();
    }

    fn page(&self) -> usize {
        self.app.pdf_view().expect("a PDF is open").page
    }

    fn go_rows(&self) -> Vec<(String, bool)> {
        self.app.menu_rows_at(3, &[]).into_iter().map(|row| (row.row.label, row.row.enabled)).collect()
    }
}

const DOC: [&str; 4] = ["Alpha page about dogs", "Beta page about cats", "Gamma page about birds", "Delta page about cats"];

#[test]
fn the_tree_lists_pdfs_with_a_pdf_icon_and_they_are_read_only() {
    let fixture = PdfApp::new(&[("Paper.pdf", pdf_bytes(&DOC)), ("Upper.PDF", pdf_bytes(&DOC))], "Paper.pdf", 150, 40);
    let mut titles: Vec<String> = fixture.app.vault.notes.iter().map(|note| note.title.clone()).collect();
    titles.sort();
    assert_eq!(titles, ["Note", "Paper", "Upper"]);
    assert_eq!(fixture.app.active_document_kind(), Some(VaultFileKind::Pdf));
    assert!(fixture.app.is_read_only() && !VaultFileKind::Pdf.is_markdown() && !VaultFileKind::Pdf.renders_as_markdown());
    assert!(!VaultFileKind::creatable(true).contains(&VaultFileKind::Pdf), "the create dialog never offers PDFs");
    assert!(fixture.screen().contains(crate::ui::icons::PDF), "the PDF icon is drawn in the tree:\n{}", fixture.screen());
    assert_eq!(fixture.app.current_body(), Some(""));
}

#[test]
fn a_pdf_takes_over_the_outline_and_markdown_gets_it_back() {
    let mut fixture = PdfApp::new(&[("Paper.pdf", pdf_bytes(&DOC))], "Note.md", 150, 40);
    let (content, outline) = (fixture.app.state.content_area, fixture.app.state.outline_area);
    assert!(outline.width > 0, "a note has an outline pane");
    assert!(fixture.screen().contains("Outline"));
    fixture.open("Paper.pdf");
    assert_eq!(fixture.app.state.outline_area, Rect::default(), "the PDF's outline pane is gone");
    let viewer = fixture.app.state.content_area;
    assert_eq!(viewer.right(), outline.right(), "the viewer reaches the outline's right edge");
    assert!(viewer.x <= content.x && viewer.width >= content.width + outline.width, "the viewer spans content and outline: {viewer:?} vs {content:?} + {outline:?}");
    assert!(!fixture.screen().contains("Outline"), "{}", fixture.screen());
    fixture.open("Note.md");
    assert_eq!((fixture.app.state.content_area, fixture.app.state.outline_area), (content, outline), "the outline comes back exactly as it was");
    assert!(fixture.screen().contains("Outline"));
}

#[test]
fn focus_cycling_skips_the_hidden_outline() {
    let mut fixture = PdfApp::new(&[("Paper.pdf", pdf_bytes(&DOC))], "Paper.pdf", 150, 40);
    fixture.app.state.focus = Focus::Sidebar;
    fixture.key(KeyCode::Tab);
    assert_eq!(fixture.app.state.focus, Focus::Content);
    fixture.key(KeyCode::Tab);
    assert_eq!(fixture.app.state.focus, Focus::Sidebar, "forward from the viewer wraps to the sidebar");
    fixture.key(KeyCode::BackTab);
    assert_eq!(fixture.app.state.focus, Focus::Content, "backward from the sidebar lands on the viewer");
    // The outline had focus on a note; opening the PDF moves focus off the hidden pane.
    fixture.open("Note.md");
    fixture.app.state.focus = Focus::Outline;
    fixture.open("Paper.pdf");
    assert_eq!(fixture.app.state.focus, Focus::Content);
    fixture.open("Note.md");
    fixture.app.state.focus = Focus::Content;
    fixture.key(KeyCode::Tab);
    assert_eq!(fixture.app.state.focus, Focus::Outline, "a note still cycles through its outline");
}

#[cfg(feature = "pdf")]
mod engine {
    use super::*;
    use crate::ui::row_viewport::tests::wheel_calls;

    fn opened(fixture: &mut PdfApp) {
        fixture.wait("the PDF to open", |app| app.pdf_view().is_some_and(|view| view.pages > 0 && !view.images.is_empty()));
    }

    #[test]
    fn a_pdf_opens_and_its_page_is_drawn_as_an_image_with_page_x_of_y() {
        let mut fixture = PdfApp::new(&[("Paper.pdf", pdf_bytes(&DOC))], "Paper.pdf", 150, 40);
        opened(&mut fixture);
        assert_eq!(fixture.app.pdf_view().unwrap().pages, 4);
        assert!(fixture.image_cells() > 50, "the page is rendered into the pane:\n{}", fixture.screen());
        let screen = fixture.screen();
        assert!(screen.contains("Paper.pdf") && screen.contains("page 1/4") || screen.contains("pages 1-2/4"), "the status bar names the page:\n{screen}");
        assert!(screen.contains("PDF · read-only"), "{screen}");
    }

    #[test]
    fn page_keys_turn_pages_and_a_number_with_enter_jumps() {
        let mut fixture = PdfApp::new(&[("Paper.pdf", pdf_bytes(&DOC))], "Paper.pdf", 100, 40);
        opened(&mut fixture);
        assert_eq!(fixture.app.pdf_view().unwrap().spread, 1, "a narrow pane shows one page");
        fixture.keys("l");
        assert_eq!(fixture.page(), 1);
        fixture.key(KeyCode::Right);
        assert_eq!(fixture.page(), 2);
        fixture.key(KeyCode::PageDown);
        assert_eq!(fixture.page(), 3);
        fixture.keys("h");
        assert_eq!(fixture.page(), 2);
        fixture.key(KeyCode::PageUp);
        assert_eq!(fixture.page(), 1);
        fixture.keys("G");
        assert_eq!(fixture.page(), 3);
        fixture.keys("g");
        assert_eq!(fixture.page(), 0);
        fixture.keys("3");
        assert!(fixture.screen().contains("Go to page: 3"), "{}", fixture.screen());
        fixture.key(KeyCode::Enter);
        assert_eq!(fixture.page(), 2);
        assert_eq!(fixture.app.pdf_page_status().as_deref(), Some("page 3/4"));
        fixture.keys("9");
        fixture.key(KeyCode::Enter);
        assert_eq!(fixture.page(), 2, "a page that does not exist leaves the view");
        assert!(fixture.screen().contains("There is no page 9"), "{}", fixture.screen());
        fixture.wait("the new page", |app| app.pdf_view().is_some_and(|view| view.images.contains_key(&2)));
        assert!(fixture.image_cells() > 50);
    }

    #[test]
    fn a_wide_pane_shows_two_pages_side_by_side() {
        let mut fixture = PdfApp::new(&[("Paper.pdf", pdf_bytes(&DOC))], "Paper.pdf", 200, 40);
        fixture.wait("both pages", |app| app.pdf_view().is_some_and(|view| view.images.len() >= 2));
        let view = fixture.app.pdf_view().unwrap();
        assert_eq!((view.spread, view.slots.len()), (2, 2));
        assert!(fixture.screen().contains("pages 1-2/4"), "{}", fixture.screen());
    }

    #[test]
    fn search_finds_pages_highlights_them_and_n_walks_the_hits() {
        let mut fixture = PdfApp::new(&[("Paper.pdf", pdf_bytes(&DOC))], "Paper.pdf", 100, 40);
        opened(&mut fixture);
        fixture.keys("/cats");
        assert!(fixture.screen().contains("/cats"), "the prompt shows what is typed:\n{}", fixture.screen());
        fixture.key(KeyCode::Enter);
        fixture.wait("the search to finish", |app| app.pdf_view().is_some_and(|view| view.searched_percent() == 100));
        let view = fixture.app.pdf_view().unwrap();
        assert_eq!(view.hits, [Some(0), Some(1), Some(0), Some(1)]);
        assert!(fixture.screen().contains("Results for 'cats': 2 (searched 100%)"), "{}", fixture.screen());
        fixture.keys("n");
        assert_eq!(fixture.page(), 1);
        fixture.keys("n");
        assert_eq!(fixture.page(), 3);
        fixture.keys("n");
        assert!(fixture.screen().contains("No more results"), "{}", fixture.screen());
        fixture.keys("N");
        assert_eq!(fixture.page(), 1);
        // The hit page is rendered with the highlight (its blue channel is cut): its image differs from a plain page.
        fixture.wait("page 2 rendered with highlights", |app| app.pdf_view().is_some_and(|view| view.images.get(&1).is_some_and(|image| image.hits == 1)));
        fixture.key(KeyCode::Esc);
        assert_eq!(fixture.app.pdf_view().unwrap().search, None, "Esc clears the search");
    }

    #[test]
    fn the_wheel_pages_through_row_viewport_one_notch_per_page() {
        let mut fixture = PdfApp::new(&[("Paper.pdf", pdf_bytes(&DOC))], "Paper.pdf", 100, 40);
        opened(&mut fixture);
        let before = wheel_calls();
        let (x, y) = (fixture.app.state.content_area.x + 5, fixture.app.state.content_area.y + 5);
        fixture.mouse(MouseEventKind::ScrollDown, x, y);
        assert_eq!(fixture.page(), 1);
        assert!(wheel_calls() > before, "the move went through row_viewport::apply_wheel");
        fixture.mouse(MouseEventKind::ScrollDown, x, y);
        fixture.mouse(MouseEventKind::ScrollDown, x, y);
        assert_eq!(fixture.page(), 3);
        fixture.mouse(MouseEventKind::ScrollDown, x, y);
        assert_eq!(fixture.page(), 3, "stops at the last page");
        fixture.mouse(MouseEventKind::ScrollUp, x, y);
        assert_eq!(fixture.page(), 2);
    }

    #[test]
    fn clicking_the_page_area_focuses_it() {
        let mut fixture = PdfApp::new(&[("Paper.pdf", pdf_bytes(&DOC))], "Paper.pdf", 150, 40);
        opened(&mut fixture);
        fixture.app.state.focus = Focus::Sidebar;
        let (x, y) = (fixture.app.state.content_area.x + 5, fixture.app.state.content_area.y + 5);
        fixture.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
        assert_eq!(fixture.app.state.focus, Focus::Content);
    }

    #[test]
    fn switching_tabs_closes_the_viewer_and_clears_its_graphics_and_coming_back_restores_the_page() {
        let mut fixture = PdfApp::new(&[("Paper.pdf", pdf_bytes(&DOC))], "Paper.pdf", 100, 40);
        opened(&mut fixture);
        // A permanent tab (a preview tab would be replaced by the next document).
        fixture.app.tab_make_permanent(fixture.app.state.tabs.active);
        fixture.keys("l");
        fixture.wait("page 2", |app| app.pdf_view().is_some_and(|view| view.images.contains_key(&1)));
        assert!(fixture.image_cells() > 50);
        fixture.open("Note.md");
        assert!(fixture.app.structured.pdf.view.is_none(), "the viewer, its worker and every page image are dropped");
        assert_eq!(fixture.image_cells(), 0, "no page image is left on screen:\n{}", fixture.screen());
        assert!(!fixture.screen().contains("page 2/4"));
        fixture.open("Paper.pdf");
        assert_eq!(fixture.page(), 1, "the tab remembers its page");
        fixture.wait("the page again", |app| app.pdf_view().is_some_and(|view| !view.images.is_empty()));
    }

    #[test]
    fn resizing_drops_images_made_for_the_old_size() {
        let mut fixture = PdfApp::new(&[("Paper.pdf", pdf_bytes(&DOC))], "Paper.pdf", 100, 40);
        opened(&mut fixture);
        let old_key = fixture.app.pdf_view().unwrap().images.values().next().unwrap().render_key;
        fixture.terminal = Terminal::new(TestBackend::new(60, 30)).unwrap();
        fixture.draw();
        assert!(fixture.app.pdf_view().unwrap().images.is_empty(), "the old-size images are gone at once");
        fixture.wait("the resized page", |app| app.pdf_view().is_some_and(|view| view.images.values().all(|image| image.render_key != old_key) && !view.images.is_empty()));
    }

    #[test]
    fn invert_re_renders_the_pages_dark() {
        let mut fixture = PdfApp::new(&[("Paper.pdf", pdf_bytes(&DOC))], "Paper.pdf", 100, 40);
        opened(&mut fixture);
        fixture.keys("i");
        assert!(fixture.app.pdf_view().unwrap().invert);
        fixture.wait("the inverted page", |app| app.pdf_view().is_some_and(|view| view.images.values().any(|image| image.render_key.2)));
    }

    #[test]
    fn a_corrupt_pdf_shows_a_message_not_a_crash() {
        let mut fixture = PdfApp::new(&[("Broken.pdf", b"this is not a pdf at all".to_vec()), ("Empty.pdf", Vec::new())], "Broken.pdf", 100, 30);
        fixture.wait("the failure", |app| app.pdf_view().is_some_and(|view| view.error.is_some()));
        assert!(fixture.screen().contains("Could not open this PDF"), "{}", fixture.screen());
        fixture.keys("lj/x");
        fixture.key(KeyCode::Esc);
        fixture.open("Empty.pdf");
        fixture.wait("the failure", |app| app.pdf_view().is_some_and(|view| view.error.is_some()));
        assert!(fixture.screen().contains("Could not open this PDF"));
    }

    #[test]
    fn an_encrypted_pdf_says_so() {
        // The Encrypt dictionary needs a password MuPDF does not have.
        let mut bytes = pdf_bytes(&DOC);
        let text = String::from_utf8_lossy(&bytes).replace("/Root 1 0 R", "/Root 1 0 R /Encrypt << /Filter /Standard /V 1 /R 2 /O (0123456789abcdef0123456789abcdef) /U (0123456789abcdef0123456789abcdef) /P -4 >> /ID [(0123456789abcdef) (0123456789abcdef)]");
        bytes = text.into_bytes();
        let mut fixture = PdfApp::new(&[("Locked.pdf", bytes)], "Locked.pdf", 100, 30);
        fixture.wait("the failure", |app| app.pdf_view().is_some_and(|view| view.error.is_some()));
        let screen = fixture.screen();
        assert!(screen.contains("Could not open this PDF") || screen.contains("encrypted") || screen.contains("password"), "{screen}");
    }

    #[test]
    fn the_go_menu_pages_a_pdf_and_is_disabled_for_notes() {
        let mut fixture = PdfApp::new(&[("Paper.pdf", pdf_bytes(&DOC))], "Note.md", 150, 40);
        let enabled = |rows: &[(String, bool)], label: &str| rows.iter().find(|(name, _)| name == label).map(|(_, enabled)| *enabled).unwrap_or_else(|| panic!("no {label:?} in {rows:?}"));
        let rows = fixture.go_rows();
        assert!(!enabled(&rows, "Next Page") && !enabled(&rows, "Previous Page") && !enabled(&rows, "Go to Page"), "{rows:?}");
        fixture.open("Paper.pdf");
        opened(&mut fixture);
        let rows = fixture.go_rows();
        assert!(enabled(&rows, "Next Page") && enabled(&rows, "Previous Page") && enabled(&rows, "Go to Page"), "{rows:?}");
        run_menu_action(&mut fixture.app, crate::app::MenuAction::PdfPage(1));
        assert_eq!(fixture.page(), 1);
        run_menu_action(&mut fixture.app, crate::app::MenuAction::PdfGoToPage);
        fixture.keys("4");
        fixture.key(KeyCode::Enter);
        assert_eq!(fixture.page(), 3);
    }
}

#[cfg(not(feature = "pdf"))]
#[test]
fn without_the_pdf_feature_a_pdf_says_support_is_not_built_in() {
    let mut fixture = PdfApp::new(&[("Paper.pdf", pdf_bytes(&DOC))], "Paper.pdf", 100, 30);
    fixture.wait("the message", |app| app.pdf_view().is_some_and(|view| view.error.is_some()));
    assert!(fixture.screen().contains(crate::pdf::NOT_BUILT_MESSAGE), "{}", fixture.screen());
}
