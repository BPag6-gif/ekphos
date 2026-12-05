use super::test_support::*;
use super::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

fn convert(body: &str) -> String {
    convert_bytes(&docx(body), None).unwrap()
}

fn styled(style: &str, text: &str) -> String {
    format!("<w:p><w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
}

fn run(properties: &str, text: &str) -> String {
    format!("<w:r><w:rPr>{properties}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn temp_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("ekphos-docx-{name}-{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst)));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const STYLES: &str = r#"
<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:rPr><w:b/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/></w:style>
<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/></w:style>
<w:style w:type="paragraph" w:styleId="MyHead"><w:name w:val="My Head"/><w:basedOn w:val="Heading2"/></w:style>
<w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:rPr><w:i/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="SourceCode"><w:name w:val="Source Code"/></w:style>
"#;

#[test]
fn headings_come_from_style_names_through_based_on() {
    let body = format!("{}{}{}{}{}", styled("Title", "Report"), styled("Heading1", "Intro"), styled("Heading2", "Detail"), styled("MyHead", "Custom"), para("Body text."));
    let bytes = docx_with(&body, &[("word/styles.xml", xml_part("styles", STYLES))]);
    assert_eq!(convert_bytes(&bytes, None).unwrap(), "# Report\n\n# Intro\n\n## Detail\n\n## Custom\n\nBody text.\n");
}

#[test]
fn an_outline_level_makes_a_heading() {
    let paragraph = "<w:p><w:pPr><w:outlineLvl w:val=\"2\"/></w:pPr><w:r><w:t>Deep</w:t></w:r></w:p>";
    assert_eq!(convert(paragraph), "### Deep\n");
}

#[test]
fn headings_drop_emphasis_that_only_the_style_supplies() {
    let bytes = docx_with(&styled("Heading1", "Bold by style"), &[("word/styles.xml", xml_part("styles", STYLES))]);
    assert_eq!(convert_bytes(&bytes, None).unwrap(), "# Bold by style\n");
}

#[test]
fn runs_merge_and_markers_hug_the_text() {
    let body = format!("<w:p>{}{}{}{}{}{}</w:p>", run("<w:b/>", "bold "), run("<w:b/>", "words "), run("", "plain "), run("<w:i/>", " italic "), run("<w:strike/>", "gone"), run("<w:b w:val=\"0\"/>", " not bold"));
    assert_eq!(convert(&body), "**bold words** plain  *italic* ~~gone~~ not bold\n");
}

#[test]
fn bold_italic_and_monospace_runs() {
    let body = format!("<w:p>{}{}</w:p>", run("<w:b/><w:i/>", "both"), run("<w:rFonts w:ascii=\"Courier New\"/>", " let x"));
    assert_eq!(convert(&body), "***both*** `let x`\n");
}

#[test]
fn styled_emphasis_applies_to_body_paragraphs() {
    let bytes = docx_with(&styled("Quote", "Wise words"), &[("word/styles.xml", xml_part("styles", STYLES))]);
    assert_eq!(convert_bytes(&bytes, None).unwrap(), "> *Wise words*\n");
}

#[test]
fn code_paragraphs_merge_into_one_fence() {
    let body = format!("{}{}{}", styled("SourceCode", "let a = 1;"), styled("SourceCode", "let b = 2;"), para("After."));
    let bytes = docx_with(&body, &[("word/styles.xml", xml_part("styles", STYLES))]);
    assert_eq!(convert_bytes(&bytes, None).unwrap(), "```\nlet a = 1;\nlet b = 2;\n```\n\nAfter.\n");
}

const NUMBERING: &str = r#"
<w:abstractNum w:abstractNumId="0">
  <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="o"/></w:lvl>
  <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="o"/></w:lvl>
</w:abstractNum>
<w:abstractNum w:abstractNumId="1">
  <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl>
  <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%2)"/></w:lvl>
  <w:lvl w:ilvl="2"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2.%3"/></w:lvl>
</w:abstractNum>
<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
<w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>
<w:num w:numId="3"><w:abstractNumId w:val="1"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="5"/></w:lvlOverride></w:num>
"#;

fn item(num: u32, level: u32, text: &str) -> String {
    format!("<w:p><w:pPr><w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{num}\"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
}

#[test]
fn bullet_and_nested_lists_indent_two_spaces_per_level() {
    let body = format!("{}{}{}{}", para("Intro"), item(1, 0, "one"), item(1, 1, "inner"), item(1, 0, "two"));
    let bytes = docx_with(&body, &[("word/numbering.xml", xml_part("numbering", NUMBERING))]);
    assert_eq!(convert_bytes(&bytes, None).unwrap(), "Intro\n\n- one\n  - inner\n- two\n");
}

#[test]
fn numbered_lists_count_restart_and_use_words_labels() {
    let body = format!("{}{}{}{}{}{}{}", item(2, 0, "a"), item(2, 0, "b"), item(2, 1, "sub"), item(2, 1, "sub2"), item(2, 0, "c"), item(2, 2, "deep"), para("Gap"));
    let bytes = docx_with(&body, &[("word/numbering.xml", xml_part("numbering", NUMBERING))]);
    assert_eq!(convert_bytes(&bytes, None).unwrap(), "1. a\n2. b\n  a) sub\n  b) sub2\n3. c\n    3.a.1 deep\n\nGap\n");
}

#[test]
fn a_start_override_begins_a_list_at_that_number() {
    let body = format!("{}{}", item(3, 0, "x"), item(3, 0, "y"));
    let bytes = docx_with(&body, &[("word/numbering.xml", xml_part("numbering", NUMBERING))]);
    assert_eq!(convert_bytes(&bytes, None).unwrap(), "5. x\n6. y\n");
}

fn cell(text: &str, properties: &str) -> String {
    format!("<w:tc><w:tcPr>{properties}</w:tcPr>{}</w:tc>", para(text))
}

#[test]
fn tables_become_pipe_tables_with_merged_cells_blank() {
    let rows = format!(
        "<w:tr>{}{}</w:tr><w:tr>{}{}{}</w:tr><w:tr>{}{}{}</w:tr>",
        cell("Name", "<w:gridSpan w:val=\"2\"/>"),
        cell("Qty", ""),
        cell("a|b", "<w:vMerge w:val=\"restart\"/>"),
        cell("x", ""),
        cell("1", ""),
        cell("", "<w:vMerge/>"),
        cell("y", ""),
        cell("2", ""),
    );
    let body = format!("{}<w:tbl>{rows}</w:tbl>{}", para("Before"), para("After"));
    assert_eq!(convert(&body), "Before\n\n| Name |   | Qty |\n|---|---|---|\n| a¦b | x | 1 |\n|   | y | 2 |\n\nAfter\n");
}

#[test]
fn a_cell_with_several_paragraphs_joins_them_with_br() {
    let body = format!("<w:tbl><w:tr><w:tc>{}{}</w:tc></w:tr></w:tbl>", para("one"), para("two"));
    assert_eq!(convert(&body), "| one<br>two |\n|---|\n");
}

fn rels(entries: &str) -> String {
    format!(r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{entries}</Relationships>"#)
}

#[test]
fn hyperlinks_keep_web_targets_and_drop_dangerous_ones() {
    let body = format!(
        "<w:p>{}<w:hyperlink r:id=\"rId1\">{}</w:hyperlink>{}<w:hyperlink r:id=\"rId2\">{}</w:hyperlink>{}<w:hyperlink w:anchor=\"top\">{}</w:hyperlink></w:p>",
        run("", "See "),
        run("<w:b/>", "the site"),
        run("", " and "),
        run("", "a file"),
        run("", " and "),
        run("", "jump"),
    );
    let relationships = rels(r#"<Relationship Id="rId1" Type="x/hyperlink" Target="https://example.com/a b" TargetMode="External"/><Relationship Id="rId2" Type="x/hyperlink" Target="file:///etc/passwd" TargetMode="External"/>"#);
    let bytes = docx_with(&body, &[("word/_rels/document.xml.rels", relationships)]);
    assert_eq!(convert_bytes(&bytes, None).unwrap(), "See [**the site**](https://example.com/a%20b) and a file and jump\n");
}

#[test]
fn hyperlink_field_codes_make_links() {
    let body = "<w:p><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> HYPERLINK \"https://example.org\" </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>Org</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r><w:r><w:t> after</w:t></w:r></w:p>";
    assert_eq!(convert(body), "[Org](https://example.org) after\n");
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n-pretend-pixels-";

fn drawing(embed: &str, alt: &str) -> String {
    format!("<w:p><w:r><w:drawing><wp:inline><wp:docPr id=\"1\" name=\"Picture 1\" descr=\"{alt}\"/><a:graphic><a:graphicData><a:blip r:embed=\"{embed}\"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>")
}

#[test]
fn images_are_extracted_by_hash_and_written_once() {
    let dir = temp_dir("images");
    let body = format!("{}{}{}", para("Before"), drawing("rId5", "A chart"), para("After"));
    let relationships = rels(r#"<Relationship Id="rId5" Type="x/image" Target="media/image1.png"/>"#);
    let document = xml_part("document", &format!("<w:body>{body}</w:body>"));
    let bytes = zip_of(&[("word/document.xml", document.as_bytes()), ("word/_rels/document.xml.rels", relationships.as_bytes()), ("word/media/image1.png", PNG)]);
    let markdown = convert_bytes(&bytes, Some(&dir)).unwrap();
    let files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
    assert_eq!(files.len(), 1, "one hash-named file");
    let path = files[0].path();
    assert_eq!(std::fs::read(&path).unwrap(), PNG);
    assert!(path.extension().is_some_and(|extension| extension == "png"));
    assert_eq!(markdown, format!("Before\n\n![A chart]({})\n\nAfter\n", path.display()));
    // Converting again reuses the file instead of rewriting it.
    let before = std::fs::metadata(&path).unwrap().modified().unwrap();
    assert_eq!(convert_bytes(&bytes, Some(&dir)).unwrap(), markdown);
    assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), before);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
}

#[test]
fn image_paths_with_spaces_are_percent_encoded() {
    let dir = temp_dir("space").join("my media");
    let relationships = rels(r#"<Relationship Id="rId5" Type="x/image" Target="media/image1.png"/>"#);
    let document = xml_part("document", &format!("<w:body>{}</w:body>", drawing("rId5", "x")));
    let bytes = zip_of(&[("word/document.xml", document.as_bytes()), ("word/_rels/document.xml.rels", relationships.as_bytes()), ("word/media/image1.png", PNG)]);
    let markdown = convert_bytes(&bytes, Some(&dir)).unwrap();
    assert!(markdown.contains("my%20media/"), "{markdown}");
    assert!(!markdown.contains("my media"));
}

#[test]
fn linked_images_are_never_fetched_and_unshowable_ones_become_text() {
    let dir = temp_dir("linked");
    let relationships = rels(r#"<Relationship Id="rId1" Type="x/image" Target="https://tracker.example/pixel.png" TargetMode="External"/><Relationship Id="rId2" Type="x/image" Target="media/drawing.emf"/>"#);
    let body = format!("{}{}", drawing("rId1", "remote"), drawing("rId2", "vector"));
    let document = xml_part("document", &format!("<w:body>{body}</w:body>"));
    let bytes = zip_of(&[("word/document.xml", document.as_bytes()), ("word/_rels/document.xml.rels", relationships.as_bytes()), ("word/media/drawing.emf", b"\x01\0\0\0emf")]);
    let markdown = convert_bytes(&bytes, Some(&dir)).unwrap();
    assert!(!markdown.contains("tracker.example") && !markdown.contains("]("), "{markdown}");
    assert!(markdown.contains("remote") && markdown.contains("vector"));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
}

#[test]
fn without_a_media_directory_images_become_placeholders() {
    let relationships = rels(r#"<Relationship Id="rId5" Type="x/image" Target="media/image1.png"/>"#);
    let document = xml_part("document", &format!("<w:body>{}</w:body>", drawing("rId5", "A chart")));
    let bytes = zip_of(&[("word/document.xml", document.as_bytes()), ("word/_rels/document.xml.rels", relationships.as_bytes()), ("word/media/image1.png", PNG)]);
    assert_eq!(convert_bytes(&bytes, None).unwrap(), "[image: A chart]\n");
}

#[test]
fn footnotes_become_references_and_definitions() {
    let body = "<w:p><w:r><w:t>Claim</w:t></w:r><w:r><w:footnoteReference w:id=\"2\"/></w:r><w:r><w:t> and more</w:t></w:r><w:r><w:footnoteReference w:id=\"3\"/></w:r></w:p>";
    let footnotes = xml_part(
        "footnotes",
        "<w:footnote w:type=\"separator\" w:id=\"-1\"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:id=\"2\"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space=\"preserve\"> Source A.</w:t></w:r></w:p></w:footnote><w:footnote w:id=\"3\"><w:p><w:r><w:t>Source B.</w:t></w:r></w:p></w:footnote>",
    );
    let bytes = docx_with(body, &[("word/footnotes.xml", footnotes)]);
    assert_eq!(convert_bytes(&bytes, None).unwrap(), "Claim[^1] and more[^2]\n\n[^1]: Source A.\n[^2]: Source B.\n");
}

#[test]
fn page_and_section_breaks_become_rules_but_never_lead_or_repeat() {
    let page_break = "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>";
    let section = "<w:p><w:pPr><w:sectPr><w:type w:val=\"nextPage\"/></w:sectPr></w:pPr><w:r><w:t>End of one</w:t></w:r></w:p>";
    let continuous = "<w:p><w:pPr><w:sectPr><w:type w:val=\"continuous\"/></w:sectPr></w:pPr><w:r><w:t>Same page</w:t></w:r></w:p>";
    let body = format!("{page_break}{}{page_break}{page_break}{}{section}{}{continuous}{}{page_break}", para("One"), para("Two"), para("Three"), para("Four"));
    assert_eq!(convert(&body), "One\n\n---\n\nTwo\n\nEnd of one\n\n---\n\nThree\n\nSame page\n\nFour\n");
}

#[test]
fn a_page_break_before_makes_a_rule() {
    let body = format!("{}<w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>Next</w:t></w:r></w:p>", para("First"));
    assert_eq!(convert(&body), "First\n\n---\n\nNext\n");
}

#[test]
fn comments_become_highlights_with_the_comment() {
    let body = "<w:p><w:r><w:t xml:space=\"preserve\">Before </w:t></w:r><w:commentRangeStart w:id=\"0\"/><w:r><w:rPr><w:b/></w:rPr><w:t>the point</w:t></w:r><w:commentRangeEnd w:id=\"0\"/><w:r><w:commentReference w:id=\"0\"/></w:r><w:r><w:t> after</w:t></w:r></w:p>";
    let comments = xml_part("comments", "<w:comment w:id=\"0\" w:author=\"Alice\"><w:p><w:r><w:t>Cite 100%% sure</w:t></w:r></w:p><w:p><w:r><w:t>Second line</w:t></w:r></w:p></w:comment>");
    let bytes = docx_with(body, &[("word/comments.xml", comments)]);
    assert_eq!(convert_bytes(&bytes, None).unwrap(), "Before ==**the point**==%%Alice: Cite 100% % sure<br>Second line%% after\n");
}

#[test]
fn text_boxes_follow_their_paragraph() {
    let body = "<w:p><w:r><w:t>Anchor</w:t></w:r><w:r><mc:AlternateContent><mc:Choice><w:drawing><wp:anchor><a:graphic><a:graphicData><wps:wsp xmlns:wps=\"x\"><wps:txbx><w:txbxContent><w:p><w:r><w:t>Boxed</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict><w:txbxContent><w:p><w:r><w:t>Boxed</w:t></w:r></w:p></w:txbxContent></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>";
    assert_eq!(convert(body), "Anchor\nBoxed\n");
}

#[test]
fn lines_that_would_read_as_markdown_blocks_are_neutralised() {
    let converted = convert(&format!("{}{}{}", para("# not a heading"), para("```"), para("plain")));
    assert_eq!(converted, "\u{200b}# not a heading\n\n\u{200b}```\n\nplain\n");
}

#[test]
fn deleted_text_is_dropped_and_inserted_text_kept() {
    let body = "<w:p><w:r><w:t>keep </w:t></w:r><w:del><w:r><w:delText>gone</w:delText></w:r></w:del><w:ins><w:r><w:t>added</w:t></w:r></w:ins></w:p>";
    assert_eq!(convert(body), "keep added\n");
}

#[test]
fn line_breaks_stay_inside_the_paragraph() {
    let body = "<w:p><w:r><w:t>one</w:t><w:br/><w:t>two</w:t></w:r></w:p>";
    assert_eq!(convert(body), "one\ntwo\n");
}

#[test]
fn an_empty_document_says_so() {
    assert_eq!(convert("<w:p/>"), "*This Word document has no text.*\n");
}

#[test]
fn corrupt_files_are_errors_not_panics() {
    assert!(matches!(convert_bytes(b"this is not a zip", None), Err(DocxError::NotAZip(_))));
    assert!(matches!(convert_bytes(&[], None), Err(DocxError::NotAZip(_))));
    let no_body = zip_of(&[("word/other.xml", b"<x/>")]);
    assert!(matches!(convert_bytes(&no_body, None), Err(DocxError::MissingDocument)));
    let bad_xml = zip_of(&[("word/document.xml", b"<w:document><w:body></w:document>")]);
    assert!(matches!(convert_bytes(&bad_xml, None), Err(DocxError::Xml(_))));
    let dtd = zip_of(&[("word/document.xml", b"<!DOCTYPE d [<!ENTITY a \"b\">]><d/>")]);
    assert!(matches!(convert_bytes(&dtd, None), Err(DocxError::Xml(_))));
    let mut truncated = docx(&para("x"));
    truncated.truncate(truncated.len() / 2);
    assert!(convert_bytes(&truncated, None).is_err());
}

#[test]
fn encrypted_and_legacy_files_are_recognised() {
    let mut ole = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    ole.extend_from_slice(&[0; 64]);
    let error = convert_bytes(&ole, None).unwrap_err();
    assert!(matches!(error, DocxError::EncryptedOrLegacy));
    assert_eq!(error_markdown(&error), "Couldn't read this Word document: the file is password-protected, or is an old Word 97-2003 (.doc) file\n");
}

#[test]
fn body_or_error_reads_files_and_reports_failures() {
    let dir = temp_dir("files");
    let good = dir.join("good.docx");
    std::fs::write(&good, docx(&para("Hello"))).unwrap();
    assert_eq!(body_or_error(&good, None), "Hello\n");
    let bad = dir.join("bad.docx");
    std::fs::write(&bad, b"garbage").unwrap();
    assert!(body_or_error(&bad, None).starts_with("Couldn't read this Word document: it is not a valid .docx file"));
    assert!(body_or_error(&dir.join("missing.docx"), None).starts_with("Couldn't read this Word document: "));
}

#[test]
fn a_hundred_page_document_converts_quickly() {
    let mut body = String::new();
    for page in 0..100 {
        body.push_str(&format!("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>{}", styled("Heading1", &format!("Chapter {page}"))));
        for line in 0..40 {
            body.push_str(&para(&format!("Line {line} of page {page}, with some words to wrap around the screen.")));
        }
    }
    let bytes = docx_with(&body, &[("word/styles.xml", xml_part("styles", STYLES))]);
    let started = std::time::Instant::now();
    let markdown = convert_bytes(&bytes, None).unwrap();
    assert!(markdown.contains("# Chapter 99"));
    assert!(started.elapsed() < std::time::Duration::from_secs(2), "{:?}", started.elapsed());
}

fn math_run(text: &str) -> String {
    format!("<m:r><m:t>{text}</m:t></m:r>")
}

#[test]
fn equations_become_latex_inline_and_display() {
    let fraction = format!("<m:f><m:num>{}</m:num><m:den>{}</m:den></m:f>", math_run("a"), math_run("2π"));
    let root = format!("<m:rad><m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg/><m:e>{}</m:e></m:rad>", math_run("x"));
    let sum = format!("<m:nary><m:naryPr><m:chr m:val=\"∑\"/></m:naryPr><m:sub>{}</m:sub><m:sup>{}</m:sup><m:e>{}</m:e></m:nary>", math_run("k=0"), math_run("n"), math_run("k"));
    let binomial = format!("<m:d><m:e><m:f><m:fPr><m:type m:val=\"noBar\"/></m:fPr><m:num>{}</m:num><m:den>{}</m:den></m:f></m:e></m:d>", math_run("n"), math_run("k"));
    let power = format!("<m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup>", math_run("x"), math_run("2"));
    let plus = math_run("+");
    let body = format!(
        "<w:p><w:r><w:t xml:space=\"preserve\">Inline </w:t></w:r><m:oMath>{fraction}</m:oMath><w:r><w:t xml:space=\"preserve\"> end</w:t></w:r></w:p><w:p><m:oMathPara><m:oMath>{root}{plus}{sum}</m:oMath><m:oMath>{binomial}{power}</m:oMath></m:oMathPara></w:p>"
    );
    assert_eq!(convert(&body), "Inline $\\frac{a}{2\\pi }$ end\n\n$$\\sqrt{x}+\\sum _{k=0}^{n} k$$\n\n$$\\left( {{n} \\atop {k}} \\right){x}^{2}$$\n");
}
