//! Word (`.docx`) documents in the app: listed in the tree, opened as converted Markdown, and never written.
use super::*;
use crate::app::{AppDependencies, ContextAction, ContextTarget, READ_ONLY_MESSAGE};
use crate::core::docx::test_support::{docx, docx_with, para, xml_part, zip_of};
use crate::ui::regions::Target;
use crate::vault::VaultFileKind;
use ratatui::backend::TestBackend;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

const REPORT_STYLES: &str = r#"<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/></w:style>"#;

/// A Word document: a heading, a paragraph and a list-free body.
fn report() -> Vec<u8> {
    let body = format!("<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t>Quarterly Report</w:t></w:r></w:p>{}{}", para("Revenue grew steadily."), para("Costs stayed flat."));
    docx_with(&body, &[("word/styles.xml", xml_part("styles", REPORT_STYLES))])
}

struct WordApp {
    app: App,
    root: PathBuf,
    terminal: Terminal<TestBackend>,
}

impl Drop for WordApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl WordApp {
    /// A vault holding `Note.md` and the given files, with `open` (a file name) selected.
    fn new(files: &[(&str, Vec<u8>)], open: &str) -> Self {
        let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ekphos-word-{}-{id}", std::process::id()));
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
        let mut fixture = Self { app, root, terminal: Terminal::new(TestBackend::new(220, 32)).unwrap() };
        fixture.draw();
        fixture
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
        handle_key_event(&mut self.app, crossterm::event::KeyEvent::new(code, KeyModifiers::NONE)).unwrap();
        self.draw();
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

    fn titles(&self) -> Vec<String> {
        let mut titles: Vec<String> = self.app.vault.notes.iter().map(|note| note.title.clone()).collect();
        titles.sort();
        titles
    }
}

#[test]
fn the_tree_lists_word_documents_and_skips_lock_files_and_legacy_doc() {
    let fixture = WordApp::new(&[("Report.docx", report()), ("~$Report.docx", b"owner".to_vec()), ("Old.doc", b"legacy".to_vec()), ("Upper.DOCX", docx(&para("x")))], "Report.docx");
    assert_eq!(fixture.titles(), ["Note", "Report", "Upper"]);
    let kinds: Vec<_> = fixture.app.vault.notes.iter().filter(|note| note.title != "Note").map(|note| note.kind).collect();
    assert_eq!(kinds, [VaultFileKind::Word, VaultFileKind::Word]);
    assert!(fixture.screen().contains(crate::ui::icons::WORD), "the Word icon is drawn in the tree:\n{}", fixture.screen());
}

#[test]
fn opening_a_word_document_shows_the_converted_text() {
    let fixture = WordApp::new(&[("Report.docx", report())], "Report.docx");
    assert_eq!(fixture.app.active_document_kind(), Some(VaultFileKind::Word));
    assert_eq!(fixture.app.current_body(), Some("# Quarterly Report\n\nRevenue grew steadily.\n\nCosts stayed flat.\n"));
    let screen = fixture.screen();
    assert!(screen.contains("Quarterly Report") && screen.contains("Revenue grew steadily.") && screen.contains("Costs stayed flat."), "{screen}");
    assert!(screen.contains("Word · read-only"), "the status bar tags the document:\n{screen}");
    assert!(!fixture.app.document.outline.is_empty(), "headings reach the outline");
    assert!(!fixture.app.document.content_items.is_empty());
}

#[test]
fn a_document_that_cannot_be_read_shows_why_instead_of_failing() {
    let fixture = WordApp::new(&[("Broken.docx", b"definitely not a zip".to_vec())], "Broken.docx");
    let screen = fixture.screen();
    assert!(screen.contains("Couldn't read this Word document"), "{screen}");
}

#[test]
fn editing_is_refused_in_every_way_in_and_the_file_is_untouched() {
    let mut fixture = WordApp::new(&[("Report.docx", report())], "Report.docx");
    let path = fixture.vault().join("Report.docx");
    let before = std::fs::read(&path).unwrap();
    assert!(fixture.app.is_read_only());
    for live in [false, true] {
        fixture.app.state.config.editor.live_editor = live;
        fixture.app.state.status_message = None;
        fixture.app.enter_edit_mode();
        assert_eq!(fixture.app.editor.mode, Mode::Normal);
        assert_eq!(fixture.app.state.status_message.as_deref(), Some(READ_ONLY_MESSAGE));
    }
    // The edit key.
    fixture.app.state.focus = Focus::Content;
    fixture.app.state.status_message = None;
    fixture.key(KeyCode::Char('e'));
    assert_eq!(fixture.app.editor.mode, Mode::Normal);
    assert_eq!(fixture.app.state.status_message.as_deref(), Some(READ_ONLY_MESSAGE));
    assert!(fixture.screen().contains(READ_ONLY_MESSAGE), "the message is shown:\n{}", fixture.screen());
    // Highlights and comments.
    fixture.app.state.status_message = None;
    assert!(!fixture.app.highlight_current_selection(crate::app::HighlightColor::Yellow, None));
    assert_eq!(fixture.app.state.status_message.as_deref(), Some(READ_ONLY_MESSAGE));
    assert!(!fixture.app.open_comment_for_selection(crate::app::HighlightColor::Yellow));
    assert!(!fixture.app.annotations_available());
    // Saving, by every route.
    assert!(!fixture.app.persist_active_body("overwritten".to_string()));
    assert!(crate::vault::save_note(&path, "overwritten").is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before, "the .docx was never written");
    assert_eq!(fixture.app.current_body(), Some("# Quarterly Report\n\nRevenue grew steadily.\n\nCosts stayed flat.\n"));
}

#[test]
fn plain_notes_are_not_read_only() {
    let mut fixture = WordApp::new(&[("Report.docx", report())], "Note.md");
    assert!(!fixture.app.is_read_only());
    fixture.app.enter_edit_mode();
    assert_eq!(fixture.app.editor.mode, Mode::Edit);
}

#[test]
fn the_menus_offer_nothing_that_would_edit_a_word_document() {
    use ContextAction as A;
    let mut fixture = WordApp::new(&[("Report.docx", report())], "Report.docx");
    // Right-click a line of the document.
    let (x, y) = fixture.find_text("Revenue grew");
    fixture.mouse(MouseEventKind::Down(MouseButton::Right), x + 2, y);
    assert_eq!(fixture.menu_actions(), [A::CopyLine], "{:?}", fixture.app.state.context_menu.as_ref().map(|menu| menu.target.clone()));
    fixture.app.close_context_menu();
    // Right-click the document in the tree: no editor, no move.
    let index = (0..fixture.app.vault.sidebar_items.len()).find(|index| fixture.app.sidebar_row_path(*index).is_some_and(|(path, _)| path.ends_with("Report.docx"))).unwrap();
    let rect = fixture.app.state.regions.area_of(&Target::SidebarItem(index)).unwrap();
    fixture.mouse(MouseEventKind::Down(MouseButton::Right), rect.x + 3, rect.y);
    assert!(matches!(fixture.app.state.context_menu.as_ref().map(|menu| &menu.target), Some(ContextTarget::SidebarNote { kind: VaultFileKind::Word, .. })));
    assert_eq!(fixture.menu_actions(), [A::Open, A::Rename, A::Duplicate, A::CopyPath, A::Reveal, A::Properties, A::Delete]);
}

#[test]
fn a_changed_document_is_converted_again_on_reload() {
    let mut fixture = WordApp::new(&[("Report.docx", report())], "Report.docx");
    assert!(fixture.screen().contains("Revenue grew steadily."));
    let path = fixture.vault().join("Report.docx");
    std::fs::write(&path, docx(&format!("{}{}", para("Edited elsewhere in Word."), para("A longer second paragraph so the size differs.")))).unwrap();
    fixture.app.reload_on_focus();
    fixture.draw();
    let screen = fixture.screen();
    assert!(screen.contains("Edited elsewhere in Word."), "{screen}");
    assert!(!screen.contains("Revenue grew steadily."), "{screen}");
}

#[test]
fn images_are_written_to_the_cache_and_shown_through_the_image_pipeline() {
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 30, 30, 255]))).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    let body = "<w:p><w:r><w:drawing><wp:inline><wp:docPr id=\"1\" name=\"Pic\" descr=\"Red square\"/><a:graphic><a:graphicData><a:blip r:embed=\"rId9\"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>";
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId9" Type="x/image" Target="media/pic.png"/></Relationships>"#;
    let document = xml_part("document", &format!("<w:body>{body}</w:body>"));
    let bytes = zip_of(&[("word/document.xml", document.as_bytes()), ("word/_rels/document.xml.rels", rels.as_bytes()), ("word/media/pic.png", &png)]);
    let fixture = WordApp::new(&[("Pic.docx", bytes)], "Pic.docx");
    let media = fixture.root.join("cache/docx-media");
    let files: Vec<_> = std::fs::read_dir(&media).unwrap().flatten().collect();
    assert_eq!(files.len(), 1, "one image extracted to the cache");
    let body = fixture.app.current_body().unwrap().to_string();
    assert_eq!(body, format!("![Red square]({})\n", files[0].path().display()));
    assert_eq!(fixture.app.resolve_image_path(body.trim().trim_start_matches("![Red square](").trim_end_matches(')')), Some(files[0].path()));
    assert!(fixture.app.document.content_items.iter().any(|item| matches!(item, crate::app::ContentItem::Image { .. })), "{:?}", fixture.app.document.content_items);
}
