//! Builders for tiny `.docx` fixtures, shared by the converter's tests and the application-level Word tests.
use std::io::{Cursor, Write};

pub(crate) const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math""#;

pub(crate) fn xml_part(root: &str, inner: &str) -> String {
    format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:{root} {NS}>{inner}</w:{root}>"#)
}

/// A zip with the given parts (name, bytes), stored uncompressed.
pub(crate) fn zip_of(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in parts {
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// A `.docx` whose body is `body` (WordprocessingML paragraphs and tables).
pub(crate) fn docx(body: &str) -> Vec<u8> {
    zip_of(&[("word/document.xml", xml_part("document", &format!("<w:body>{body}</w:body>")).as_bytes())])
}

/// Like [`docx`], with extra parts (`word/styles.xml`, relationships, media as text).
pub(crate) fn docx_with(body: &str, extra: &[(&str, String)]) -> Vec<u8> {
    let document = xml_part("document", &format!("<w:body>{body}</w:body>"));
    let mut parts: Vec<(&str, &[u8])> = vec![("word/document.xml", document.as_bytes())];
    for (name, text) in extra {
        parts.push((name, text.as_bytes()));
    }
    zip_of(&parts)
}

/// A paragraph holding `text` in one run.
pub(crate) fn para(text: &str) -> String {
    format!("<w:p><w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>")
}
