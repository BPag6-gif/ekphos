//! Word (`.docx`) to Markdown, in memory, so a Word document opens in the note view like any note.
//!
//! The approach (a `.docx` is a zip of XML parts; headings come from paragraph styles, lists from numbering
//! definitions, tables from `w:tbl`, images from `word/media`) follows doxx (<https://github.com/bgreenwell/doxx>,
//! MIT, Copyright (c) 2025 Ben Greenwell), which maps the same Word structures onto terminal output. doxx parses
//! with `docx-rs` and falls back to `Debug` strings for fields that crate keeps private; no code is copied. This
//! module walks the XML directly (`zip` + `roxmltree`), which also exposes what `docx-rs` does not (footnotes,
//! comments, hyperlink targets, style inheritance).
//!
//! # What is converted
//!
//! - Headings: `Title` and `Heading N` styles (by name, through `basedOn`), or an outline level, become `#`..`######`.
//!   Bold and italic coming only from a heading's style are dropped.
//! - Runs: bold, italic, strikethrough and monospace fonts (inline code). Adjacent runs with the same formatting
//!   are merged and the markers hug the text. Underline is dropped: the note renderer has no underline markup.
//! - Lists: bullets (`- `) and numbered lists with Word's own labels (`1.`, `a)`, `1.1`), nested by two spaces per
//!   level, with restarts honoured. The renderer treats a numbered line as text, so any label displays correctly.
//! - Tables: GFM pipe tables. A cell spanning columns holds its text in the first column and leaves the others
//!   blank; a vertically merged cell holds its text in the first row and leaves the rest blank. `|` in a cell
//!   becomes `¦` and a line break `<br>`.
//! - Hyperlinks (`http`, `https`, `mailto`, `tel` only) as `[text](url)`, including `HYPERLINK` field codes.
//! - Footnotes and endnotes as `[^n]` references with `[^n]: text` definitions after the body.
//! - Page breaks and section breaks as `---`.
//! - Images embedded in the file are written to the media directory (named by content hash, written only when
//!   missing) and emitted as `![alt](path)`. Linked (remote) images are never fetched: they become text.
//! - Word comments as highlights with a comment, `==text==%%author: comment%%` (the note's annotation format).
//!   A comment range that crosses a paragraph is attached to the end of the paragraph where it began.
//! - Equations (Office Math) as LaTeX: `$...$` inline, `$$...$$` for display equations.
//! - Text boxes as ordinary paragraphs after the paragraph that anchors them; block quote and code styles.
//!
//! Dropped: underline, colours, fonts and sizes, alignment, headers and footers, tracked-change history (the
//! inserted text is kept, deleted text removed), charts, SmartArt, shapes,
//! vector images (EMF/WMF), superscript and subscript positioning, and the paragraph spacing of the original.
//!
//! Untrusted input: archive entries are read through size caps, DTDs are refused, and nothing is written outside
//! the media directory.
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io::{Cursor, Read};
use std::path::Path;
use std::rc::Rc;
use zip::ZipArchive;

const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const W_NS_STRICT: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const R_NS_STRICT: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";
const M_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";

/// A `.docx` larger than this is refused rather than read into memory.
pub const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_XML_BYTES: u64 = 96 * 1024 * 1024;
const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_XML_NODES: u32 = 8_000_000;
const MAX_IMAGES: usize = 4096;

#[derive(Debug)]
pub enum DocxError {
    /// A password-protected `.docx` or an old binary `.doc`: both are OLE compound files, not zip archives.
    EncryptedOrLegacy,
    NotAZip(String),
    MissingDocument,
    Xml(String),
    TooLarge(&'static str),
    Io(String),
}

impl fmt::Display for DocxError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EncryptedOrLegacy => formatter.write_str("the file is password-protected, or is an old Word 97-2003 (.doc) file"),
            Self::NotAZip(reason) => write!(formatter, "it is not a valid .docx file ({reason})"),
            Self::MissingDocument => formatter.write_str("the file has no document body"),
            Self::Xml(reason) => write!(formatter, "the document XML is malformed ({reason})"),
            Self::TooLarge(what) => write!(formatter, "{what} is too large"),
            Self::Io(reason) => formatter.write_str(reason),
        }
    }
}

impl std::error::Error for DocxError {}

/// The text shown in the viewer in place of a document that cannot be converted.
pub fn error_markdown(error: &DocxError) -> String {
    format!("Couldn't read this Word document: {error}\n")
}

/// Convert the `.docx` at `path`. Images are written below `media_dir` (none: images become text placeholders).
pub fn convert_file(path: &Path, media_dir: Option<&Path>) -> Result<String, DocxError> {
    let length = std::fs::metadata(path).map_err(|error| DocxError::Io(error.to_string()))?.len();
    if length > MAX_FILE_BYTES {
        return Err(DocxError::TooLarge("the file"));
    }
    let bytes = std::fs::read(path).map_err(|error| DocxError::Io(error.to_string()))?;
    convert_bytes(&bytes, media_dir)
}

/// The document body for the note view: the converted Markdown, or the error message when conversion fails.
pub fn body_or_error(path: &Path, media_dir: Option<&Path>) -> String {
    convert_file(path, media_dir).unwrap_or_else(|error| error_markdown(&error))
}

pub fn convert_bytes(bytes: &[u8], media_dir: Option<&Path>) -> Result<String, DocxError> {
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        return Err(DocxError::EncryptedOrLegacy);
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|error| DocxError::NotAZip(error.to_string()))?;
    let main = main_part(&mut archive)?;
    let main_xml = read_text(&mut archive, &main)?.ok_or(DocxError::MissingDocument)?;
    let main_doc = parse_xml(&main_xml)?;
    let base = main.rsplit_once('/').map_or("", |(dir, _)| dir).to_string();
    let rels_name = format!("{base}/_rels/{}.rels", main.rsplit('/').next().unwrap_or("document.xml"));
    let rels = match read_text(&mut archive, &rels_name)? {
        Some(xml) => parse_relationships(&parse_xml(&xml)?),
        None => HashMap::new(),
    };
    let optional = |archive: &mut ZipArchive<Cursor<&[u8]>>, name: &str| -> Result<Option<String>, DocxError> { read_text(archive, &format!("{base}/{name}")) };
    let styles_xml = optional(&mut archive, "styles.xml")?;
    let numbering_xml = optional(&mut archive, "numbering.xml")?;
    let comments_xml = optional(&mut archive, "comments.xml")?;
    let footnotes_xml = optional(&mut archive, "footnotes.xml")?;
    let endnotes_xml = optional(&mut archive, "endnotes.xml")?;
    let styles_doc = styles_xml.as_deref().map(parse_xml).transpose()?;
    let numbering_doc = numbering_xml.as_deref().map(parse_xml).transpose()?;
    let comments_doc = comments_xml.as_deref().map(parse_xml).transpose()?;
    let footnotes_doc = footnotes_xml.as_deref().map(parse_xml).transpose()?;
    let endnotes_doc = endnotes_xml.as_deref().map(parse_xml).transpose()?;

    let mut read_part = |name: &str| read_bytes(&mut archive, name, MAX_IMAGE_BYTES).ok().flatten();
    let mut context = Context {
        styles: styles_doc.as_ref().map(read_styles).unwrap_or_default(),
        numbering: numbering_doc.as_ref().map(read_numbering).unwrap_or_default(),
        rels,
        comments: HashMap::new(),
        media: Media { read: &mut read_part, dir: media_dir, base: &base, written: HashMap::new(), count: 0 },
        note_labels: HashMap::new(),
        note_order: Vec::new(),
        counters: HashMap::new(),
        used_nums: HashSet::new(),
        pending_starts: HashMap::new(),
        in_note: false,
    };
    if let Some(document) = &comments_doc {
        context.in_note = true;
        for comment in document.root_element().children().filter(|node| local(*node) == "comment") {
            let Some(id) = attribute(comment, "id") else { continue };
            let mut text = String::new();
            for paragraph in comment.children().filter(|node| local(*node) == "p") {
                let line = plain_line(&mut context, paragraph);
                if !line.is_empty() {
                    if !text.is_empty() {
                        text.push_str("<br>");
                    }
                    text.push_str(&line);
                }
            }
            let author = attribute(comment, "author").filter(|author| !author.trim().is_empty());
            let text = text.replace("%%", "% %");
            context.comments.insert(id.to_string(), match author {
                Some(author) => format!("{}: {text}", author.trim()),
                None => text,
            });
        }
        context.in_note = false;
    }

    let body = main_doc.root_element().children().find(|node| local(*node) == "body").ok_or(DocxError::MissingDocument)?;
    let mut blocks = Vec::new();
    walk_blocks(&mut context, body, &mut blocks);
    let mut output = assemble(&blocks);

    let mut definitions = Vec::new();
    let mut index = 0;
    context.in_note = true;
    while index < context.note_order.len() {
        let (label, endnote, id) = context.note_order[index].clone();
        index += 1;
        let source = if endnote { endnotes_doc.as_ref() } else { footnotes_doc.as_ref() };
        let tag = if endnote { "endnote" } else { "footnote" };
        let text = source
            .and_then(|document| document.root_element().children().find(|node| local(*node) == tag && attribute(*node, "id") == Some(id.as_str())))
            .map(|note| {
                let mut lines = Vec::new();
                for paragraph in note.children().filter(|node| local(*node) == "p") {
                    let line = plain_line(&mut context, paragraph);
                    if !line.is_empty() {
                        lines.push(line);
                    }
                }
                lines.join(" ")
            })
            .unwrap_or_default();
        definitions.push(format!("[^{label}]: {}", if text.is_empty() { "(empty note)" } else { text.as_str() }));
    }
    if !definitions.is_empty() {
        if !output.is_empty() {
            output.push_str("\n\n");
        }
        output.push_str(&definitions.join("\n"));
    }
    if output.trim().is_empty() {
        return Ok("*This Word document has no text.*\n".to_string());
    }
    output.push('\n');
    Ok(output)
}

// ---------------------------------------------------------------------------------------------------------------
// Archive and XML plumbing

fn read_bytes<R: std::io::Read + std::io::Seek>(archive: &mut ZipArchive<R>, name: &str, cap: u64) -> Result<Option<Vec<u8>>, DocxError> {
    let entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(error) => return Err(DocxError::NotAZip(error.to_string())),
    };
    let mut bytes = Vec::new();
    entry.take(cap + 1).read_to_end(&mut bytes).map_err(|error| DocxError::NotAZip(error.to_string()))?;
    if bytes.len() as u64 > cap {
        return Err(DocxError::TooLarge("a part of the file"));
    }
    Ok(Some(bytes))
}

fn read_text<R: std::io::Read + std::io::Seek>(archive: &mut ZipArchive<R>, name: &str) -> Result<Option<String>, DocxError> {
    Ok(read_bytes(archive, name, MAX_XML_BYTES)?.map(|bytes| String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_string()))
}

fn parse_xml(text: &str) -> Result<Document<'_>, DocxError> {
    Document::parse_with_options(text, ParsingOptions { allow_dtd: false, nodes_limit: MAX_XML_NODES }).map_err(|error| DocxError::Xml(error.to_string()))
}

/// The main document part, from the package relationships (normally `word/document.xml`).
fn main_part<R: std::io::Read + std::io::Seek>(archive: &mut ZipArchive<R>) -> Result<String, DocxError> {
    if let Some(xml) = read_text(archive, "_rels/.rels")? {
        if let Ok(document) = parse_xml(&xml) {
            for relationship in document.root_element().children().filter(|node| node.is_element()) {
                if relationship.attribute("Type").is_some_and(|kind| kind.ends_with("/officeDocument")) {
                    if let Some(target) = relationship.attribute("Target") {
                        return Ok(normalize_part_path("", target));
                    }
                }
            }
        }
    }
    Ok("word/document.xml".to_string())
}

/// Join a relationship target onto the folder of the part that owns it, resolving `.` and `..`.
fn normalize_part_path(base: &str, target: &str) -> String {
    let mut segments: Vec<&str> = if target.starts_with('/') { Vec::new() } else { base.split('/').filter(|segment| !segment.is_empty()).collect() };
    for segment in target.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    segments.join("/")
}

struct Relationship {
    target: String,
    external: bool,
}

fn parse_relationships(document: &Document<'_>) -> HashMap<String, Relationship> {
    let mut map = HashMap::new();
    for node in document.root_element().children().filter(|node| node.is_element()) {
        if let (Some(id), Some(target)) = (node.attribute("Id"), node.attribute("Target")) {
            map.insert(id.to_string(), Relationship { target: target.to_string(), external: node.attribute("TargetMode").is_some_and(|mode| mode.eq_ignore_ascii_case("External")) });
        }
    }
    map
}

/// The local name of a WordprocessingML element (`w:p` gives `p`), or `""` for any other namespace.
fn local<'a>(node: Node<'a, '_>) -> &'a str {
    if !node.is_element() {
        return "";
    }
    match node.tag_name().namespace() {
        Some(W_NS | W_NS_STRICT) => node.tag_name().name(),
        _ => "",
    }
}

/// The local name of an element in any namespace.
fn any_local<'a>(node: Node<'a, '_>) -> &'a str {
    if node.is_element() {
        node.tag_name().name()
    } else {
        ""
    }
}

/// A `w:`-namespaced attribute (`w:val`).
fn attribute<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attribute((W_NS, name)).or_else(|| node.attribute((W_NS_STRICT, name)))
}

/// An `r:`-namespaced attribute (`r:id`, `r:embed`).
fn rel_attribute<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attribute((R_NS, name)).or_else(|| node.attribute((R_NS_STRICT, name)))
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|candidate| local(*candidate) == name)
}

/// A toggle property (`w:b`): present means on unless `w:val` says off.
fn toggle(node: Node<'_, '_>, name: &str) -> Option<bool> {
    let property = child(node, name)?;
    Some(!matches!(attribute(property, "val"), Some("0" | "false" | "off")))
}

// ---------------------------------------------------------------------------------------------------------------
// Styles

#[derive(Default, Clone)]
struct Style {
    name: String,
    based_on: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
    strike: Option<bool>,
    code: Option<bool>,
    outline: Option<u8>,
    numbering: Option<(String, u8)>,
}

fn run_properties(properties: Node<'_, '_>, style: &mut Style) {
    style.bold = toggle(properties, "b").or(style.bold);
    style.italic = toggle(properties, "i").or(style.italic);
    style.strike = toggle(properties, "strike").or(toggle(properties, "dstrike")).or(style.strike);
    if let Some(fonts) = child(properties, "rFonts") {
        if let Some(font) = attribute(fonts, "ascii").or_else(|| attribute(fonts, "hAnsi")) {
            style.code = Some(is_monospace(font));
        }
    }
}

fn is_monospace(font: &str) -> bool {
    let font = font.to_ascii_lowercase();
    ["courier", "consolas", "menlo", "monaco", "mono", "lucida console", "source code"].iter().any(|name| font.contains(name))
}

fn paragraph_properties(properties: Node<'_, '_>, style: &mut Style) {
    if let Some(level) = child(properties, "outlineLvl").and_then(|node| attribute(node, "val")).and_then(|value| value.parse::<u8>().ok()) {
        style.outline = Some(level);
    }
    if let Some(numbering) = child(properties, "numPr") {
        if let Some(id) = child(numbering, "numId").and_then(|node| attribute(node, "val")) {
            style.numbering = Some((id.to_string(), child(numbering, "ilvl").and_then(|node| attribute(node, "val")).and_then(|value| value.parse().ok()).unwrap_or(0)));
        }
    }
}

fn read_styles(document: &Document<'_>) -> HashMap<String, Style> {
    let mut styles = HashMap::new();
    for node in document.root_element().children().filter(|node| local(*node) == "style") {
        let Some(id) = attribute(node, "styleId") else { continue };
        let mut style = Style { name: child(node, "name").and_then(|name| attribute(name, "val")).unwrap_or(id).to_string(), based_on: child(node, "basedOn").and_then(|name| attribute(name, "val")).map(str::to_string), ..Style::default() };
        if let Some(properties) = child(node, "rPr") {
            run_properties(properties, &mut style);
        }
        if let Some(properties) = child(node, "pPr") {
            paragraph_properties(properties, &mut style);
        }
        styles.insert(id.to_string(), style);
    }
    styles
}

/// `style_id` and the styles it is based on, nearest first.
fn style_chain<'a>(styles: &'a HashMap<String, Style>, style_id: &str) -> Vec<&'a Style> {
    let mut chain = Vec::new();
    let mut current = styles.get(style_id);
    while let Some(style) = current {
        chain.push(style);
        if chain.len() > 16 {
            break;
        }
        current = style.based_on.as_deref().and_then(|parent| styles.get(parent));
    }
    chain
}

/// The first value `pick` finds going from the style up its `basedOn` chain.
fn from_chain<T>(styles: &HashMap<String, Style>, style_id: &str, pick: impl Fn(&Style) -> Option<T>) -> Option<T> {
    style_chain(styles, style_id).into_iter().find_map(pick)
}

fn heading_level_of_name(name: &str) -> Option<u8> {
    let name = name.trim().to_ascii_lowercase();
    if name == "title" {
        return Some(1);
    }
    let digits = name.strip_prefix("heading")?.trim();
    digits.parse::<u8>().ok().filter(|level| *level >= 1).map(|level| level.min(6))
}

// ---------------------------------------------------------------------------------------------------------------
// Numbering

#[derive(Default)]
struct Level {
    format: String,
    text: String,
    start: u32,
}

#[derive(Default)]
struct Numbering {
    /// numId -> (abstractNumId, level -> startOverride)
    nums: HashMap<String, (String, HashMap<u8, u32>)>,
    abstracts: HashMap<String, HashMap<u8, Level>>,
}

fn read_numbering(document: &Document<'_>) -> Numbering {
    let mut numbering = Numbering::default();
    for node in document.root_element().children() {
        match local(node) {
            "abstractNum" => {
                let Some(id) = attribute(node, "abstractNumId") else { continue };
                let mut levels = HashMap::new();
                for level in node.children().filter(|level| local(*level) == "lvl") {
                    let index = attribute(level, "ilvl").and_then(|value| value.parse::<u8>().ok()).unwrap_or(0);
                    levels.insert(index, Level {
                        format: child(level, "numFmt").and_then(|node| attribute(node, "val")).unwrap_or("decimal").to_string(),
                        text: child(level, "lvlText").and_then(|node| attribute(node, "val")).unwrap_or("").to_string(),
                        start: child(level, "start").and_then(|node| attribute(node, "val")).and_then(|value| value.parse().ok()).unwrap_or(1),
                    });
                }
                numbering.abstracts.insert(id.to_string(), levels);
            }
            "num" => {
                let Some(id) = attribute(node, "numId") else { continue };
                let Some(abstract_id) = child(node, "abstractNumId").and_then(|node| attribute(node, "val")) else { continue };
                let mut overrides = HashMap::new();
                for level in node.children().filter(|level| local(*level) == "lvlOverride") {
                    if let (Some(index), Some(start)) = (attribute(level, "ilvl").and_then(|value| value.parse::<u8>().ok()), child(level, "startOverride").and_then(|node| attribute(node, "val")).and_then(|value| value.parse::<u32>().ok())) {
                        overrides.insert(index, start);
                    }
                }
                numbering.nums.insert(id.to_string(), (abstract_id.to_string(), overrides));
            }
            _ => {}
        }
    }
    numbering
}

fn format_counter(format: &str, value: u32) -> String {
    match format {
        "lowerLetter" | "upperLetter" => {
            let base = if format == "lowerLetter" { b'a' } else { b'A' };
            let mut value = value.max(1) - 1;
            let mut letters = Vec::new();
            loop {
                letters.push(base + (value % 26) as u8);
                if value < 26 {
                    break;
                }
                value = value / 26 - 1;
            }
            letters.reverse();
            String::from_utf8(letters).unwrap_or_default()
        }
        "lowerRoman" | "upperRoman" => {
            let mut text = String::new();
            let mut rest = value.clamp(1, 3999);
            for (amount, glyph) in [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
                while rest >= amount {
                    text.push_str(glyph);
                    rest -= amount;
                }
            }
            if format == "upperRoman" {
                text.to_uppercase()
            } else {
                text
            }
        }
        "decimalZero" => format!("{value:02}"),
        _ => value.to_string(),
    }
}

/// What a list paragraph starts with.
enum Marker {
    Bullet,
    Label(String),
}

// ---------------------------------------------------------------------------------------------------------------
// Media

struct Media<'a> {
    read: &'a mut dyn FnMut(&str) -> Option<Vec<u8>>,
    dir: Option<&'a Path>,
    /// The folder of the main part inside the archive (`word`).
    base: &'a str,
    /// Archive path -> the Markdown destination written for it (or why it was not).
    written: HashMap<String, Result<String, String>>,
    count: usize,
}

/// FNV-1a over the bytes, for content-addressed file names (collisions are further guarded by the length).
fn content_hash(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn image_extension(bytes: &[u8], name: &str) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("jpg");
    }
    if bytes.starts_with(b"GIF8") {
        return Some("gif");
    }
    if bytes.starts_with(b"BM") && name.to_ascii_lowercase().ends_with(".bmp") {
        return Some("bmp");
    }
    if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        return Some("tiff");
    }
    None
}

/// Percent-encode what would end a Markdown destination early; the viewer decodes `%XX` in local paths.
fn encode_destination(path: &str) -> String {
    let mut encoded = String::with_capacity(path.len());
    for character in path.chars() {
        match character {
            ' ' | '(' | ')' | '[' | ']' | '%' | '<' | '>' | '\\' => encoded.push_str(&format!("%{:02X}", character as u32)),
            _ => encoded.push(character),
        }
    }
    encoded
}

impl Media<'_> {
    /// The destination for the image at `target` (a relationship target), or why there is none.
    fn destination(&mut self, target: &str) -> Result<String, String> {
        let name = normalize_part_path(self.base, target);
        if let Some(done) = self.written.get(&name) {
            return done.clone();
        }
        let result = self.extract(&name);
        self.written.insert(name, result.clone());
        result
    }

    fn extract(&mut self, name: &str) -> Result<String, String> {
        let Some(dir) = self.dir else { return Err("image".to_string()) };
        if self.count >= MAX_IMAGES {
            return Err("image".to_string());
        }
        let bytes = (self.read)(name).ok_or_else(|| "missing image".to_string())?;
        let Some(extension) = image_extension(&bytes, name) else {
            return Err("image in a format that cannot be shown".to_string());
        };
        self.count += 1;
        let file = dir.join(format!("{:016x}-{:x}.{extension}", content_hash(&bytes), bytes.len()));
        if !file.is_file() {
            std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
            let temporary = dir.join(format!(".{:016x}.{}.tmp", content_hash(&bytes), std::process::id()));
            std::fs::write(&temporary, &bytes).map_err(|error| error.to_string())?;
            if std::fs::rename(&temporary, &file).is_err() {
                let _ = std::fs::remove_file(&temporary);
                if !file.is_file() {
                    return Err("image could not be saved".to_string());
                }
            }
        }
        Ok(encode_destination(&file.to_string_lossy()))
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Conversion state

struct Context<'a> {
    styles: HashMap<String, Style>,
    numbering: Numbering,
    rels: HashMap<String, Relationship>,
    comments: HashMap<String, String>,
    media: Media<'a>,
    /// (kind, id) -> the `[^n]` number. Footnotes and endnotes share one numbering.
    note_labels: HashMap<(bool, String), usize>,
    note_order: Vec<(usize, bool, String)>,
    /// abstractNumId -> the current counter of each of the nine levels.
    counters: HashMap<String, [Option<u32>; 9]>,
    used_nums: HashSet<String>,
    pending_starts: HashMap<(String, u8), u32>,
    /// Rendering a comment or note body: no images and no further note references.
    in_note: bool,
}

impl Context<'_> {
    fn note_label(&mut self, endnote: bool, id: &str) -> usize {
        if let Some(label) = self.note_labels.get(&(endnote, id.to_string())) {
            return *label;
        }
        let label = self.note_labels.len() + 1;
        self.note_labels.insert((endnote, id.to_string()), label);
        self.note_order.push((label, endnote, id.to_string()));
        label
    }

    /// The marker of the list item at `level` of list `num_id`, advancing its counters.
    fn next_marker(&mut self, num_id: &str, level: u8) -> Option<Marker> {
        if num_id == "0" {
            return None;
        }
        let level = level.min(8);
        let (abstract_id, overrides) = self.numbering.nums.get(num_id)?.clone();
        let levels = self.numbering.abstracts.get(&abstract_id)?;
        let definition = levels.get(&level);
        if self.used_nums.insert(num_id.to_string()) {
            for (index, start) in overrides {
                self.pending_starts.insert((abstract_id.clone(), index), start);
                self.counters.entry(abstract_id.clone()).or_default()[usize::from(index.min(8))] = None;
            }
        }
        let Some(definition) = definition else { return Some(Marker::Bullet) };
        if definition.format == "bullet" || definition.format == "none" {
            return Some(Marker::Bullet);
        }
        let counters = self.counters.entry(abstract_id.clone()).or_default();
        let next = match counters[usize::from(level)] {
            Some(value) => value + 1,
            None => self.pending_starts.remove(&(abstract_id.clone(), level)).unwrap_or(definition.start),
        };
        counters[usize::from(level)] = Some(next);
        for deeper in counters.iter_mut().skip(usize::from(level) + 1) {
            *deeper = None;
        }
        let snapshot = *counters;
        let mut label = String::new();
        let mut characters = definition.text.chars().peekable();
        while let Some(character) = characters.next() {
            if character == '%' {
                if let Some(digit) = characters.peek().and_then(|digit| digit.to_digit(10)).filter(|digit| (1..=9).contains(digit)) {
                    characters.next();
                    let index = (digit - 1) as u8;
                    let referenced = levels.get(&index);
                    let value = snapshot[usize::from(index)].unwrap_or_else(|| referenced.map_or(1, |level| level.start));
                    label.push_str(&format_counter(referenced.map_or("decimal", |level| level.format.as_str()), value));
                    continue;
                }
            }
            label.push(character);
        }
        let label = label.trim().to_string();
        Some(Marker::Label(if label.is_empty() { format!("{}.", format_counter(&definition.format, next)) } else { label }))
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Format {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
}

enum Piece {
    Text { text: String, format: Format, link: Option<Rc<str>> },
    Break,
    PageBreak,
    Image(String),
    /// A display equation, as `$$...$$`.
    Display(String),
    Note(usize),
    CommentStart(String),
    CommentEnd(String),
}

#[derive(Default)]
struct InlineState {
    link: Option<Rc<str>>,
    fields: Vec<Field>,
    /// Emphasis inherited from the paragraph style.
    base: Format,
    /// Headings drop all emphasis.
    plain: bool,
}

struct Field {
    instruction: String,
    in_result: bool,
    outer_link: Option<Rc<str>>,
    set_link: bool,
}

/// A link target the viewer may open: web and mail only. Anything else (`file:`, app URL schemes) stays text.
fn safe_url(url: &str) -> Option<String> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    if !["http://", "https://", "mailto:", "tel:"].iter().any(|scheme| lower.starts_with(scheme)) || url.chars().any(char::is_control) {
        return None;
    }
    Some(url.replace(' ', "%20").replace('(', "%28").replace(')', "%29").replace('<', "%3C").replace('>', "%3E"))
}

fn field_url(instruction: &str) -> Option<Rc<str>> {
    let rest = instruction.trim().strip_prefix("HYPERLINK").or_else(|| instruction.trim().strip_prefix("hyperlink"))?.trim();
    let url = if let Some(quoted) = rest.strip_prefix('"') { quoted.split('"').next()? } else { rest.split_whitespace().next()? };
    safe_url(url).map(Rc::from)
}

// ---------------------------------------------------------------------------------------------------------------
// Inline content

fn effective_format(context: &Context<'_>, run: Node<'_, '_>, state: &InlineState) -> Format {
    if state.plain {
        return Format::default();
    }
    let mut format = state.base;
    let mut apply = |style: &Style| {
        format.bold = style.bold.unwrap_or(format.bold);
        format.italic = style.italic.unwrap_or(format.italic);
        format.strike = style.strike.unwrap_or(format.strike);
        format.code = style.code.unwrap_or(format.code);
    };
    if let Some(properties) = child(run, "rPr") {
        if let Some(style_id) = child(properties, "rStyle").and_then(|node| attribute(node, "val")) {
            for style in style_chain(&context.styles, style_id).into_iter().rev() {
                apply(style);
            }
        }
        let mut direct = Style::default();
        run_properties(properties, &mut direct);
        apply(&direct);
    }
    format
}

/// Append the inline content of `node` (a paragraph, hyperlink, ...) to `out`.
fn inline(context: &mut Context<'_>, node: Node<'_, '_>, state: &mut InlineState, out: &mut Vec<Piece>) {
    for element in node.children().filter(|child| child.is_element()) {
        match local(element) {
            "r" => run(context, element, state, out),
            "hyperlink" => {
                let url = rel_attribute(element, "id").and_then(|id| context.rels.get(id)).filter(|relationship| relationship.external).and_then(|relationship| safe_url(&relationship.target)).map(Rc::from);
                let url = url.or_else(|| state.link.clone());
                let outer = std::mem::replace(&mut state.link, url);
                inline(context, element, state, out);
                state.link = outer;
            }
            "fldSimple" => {
                let url = attribute(element, "instr").and_then(field_url);
                let url = url.or_else(|| state.link.clone());
                let outer = std::mem::replace(&mut state.link, url);
                inline(context, element, state, out);
                state.link = outer;
            }
            "ins" | "smartTag" | "customXml" | "moveTo" | "bdo" | "dir" => inline(context, element, state, out),
            "sdt" => {
                if let Some(content) = child(element, "sdtContent") {
                    inline(context, content, state, out);
                }
            }
            "commentRangeStart" => {
                if let Some(id) = attribute(element, "id") {
                    out.push(Piece::CommentStart(id.to_string()));
                }
            }
            "commentRangeEnd" => {
                if let Some(id) = attribute(element, "id") {
                    out.push(Piece::CommentEnd(id.to_string()));
                }
            }
            _ => {
                if element.tag_name().namespace() == Some(M_NS) {
                    match element.tag_name().name() {
                        "oMathPara" => {
                            for equation in element.children().filter(|node| math_name(*node) == "oMath") {
                                let latex = omml(equation);
                                if !latex.trim().is_empty() {
                                    out.push(Piece::Display(format!("$${}$$", latex.trim())));
                                }
                            }
                        }
                        "oMath" => {
                            let latex = omml(element);
                            if !latex.trim().is_empty() {
                                out.push(Piece::Text { text: format!("${}$", latex.trim()), format: Format::default(), link: None });
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

fn clean_text(text: &str) -> String {
    text.chars().filter(|character| !character.is_control() || *character == '\t').map(|character| if character == '\t' { ' ' } else { character }).collect()
}

fn run(context: &mut Context<'_>, run: Node<'_, '_>, state: &mut InlineState, out: &mut Vec<Piece>) {
    if child(run, "rPr").is_some_and(|properties| toggle(properties, "vanish") == Some(true)) {
        return;
    }
    let format = effective_format(context, run, state);
    run_children(context, run, format, state, out);
}

fn run_children(context: &mut Context<'_>, parent: Node<'_, '_>, format: Format, state: &mut InlineState, out: &mut Vec<Piece>) {
    for element in parent.children().filter(|child| child.is_element()) {
        let in_instruction = state.fields.last().is_some_and(|field| !field.in_result);
        match local(element) {
            "t" if !in_instruction => {
                let text = clean_text(element.text().unwrap_or(""));
                if !text.is_empty() {
                    out.push(Piece::Text { text, format, link: state.link.clone() });
                }
            }
            "tab" | "ptab" if !in_instruction => out.push(Piece::Text { text: " ".to_string(), format: Format::default(), link: state.link.clone() }),
            "noBreakHyphen" => out.push(Piece::Text { text: "-".to_string(), format, link: state.link.clone() }),
            "br" => match attribute(element, "type") {
                Some("page") => out.push(Piece::PageBreak),
                Some("column") => {}
                _ => out.push(Piece::Break),
            },
            "cr" => out.push(Piece::Break),
            "footnoteReference" | "endnoteReference" => {
                if !context.in_note {
                    if let Some(id) = attribute(element, "id") {
                        let label = context.note_label(local(element) == "endnoteReference", id);
                        out.push(Piece::Note(label));
                    }
                }
            }
            "instrText" => {
                if let Some(field) = state.fields.last_mut() {
                    if !field.in_result {
                        field.instruction.push_str(element.text().unwrap_or(""));
                    }
                }
            }
            "fldChar" => match attribute(element, "fldCharType") {
                Some("begin") => state.fields.push(Field { instruction: String::new(), in_result: false, outer_link: state.link.clone(), set_link: false }),
                Some("separate") => {
                    if let Some(field) = state.fields.last_mut() {
                        field.in_result = true;
                        if let Some(url) = field_url(&field.instruction) {
                            field.set_link = true;
                            state.link = Some(url);
                        }
                    }
                }
                Some("end") => {
                    if let Some(field) = state.fields.pop() {
                        if field.set_link {
                            state.link = field.outer_link;
                        }
                    }
                }
                _ => {}
            },
            "drawing" | "pict" | "object" if !context.in_note => {
                let mut alt = String::new();
                scan_drawing(context, element, &mut alt, out, state);
            }
            _ => {
                if any_local(element) == "AlternateContent" {
                    let choice = element.children().find(|node| any_local(*node) == "Choice").or_else(|| element.children().find(|node| any_local(*node) == "Fallback"));
                    if let Some(choice) = choice {
                        run_children(context, choice, format, state, out);
                    }
                }
            }
        }
    }
}

/// Find the images and text boxes inside a drawing. Text boxes are queued on `out` as a [`Piece::Image`]-free
/// side channel through `context`; here they only contribute their paragraphs as plain pieces after the image.
fn scan_drawing(context: &mut Context<'_>, node: Node<'_, '_>, alt: &mut String, out: &mut Vec<Piece>, state: &mut InlineState) {
    for element in node.children().filter(|child| child.is_element()) {
        match any_local(element) {
            "Fallback" => {}
            "AlternateContent" => {
                let choice = element.children().find(|node| any_local(*node) == "Choice").or_else(|| element.children().find(|node| any_local(*node) == "Fallback"));
                if let Some(choice) = choice {
                    scan_drawing(context, choice, alt, out, state);
                }
            }
            "docPr" => {
                if alt.is_empty() {
                    *alt = element.attribute("descr").filter(|text| !text.trim().is_empty()).or_else(|| element.attribute("name")).unwrap_or("").to_string();
                }
                scan_drawing(context, element, alt, out, state);
            }
            "blip" | "imagedata" => {
                let description = clean_alt(alt);
                let embedded = rel_attribute(element, "embed").or_else(|| rel_attribute(element, "id"));
                let linked = rel_attribute(element, "link");
                let piece = match (embedded.and_then(|id| context.rels.get(id)), linked) {
                    (Some(relationship), _) if !relationship.external => match context.media.destination(&relationship.target) {
                        Ok(path) => Piece::Image(format!("![{description}]({path})")),
                        Err(reason) => Piece::Text { text: format!("[{}: {description}]", if reason == "image" { "image" } else { reason.as_str() }), format: Format::default(), link: None },
                    },
                    (None, Some(_)) => Piece::Text { text: format!("[linked image: {description}]"), format: Format::default(), link: None },
                    _ => Piece::Text { text: format!("[image: {description}]"), format: Format::default(), link: None },
                };
                out.push(piece);
            }
            "txbxContent" => {
                // Text box paragraphs read as their own lines after the anchoring text.
                let mut lines = Vec::new();
                for paragraph in element.children().filter(|node| local(*node) == "p") {
                    let line = plain_line(context, paragraph);
                    if !line.is_empty() {
                        lines.push(line);
                    }
                }
                if !lines.is_empty() {
                    out.push(Piece::Break);
                    out.push(Piece::Text { text: lines.join("\n"), format: Format::default(), link: state.link.clone() });
                }
            }
            _ => scan_drawing(context, element, alt, out, state),
        }
    }
}

/// One paragraph as a single line of Markdown (comments, notes and text boxes: no images, no breaks).
fn plain_line(context: &mut Context<'_>, paragraph: Node<'_, '_>) -> String {
    let mut state = InlineState::default();
    let mut pieces = Vec::new();
    inline(context, paragraph, &mut state, &mut pieces);
    pieces.retain(|piece| matches!(piece, Piece::Text { .. } | Piece::Break));
    render_pieces(&pieces, &HashMap::new()).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clean_alt(alt: &str) -> String {
    alt.chars().filter(|character| !matches!(character, '[' | ']' | '(' | ')' | '\n' | '\r') && !character.is_control()).collect::<String>().trim().to_string()
}

// ---------------------------------------------------------------------------------------------------------------
// Equations (Office Math, `m:` elements) to LaTeX. doxx converts the same constructs (fractions and binomials,
// scripts, radicals, n-ary operators, delimiters, functions, Greek letters) by scanning the XML text; this walks
// the tree instead and adds accents, bars, limits, matrices and equation arrays.

fn math_name<'a>(node: Node<'a, '_>) -> &'a str {
    if node.is_element() && node.tag_name().namespace() == Some(M_NS) {
        node.tag_name().name()
    } else {
        ""
    }
}

fn math_child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|child| math_name(*child) == name)
}

/// The `m:val` of `node/<property>/<name>` (`m:fPr/m:type`).
fn math_attribute<'a>(node: Node<'a, '_>, property: &str, name: &str) -> Option<&'a str> {
    let properties = math_child(node, property)?;
    math_child(properties, name)?.attribute((M_NS, "val"))
}

/// The LaTeX of the children of `node` (an argument such as `m:e` or `m:num`), in order.
fn math_children(node: Node<'_, '_>) -> String {
    node.children().map(omml).collect()
}

fn math_argument(node: Node<'_, '_>, name: &str) -> String {
    math_child(node, name).map(math_children).unwrap_or_default()
}

fn latex_symbol(character: char) -> Option<&'static str> {
    Some(match character {
        'α' => "\\alpha ",
        'β' => "\\beta ",
        'γ' => "\\gamma ",
        'δ' => "\\delta ",
        'ε' => "\\epsilon ",
        'ζ' => "\\zeta ",
        'η' => "\\eta ",
        'θ' => "\\theta ",
        'ι' => "\\iota ",
        'κ' => "\\kappa ",
        'λ' => "\\lambda ",
        'μ' => "\\mu ",
        'ν' => "\\nu ",
        'ξ' => "\\xi ",
        'π' => "\\pi ",
        'ρ' => "\\rho ",
        'σ' => "\\sigma ",
        'τ' => "\\tau ",
        'υ' => "\\upsilon ",
        'φ' => "\\phi ",
        'χ' => "\\chi ",
        'ψ' => "\\psi ",
        'ω' => "\\omega ",
        'Γ' => "\\Gamma ",
        'Δ' => "\\Delta ",
        'Θ' => "\\Theta ",
        'Λ' => "\\Lambda ",
        'Ξ' => "\\Xi ",
        'Π' => "\\Pi ",
        'Σ' => "\\Sigma ",
        'Φ' => "\\Phi ",
        'Ψ' => "\\Psi ",
        'Ω' => "\\Omega ",
        '∞' => "\\infty ",
        '±' => "\\pm ",
        '∓' => "\\mp ",
        '×' => "\\times ",
        '÷' => "\\div ",
        '·' | '⋅' => "\\cdot ",
        '≤' => "\\leq ",
        '≥' => "\\geq ",
        '≠' => "\\neq ",
        '≈' => "\\approx ",
        '≡' => "\\equiv ",
        '∝' => "\\propto ",
        '∈' => "\\in ",
        '∉' => "\\notin ",
        '⊂' => "\\subset ",
        '⊃' => "\\supset ",
        '⊆' => "\\subseteq ",
        '⊇' => "\\supseteq ",
        '∪' => "\\cup ",
        '∩' => "\\cap ",
        '∅' => "\\emptyset ",
        '∂' => "\\partial ",
        '∇' => "\\nabla ",
        '→' => "\\rightarrow ",
        '←' => "\\leftarrow ",
        '⇒' => "\\Rightarrow ",
        '⇔' => "\\Leftrightarrow ",
        '↔' => "\\leftrightarrow ",
        '∀' => "\\forall ",
        '∃' => "\\exists ",
        '¬' => "\\neg ",
        '∧' => "\\wedge ",
        '∨' => "\\vee ",
        '…' => "\\ldots ",
        '⋯' => "\\cdots ",
        '∑' => "\\sum ",
        '∏' => "\\prod ",
        '∫' => "\\int ",
        '√' => "\\sqrt ",
        '°' => "^\\circ ",
        '%' => "\\% ",
        '#' => "\\# ",
        '&' => "\\& ",
        '$' => "\\$ ",
        '_' => "\\_ ",
        '{' => "\\{ ",
        '}' => "\\} ",
        _ => return None,
    })
}

fn latex_delimiter(delimiter: &str) -> String {
    match delimiter {
        "" => ".".to_string(),
        "{" => "\\{".to_string(),
        "}" => "\\}".to_string(),
        "〈" | "⟨" => "\\langle".to_string(),
        "〉" | "⟩" => "\\rangle".to_string(),
        "⌊" => "\\lfloor".to_string(),
        "⌋" => "\\rfloor".to_string(),
        "⌈" => "\\lceil".to_string(),
        "⌉" => "\\rceil".to_string(),
        "‖" => "\\|".to_string(),
        other => other.to_string(),
    }
}

/// The LaTeX of an Office Math element.
fn omml(node: Node<'_, '_>) -> String {
    match math_name(node) {
        "r" => {
            let text: String = node.children().filter(|child| math_name(*child) == "t").filter_map(|text| text.text()).collect();
            text.chars().map(|character| latex_symbol(character).map_or_else(|| character.to_string(), str::to_string)).collect()
        }
        "f" => {
            let (numerator, denominator) = (math_argument(node, "num"), math_argument(node, "den"));
            if math_attribute(node, "fPr", "type") == Some("noBar") {
                format!("{{{{{numerator}}} \\atop {{{denominator}}}}}")
            } else {
                format!("\\frac{{{numerator}}}{{{denominator}}}")
            }
        }
        "sSup" => format!("{{{}}}^{{{}}}", math_argument(node, "e"), math_argument(node, "sup")),
        "sSub" => format!("{{{}}}_{{{}}}", math_argument(node, "e"), math_argument(node, "sub")),
        "sSubSup" => format!("{{{}}}_{{{}}}^{{{}}}", math_argument(node, "e"), math_argument(node, "sub"), math_argument(node, "sup")),
        "sPre" => format!("{{}}_{{{}}}^{{{}}}{{{}}}", math_argument(node, "sub"), math_argument(node, "sup"), math_argument(node, "e")),
        "rad" => {
            let degree = math_argument(node, "deg");
            let degree = degree.trim();
            let hidden = math_attribute(node, "radPr", "degHide").is_some_and(|value| value != "0" && value != "false");
            if degree.is_empty() || degree == "2" || hidden {
                format!("\\sqrt{{{}}}", math_argument(node, "e"))
            } else {
                format!("\\sqrt[{degree}]{{{}}}", math_argument(node, "e"))
            }
        }
        "nary" => {
            let operator = match math_attribute(node, "naryPr", "chr") {
                Some("∑") => "\\sum ",
                Some("∏") => "\\prod ",
                Some("∐") => "\\coprod ",
                Some("∬") => "\\iint ",
                Some("∭") => "\\iiint ",
                Some("∮") => "\\oint ",
                Some("⋃") => "\\bigcup ",
                Some("⋂") => "\\bigcap ",
                Some("⋁") => "\\bigvee ",
                Some("⋀") => "\\bigwedge ",
                _ => "\\int ",
            };
            let (lower, upper) = (math_argument(node, "sub"), math_argument(node, "sup"));
            let mut text = operator.to_string();
            if !lower.trim().is_empty() {
                text.push_str(&format!("_{{{lower}}}"));
            }
            if !upper.trim().is_empty() {
                text.push_str(&format!("^{{{upper}}}"));
            }
            format!("{text} {}", math_argument(node, "e"))
        }
        "d" => {
            let open = latex_delimiter(math_attribute(node, "dPr", "begChr").unwrap_or("("));
            let close = latex_delimiter(math_attribute(node, "dPr", "endChr").unwrap_or(")"));
            let separator = math_attribute(node, "dPr", "sepChr").unwrap_or("|");
            let arguments: Vec<String> = node.children().filter(|child| math_name(*child) == "e").map(math_children).collect();
            format!("\\left{open} {} \\right{close}", arguments.join(&format!(" {separator} ")))
        }
        "func" => {
            let name = math_argument(node, "fName");
            let name = name.trim();
            let known = ["sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh", "log", "ln", "lg", "exp", "lim", "max", "min", "det", "gcd", "sup", "inf", "arg", "deg", "dim", "ker"];
            let command = if known.contains(&name) {
                format!("\\{name} ")
            } else if name.contains('\\') || name.contains('{') {
                format!("{name} ")
            } else {
                format!("\\operatorname{{{name}}} ")
            };
            format!("{command}{}", math_argument(node, "e"))
        }
        "acc" => {
            let command = match math_attribute(node, "accPr", "chr") {
                Some("\u{0304}" | "\u{0305}" | "¯") => "bar",
                Some("\u{20D7}" | "→") => "vec",
                Some("\u{0303}" | "~") => "tilde",
                Some("\u{0307}") => "dot",
                Some("\u{0308}") => "ddot",
                _ => "hat",
            };
            format!("\\{command}{{{}}}", math_argument(node, "e"))
        }
        "bar" => {
            let command = if math_attribute(node, "barPr", "pos") == Some("bot") { "underline" } else { "overline" };
            format!("\\{command}{{{}}}", math_argument(node, "e"))
        }
        "limLow" => {
            let base = math_argument(node, "e");
            if matches!(base.trim(), "lim" | "\\lim") {
                format!("\\lim_{{{}}}", math_argument(node, "lim"))
            } else {
                format!("\\underset{{{}}}{{{base}}}", math_argument(node, "lim"))
            }
        }
        "limUpp" => format!("\\overset{{{}}}{{{}}}", math_argument(node, "lim"), math_argument(node, "e")),
        "m" => {
            let rows: Vec<String> = node.children().filter(|child| math_name(*child) == "mr").map(|row| row.children().filter(|cell| math_name(*cell) == "e").map(math_children).collect::<Vec<_>>().join(" & ")).collect();
            format!("\\begin{{matrix}} {} \\end{{matrix}}", rows.join(" \\\\ "))
        }
        "eqArr" => {
            let rows: Vec<String> = node.children().filter(|child| math_name(*child) == "e").map(math_children).collect();
            format!("\\begin{{aligned}} {} \\end{{aligned}}", rows.join(" \\\\ "))
        }
        "oMath" | "e" | "num" | "den" | "sup" | "sub" | "lim" | "deg" | "fName" | "box" | "borderBox" | "phant" | "groupChr" => math_children(node),
        _ => String::new(),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Rendering inline pieces

fn emphasise(text: &str, format: Format) -> String {
    let core = text.trim();
    if core.is_empty() {
        return text.to_string();
    }
    let start = &text[..text.len() - text.trim_start().len()];
    let end = &text[text.trim_end().len()..];
    let wrapped = if format.code {
        if core.contains('`') {
            format!("`` {core} ``")
        } else {
            format!("`{core}`")
        }
    } else {
        let mark = match (format.bold, format.italic) {
            (true, true) => "***",
            (true, false) => "**",
            (false, true) => "*",
            (false, false) => "",
        };
        let strike = if format.strike { "~~" } else { "" };
        format!("{strike}{mark}{core}{mark}{strike}")
    };
    format!("{start}{wrapped}{end}")
}

/// Render text, notes and breaks (no comments) to Markdown.
fn render_runs(pieces: &[&Piece]) -> String {
    let mut output = String::new();
    let mut index = 0;
    while index < pieces.len() {
        match pieces[index] {
            Piece::Text { link, .. } => {
                // One link (or no link) spans every following text piece that shares it.
                let mut end = index;
                while end < pieces.len() && matches!(pieces[end], Piece::Text { link: next, .. } if next.as_deref() == link.as_deref()) {
                    end += 1;
                }
                let mut inner = String::new();
                let mut run_start = index;
                while run_start < end {
                    let Piece::Text { format, .. } = pieces[run_start] else { break };
                    let mut run_end = run_start;
                    let mut text = String::new();
                    while run_end < end {
                        let Piece::Text { text: more, format: same, .. } = pieces[run_end] else { break };
                        if same != format {
                            break;
                        }
                        text.push_str(more);
                        run_end += 1;
                    }
                    inner.push_str(&emphasise(&text, *format));
                    run_start = run_end;
                }
                match link {
                    Some(url) if !inner.trim().is_empty() => {
                        let start = &inner[..inner.len() - inner.trim_start().len()];
                        let end_ws = &inner[inner.trim_end().len()..];
                        output.push_str(&format!("{start}[{}]({url}){end_ws}", inner.trim().replace('\n', " ")));
                    }
                    _ => output.push_str(&inner),
                }
                index = end;
            }
            Piece::Break => {
                output.push('\n');
                index += 1;
            }
            Piece::Note(label) => {
                output.push_str(&format!("[^{label}]"));
                index += 1;
            }
            _ => index += 1,
        }
    }
    output
}

/// Render a paragraph's pieces (images and page breaks already split out), turning comment ranges into
/// `==highlight==%%comment%%`.
fn render_pieces(pieces: &[Piece], comments: &HashMap<String, String>) -> String {
    let mut output = String::new();
    let mut plain: Vec<&Piece> = Vec::new();
    let mut open: Option<(String, Vec<&Piece>, Vec<String>)> = None;
    fn close(open: Option<(String, Vec<&Piece>, Vec<String>)>, comments: &HashMap<String, String>, output: &mut String) {
        let Some((id, inside, nested)) = open else { return };
        let rendered = render_runs(&inside);
        let mut notes: Vec<&str> = Vec::new();
        for key in std::iter::once(&id).chain(nested.iter()) {
            if let Some(text) = comments.get(key).filter(|text| !text.trim().is_empty()) {
                notes.push(text.as_str());
            }
        }
        let comment = notes.join(" / ");
        if rendered.trim().is_empty() || comment.is_empty() {
            output.push_str(&rendered);
            return;
        }
        let lines: Vec<&str> = rendered.split('\n').collect();
        let last = lines.iter().rposition(|line| !line.trim().is_empty()).unwrap_or(0);
        for (number, line) in lines.iter().enumerate() {
            if number > 0 {
                output.push('\n');
            }
            if line.trim().is_empty() {
                continue;
            }
            let start = &line[..line.len() - line.trim_start().len()];
            let end = &line[line.trim_end().len()..];
            output.push_str(&format!("{start}=={}=={}{end}", line.trim(), if number == last { format!("%%{comment}%%") } else { String::new() }));
        }
    }
    for piece in pieces.iter() {
        match piece {
            Piece::CommentStart(id) => match &mut open {
                None => {
                    output.push_str(&render_runs(&plain));
                    plain.clear();
                    open = Some((id.clone(), Vec::new(), Vec::new()));
                }
                Some((_, _, nested)) => nested.push(id.clone()),
            },
            Piece::CommentEnd(id) => {
                if open.as_ref().is_some_and(|(open_id, _, _)| open_id == id) {
                    close(open.take(), comments, &mut output);
                }
            }
            other => match &mut open {
                Some((_, inside, _)) => inside.push(other),
                None => plain.push(other),
            },
        }
    }
    close(open.take(), comments, &mut output);
    output.push_str(&render_runs(&plain));
    output
}

// ---------------------------------------------------------------------------------------------------------------
// Blocks

enum Block {
    Heading(u8, String),
    Paragraph(String),
    /// A complete list item, indentation and marker included.
    Item(String),
    Quote(String),
    Code(String),
    Table(Vec<Vec<String>>),
    Image(String),
    Rule,
}

/// A line that Markdown would take for a block of its own (heading, quote, fence, table, display math, rule).
fn needs_neutralising(line: &str) -> bool {
    let trimmed = line.trim_start();
    super::markdown::heading(trimmed).is_some()
        || super::markdown::fence_marker(trimmed).is_some()
        || super::markdown::display_math_opening(trimmed).is_some()
        || trimmed.starts_with(['>', '|'])
        || trimmed.starts_with("$$")
        || trimmed.starts_with("\\[")
        || trimmed.to_ascii_lowercase().starts_with("<details")
        || (trimmed.len() >= 3 && trimmed.chars().all(|character| matches!(character, '-' | '*' | '_' | '=' | ' ')) && trimmed.chars().filter(|character| *character != ' ').count() >= 3)
}

fn neutralise(text: String) -> String {
    text.split('\n').map(|line| if needs_neutralising(line) { format!("\u{200b}{line}") } else { line.to_string() }).collect::<Vec<_>>().join("\n")
}

fn paragraph_blocks(context: &mut Context<'_>, paragraph: Node<'_, '_>, out: &mut Vec<Block>) {
    let properties = child(paragraph, "pPr");
    let style_id = properties.and_then(|properties| child(properties, "pStyle")).and_then(|node| attribute(node, "val")).unwrap_or("").to_string();
    let style_name = from_chain(&context.styles, &style_id, |style| Some(style.name.clone())).unwrap_or_default();
    let mut direct = Style::default();
    if let Some(properties) = properties {
        paragraph_properties(properties, &mut direct);
    }
    let heading = style_chain(&context.styles, &style_id).into_iter().find_map(|style| heading_level_of_name(&style.name)).or_else(|| {
        let level = direct.outline.or_else(|| from_chain(&context.styles, &style_id, |style| style.outline))?;
        (level <= 5).then_some(level + 1)
    });
    let lowered = style_name.to_ascii_lowercase();
    let compact = lowered.replace([' ', '-'], "");
    let is_code = heading.is_none() && (compact.contains("sourcecode") || compact.contains("verbatim") || compact == "code" || compact == "codeblock" || compact == "htmlpreformatted" || compact == "plaintext");
    let is_quote = heading.is_none() && !is_code && matches!(compact.as_str(), "quote" | "intensequote" | "blocktext" | "blockquote");
    let numbering = direct.numbering.clone().or_else(|| from_chain(&context.styles, &style_id, |style| style.numbering.clone()));
    let marker = if is_code { None } else { numbering.and_then(|(id, level)| context.next_marker(&id, level)) };

    let mut state = InlineState { plain: heading.is_some(), ..InlineState::default() };
    if heading.is_none() {
        for style in style_chain(&context.styles, &style_id).into_iter().rev() {
            state.base = Format { bold: style.bold.unwrap_or(state.base.bold), italic: style.italic.unwrap_or(state.base.italic), strike: style.strike.unwrap_or(state.base.strike), code: style.code.unwrap_or(state.base.code) };
        }
    }
    if properties.and_then(|properties| toggle(properties, "pageBreakBefore")) == Some(true) {
        out.push(Block::Rule);
    }
    let mut pieces = Vec::new();
    inline(context, paragraph, &mut state, &mut pieces);

    let level = direct.numbering.as_ref().map_or_else(|| from_chain(&context.styles, &style_id, |style| style.numbering.clone()).map_or(0, |(_, level)| level), |(_, level)| *level);
    let indent = if marker.is_some() { "  ".repeat(usize::from(level.min(8))) } else { String::new() };
    let mut first_text = true;
    let mut segment: Vec<Piece> = Vec::new();
    let flush = |context: &Context<'_>, segment: &mut Vec<Piece>, out: &mut Vec<Block>, first_text: &mut bool| {
        if segment.is_empty() {
            return;
        }
        let taken = std::mem::take(segment);
        let text = render_pieces(&taken, &context.comments);
        let text = text.trim_matches([' ', '\n']).to_string();
        let text = text.split('\n').map(str::trim_end).collect::<Vec<_>>().join("\n");
        if text.trim().is_empty() {
            return;
        }
        let block = if let Some(level) = heading {
            let label = match (&marker, *first_text) {
                (Some(Marker::Label(label)), true) => format!("{label} "),
                _ => String::new(),
            };
            Block::Heading(level, format!("{label}{}", text.replace('\n', " ")))
        } else if is_code {
            Block::Code(text)
        } else if let Some(marker) = &marker {
            let (prefix, width) = if *first_text {
                match marker {
                    Marker::Bullet => (format!("{indent}- "), indent.len() + 2),
                    Marker::Label(label) => (format!("{indent}{label} "), indent.len() + label.chars().count() + 1),
                }
            } else {
                (" ".repeat(indent.len() + 2), indent.len() + 2)
            };
            let continuation = " ".repeat(width);
            Block::Item(format!("{prefix}{}", text.replace('\n', &format!("\n{continuation}"))))
        } else if is_quote {
            Block::Quote(text)
        } else {
            Block::Paragraph(neutralise(text))
        };
        *first_text = false;
        out.push(block);
    };
    for piece in pieces {
        match piece {
            Piece::Image(markdown) => {
                flush(context, &mut segment, out, &mut first_text);
                out.push(Block::Image(format!("{indent}{markdown}")));
            }
            Piece::PageBreak => {
                flush(context, &mut segment, out, &mut first_text);
                out.push(Block::Rule);
            }
            Piece::Display(math) => {
                flush(context, &mut segment, out, &mut first_text);
                out.push(Block::Paragraph(math));
            }
            other => segment.push(other),
        }
    }
    flush(context, &mut segment, out, &mut first_text);
    // A section break (other than a continuous one) ends the page.
    if let Some(section) = properties.and_then(|properties| child(properties, "sectPr")) {
        if child(section, "type").and_then(|node| attribute(node, "val")) != Some("continuous") {
            out.push(Block::Rule);
        }
    }
}

fn walk_blocks(context: &mut Context<'_>, parent: Node<'_, '_>, out: &mut Vec<Block>) {
    for element in parent.children().filter(|child| child.is_element()) {
        match local(element) {
            "p" => paragraph_blocks(context, element, out),
            "tbl" => {
                let rows = table_rows(context, element);
                if !rows.is_empty() {
                    out.push(Block::Table(rows));
                }
            }
            "sdt" => {
                if let Some(content) = child(element, "sdtContent") {
                    walk_blocks(context, content, out);
                }
            }
            "ins" | "customXml" | "moveTo" => walk_blocks(context, element, out),
            _ => {}
        }
    }
}

fn cell_text(blocks: &[Block]) -> String {
    let mut parts = Vec::new();
    for block in blocks {
        match block {
            Block::Heading(_, text) | Block::Paragraph(text) | Block::Quote(text) | Block::Code(text) => parts.push(text.replace('\u{200b}', "")),
            Block::Item(text) => parts.push(match text.trim_start().strip_prefix("- ") {
                Some(rest) => format!("• {rest}"),
                None => text.trim_start().to_string(),
            }),
            Block::Image(markdown) => parts.push(markdown.trim().to_string()),
            Block::Table(rows) => parts.push(rows.iter().map(|row| row.join(" ¦ ")).collect::<Vec<_>>().join("<br>")),
            Block::Rule => {}
        }
    }
    parts.join("<br>").replace('|', "¦").replace('\n', "<br>")
}

fn table_rows(context: &mut Context<'_>, table: Node<'_, '_>) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    for row in table.children().filter(|node| local(*node) == "tr") {
        let mut cells = Vec::new();
        for cell in row.children().filter(|node| local(*node) == "tc") {
            let properties = child(cell, "tcPr");
            let span = properties.and_then(|properties| child(properties, "gridSpan")).and_then(|node| attribute(node, "val")).and_then(|value| value.parse::<usize>().ok()).unwrap_or(1).clamp(1, 64);
            let continued = properties.and_then(|properties| child(properties, "vMerge")).is_some_and(|merge| attribute(merge, "val") != Some("restart"));
            let mut blocks = Vec::new();
            walk_blocks(context, cell, &mut blocks);
            cells.push(if continued { String::new() } else { cell_text(&blocks) });
            cells.extend(std::iter::repeat_n(String::new(), span - 1));
        }
        rows.push(cells);
    }
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    for row in &mut rows {
        row.resize(width, String::new());
    }
    if width == 0 {
        rows.clear();
    }
    rows
}

fn table_markdown(rows: &[Vec<String>]) -> String {
    let line = |row: &Vec<String>| format!("| {} |", row.iter().map(|cell| if cell.is_empty() { " ".to_string() } else { cell.clone() }).collect::<Vec<_>>().join(" | "));
    let mut lines = vec![line(&rows[0]), format!("|{}|", vec!["---"; rows[0].len()].join("|"))];
    lines.extend(rows[1..].iter().map(line));
    lines.join("\n")
}

fn assemble(blocks: &[Block]) -> String {
    let mut output = String::new();
    let mut previous: Option<&Block> = None;
    let mut index = 0;
    while index < blocks.len() {
        let block = &blocks[index];
        index += 1;
        // A rule never leads the note (it would read as frontmatter) and never repeats.
        if matches!(block, Block::Rule) && (output.is_empty() || matches!(previous, Some(Block::Rule))) {
            continue;
        }
        let text = match block {
            Block::Heading(level, text) => format!("{} {}", "#".repeat(usize::from(*level)), text),
            Block::Paragraph(text) | Block::Item(text) | Block::Image(text) => text.clone(),
            Block::Quote(text) => text.split('\n').map(|line| format!("> {line}")).collect::<Vec<_>>().join("\n"),
            Block::Code(first) => {
                let mut lines = vec![first.clone()];
                while let Some(Block::Code(more)) = blocks.get(index) {
                    lines.push(more.clone());
                    index += 1;
                }
                format!("```\n{}\n```", lines.join("\n").replace("```", "'''"))
            }
            Block::Table(rows) => table_markdown(rows),
            Block::Rule => "---".to_string(),
        };
        let separator = match (previous, block) {
            (None, _) => "",
            (Some(Block::Item(_)), Block::Item(_)) => "\n",
            (Some(Block::Quote(_)), Block::Quote(_)) => "\n>\n",
            _ => "\n\n",
        };
        output.push_str(separator);
        output.push_str(&text);
        previous = Some(block);
    }
    while output.ends_with("\n---") {
        output.truncate(output.len() - 4);
        output = output.trim_end().to_string();
    }
    if output == "---" {
        output.clear();
    }
    output
}

#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod tests;
