//! Document text extraction for CVs and attachments.
//!
//! Plain text passes through; PDFs go through `pdf-extract`; `.docx` files are
//! traversed paragraph-by-paragraph (tables included). Anything else is
//! rejected with the list of supported types — never silently skipped.

use super::AgentError;

const MAX_BYTES: usize = 25 * 1024 * 1024;
const MAX_CHARS: usize = 200_000;

/// Extract plain text from an uploaded file. `filename` decides the parser;
/// the bytes are never executed, only read.
pub fn extract_text(filename: &str, bytes: &[u8]) -> Result<String, AgentError> {
    if bytes.is_empty() {
        return Err(AgentError::EmptyDocument);
    }
    if bytes.len() > MAX_BYTES {
        return Err(AgentError::Unreadable(format!(
            "file is {} bytes; documents are limited to 25 MB",
            bytes.len()
        )));
    }
    let extension = filename
        .rsplit('.')
        .next()
        .map(str::to_lowercase)
        .unwrap_or_default();
    let text = match extension.as_str() {
        "txt" | "md" | "markdown" | "csv" | "text" => String::from_utf8(bytes.to_vec())
            .map_err(|_| AgentError::Unreadable("file is not valid UTF-8 text".into()))?,
        "pdf" => pdf_extract::extract_text_from_mem(bytes)
            .map_err(|error| AgentError::Unreadable(format!("PDF parse failed: {error}")))?,
        "docx" => extract_docx(bytes)?,
        other => return Err(AgentError::UnsupportedType(other.into())),
    };
    let text = normalize(&text);
    if text.trim().is_empty() {
        return Err(AgentError::EmptyDocument);
    }
    Ok(text)
}

fn extract_docx(bytes: &[u8]) -> Result<String, AgentError> {
    use std::io::{Cursor, Read};

    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| AgentError::Unreadable(format!("DOCX zip failed: {error}")))?;
    // Body first, then headers/footers/footnotes/endnotes — contact
    // details and certifications often live in those parts, which a
    // body-only reader silently lost.
    let mut part_names = vec!["word/document.xml".to_owned()];
    let extras: Vec<String> = (0..archive.len())
        .filter_map(|index| {
            archive
                .by_index(index)
                .ok()
                .and_then(|file| file.name().ok().map(|name| name.into_owned()))
        })
        .filter(|name| {
            name.starts_with("word/header")
                || name.starts_with("word/footer")
                || name == "word/footnotes.xml"
                || name == "word/endnotes.xml"
        })
        .collect();
    let mut extras = extras;
    extras.sort();
    part_names.extend(extras);
    let mut all_parts: Vec<String> = Vec::new();
    for (position, part_name) in part_names.iter().enumerate() {
        let mut xml = String::new();
        let mut file = match archive.by_name(part_name) {
            Ok(file) => file,
            Err(error) => {
                if position == 0 {
                    return Err(AgentError::Unreadable(
                        "DOCX has no word/document.xml".into(),
                    ));
                }
                let _ = error;
                continue;
            }
        };
        file.take(MAX_BYTES as u64 + 1)
            .read_to_string(&mut xml)
            .map_err(|error| AgentError::Unreadable(format!("DOCX read failed: {error}")))?;
        let text = docx_part_text(&xml)?;
        if !text.trim().is_empty() {
            all_parts.push(text);
        }
    }
    Ok(all_parts.join("\n"))
}

fn docx_part_text(xml: &str) -> Result<String, AgentError> {
    use quick_xml::events::Event;

    let mut reader = quick_xml::Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    let flush = |current: &mut String, parts: &mut Vec<String>| {
        let line = current.trim().to_owned();
        if !line.is_empty() {
            parts.push(line);
        }
        current.clear();
    };
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => match element.name().as_ref() {
                "w:p" | "w:tr" => flush(&mut current, &mut parts),
                "w:tab" => current.push(' '),
                _ => {}
            },
            Ok(Event::Empty(element)) => match element.name().as_ref() {
                "w:br" | "w:tab" => current.push(' '),
                _ => {}
            },
            Ok(Event::Text(text)) => {
                current.push_str(&text.xml10_content());
            }
            Ok(Event::End(element)) => {
                if element.name().as_ref() == "w:p" || element.name().as_ref() == "w:tr" {
                    flush(&mut current, &mut parts);
                }
            }
            Ok(Event::Eof) => break,
            Err(error) => {
                return Err(AgentError::Unreadable(format!("DOCX XML failed: {error}")));
            }
            _ => {}
        }
    }
    flush(&mut current, &mut parts);
    Ok(parts.join("\n"))
}

fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(MAX_CHARS + 1));
    let mut blanks = 0;
    for line in text.lines() {
        let trimmed = line.trim_end();
        if trimmed.trim().is_empty() {
            blanks += 1;
            if blanks <= 1 {
                out.push('\n');
            }
            continue;
        }
        blanks = 0;
        out.push_str(trimmed);
        out.push('\n');
    }
    if out.len() > MAX_CHARS {
        // `String::truncate` panics when the byte limit splits a multi-byte
        // character; back off to the nearest char boundary instead.
        let mut end = MAX_CHARS;
        while end > 0 && !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_passes_through() {
        let text = extract_text("cv.txt", b"Built things.\n\nShipped them.").unwrap();
        assert!(text.contains("Built things."));
    }

    #[test]
    fn unsupported_type_names_itself() {
        assert!(matches!(
            extract_text("photo.png", b"not a png"),
            Err(AgentError::UnsupportedType(_))
        ));
    }

    #[test]
    fn empty_file_is_rejected() {
        assert!(matches!(
            extract_text("cv.txt", b""),
            Err(AgentError::EmptyDocument)
        ));
    }

    #[test]
    fn whitespace_only_is_rejected() {
        assert!(matches!(
            extract_text("cv.txt", b"   \n  \n"),
            Err(AgentError::EmptyDocument)
        ));
    }

    #[test]
    fn long_multibyte_text_truncates_without_panicking() {
        // 200_000 bytes lands inside a 3-byte character; normalization must
        // back off to a char boundary instead of panicking in truncate.
        let text = "é".repeat(150_000);
        let out = extract_text("cv.txt", text.as_bytes()).unwrap();
        assert!(out.chars().count() <= MAX_CHARS + 1);
        assert!(out.ends_with('…'));
    }

    #[test]
    fn pdf_fixture_extracts() {
        let bytes = include_bytes!("../tests/fixtures/cv_sample.pdf");
        let text = extract_text("cv.pdf", bytes).unwrap();
        assert!(text.contains("Rust"), "pdf text was: {text:?}");
    }

    #[test]
    fn docx_fixture_extracts() {
        let bytes = include_bytes!("../tests/fixtures/cv_sample.docx");
        let text = extract_text("cv.docx", bytes).unwrap();
        assert!(text.contains("Rust"), "docx text was: {text:?}");
        assert!(text.contains("latency"), "docx text was: {text:?}");
    }
}
