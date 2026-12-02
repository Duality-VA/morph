//! The docx reader: `word/document.xml` paragraphs and `docProps/core.xml`
//! metadata through the zip container and `quick-xml`.

use std::collections::BTreeMap;
use std::io::Cursor;

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::limits::{READER_MAX_TEXT_BYTES, READER_XML_DEPTH};

use super::bounds::{Bounds, read_zip_member, zip_index};
use super::date::{format_ms, parse_date};
use super::{MetaValue, ReadOpts, ReaderError, ReaderKind, ReaderResult};

/// Reads a docx document.
pub(crate) fn read(
    bytes: &[u8],
    opts: &ReadOpts,
    bounds: &mut Bounds,
) -> Result<ReaderResult, ReaderError> {
    let index = zip_index(bytes)?;
    let mut archive =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|error| ReaderError::Corrupt {
            kind: ReaderKind::Docx,
            detail: format!("the docx container does not parse ({error})"),
        })?;
    let max_text = opts.max_text.clamp(1, READER_MAX_TEXT_BYTES) as usize;
    let document = read_zip_member(
        &mut archive,
        "word/document.xml",
        &mut bounds.inflate,
        &bounds.deadline,
        ReaderKind::Docx,
    )?;
    let (text, truncated) = paragraphs(&document, max_text, bounds)?;

    let mut result = ReaderResult::new(ReaderKind::Docx);
    result.truncated = truncated;
    result.text = (!text.is_empty()).then_some(text);
    if index.names.iter().any(|name| name == "docProps/core.xml") {
        let core = read_zip_member(
            &mut archive,
            "docProps/core.xml",
            &mut bounds.inflate,
            &bounds.deadline,
            ReaderKind::Docx,
        )?;
        result.meta = core_properties(&core)?;
    }
    Ok(result)
}

fn paragraphs(
    document: &[u8],
    max_text: usize,
    bounds: &Bounds,
) -> Result<(String, bool), ReaderError> {
    let mut reader = Reader::from_reader(document);
    reader.config_mut().check_end_names = false;
    let mut buffer = Vec::new();
    let mut text = String::new();
    let mut depth = 0_usize;
    let mut in_text = false;
    let mut truncated = false;
    loop {
        bounds.deadline.check()?;
        let event = reader.read_event_into(&mut buffer).map_err(|_| corrupt())?;
        match event {
            Event::Start(element) => {
                depth += 1;
                if depth > READER_XML_DEPTH {
                    return Err(ReaderError::Corrupt {
                        kind: ReaderKind::Docx,
                        detail: "the document nests too deeply".to_owned(),
                    });
                }
                match element.local_name().as_ref() {
                    "t" => in_text = true,
                    "tab" => push(&mut text, '\t', max_text, &mut truncated),
                    "br" => push(&mut text, '\n', max_text, &mut truncated),
                    _ => {}
                }
            }
            Event::Empty(element) => match element.local_name().as_ref() {
                "tab" => push(&mut text, '\t', max_text, &mut truncated),
                "br" => push(&mut text, '\n', max_text, &mut truncated),
                _ => {}
            },
            Event::End(element) => {
                depth = depth.saturating_sub(1);
                match element.local_name().as_ref() {
                    "t" => in_text = false,
                    "p" if !text.ends_with('\n') => {
                        push(&mut text, '\n', max_text, &mut truncated);
                    }
                    _ => {}
                }
            }
            Event::Text(value) if in_text => {
                let content = value.xml10_content();
                for ch in content.chars() {
                    if text.len() >= max_text {
                        truncated = true;
                        break;
                    }
                    text.push(ch);
                }
            }
            Event::Eof => break,
            _ => {}
        }
        if text.len() >= max_text {
            truncated = true;
            break;
        }
        buffer.clear();
    }
    Ok((text, truncated))
}

fn push(text: &mut String, ch: char, max_text: usize, truncated: &mut bool) {
    if text.len() >= max_text {
        *truncated = true;
        return;
    }
    text.push(ch);
}

fn core_properties(bytes: &[u8]) -> Result<BTreeMap<String, MetaValue>, ReaderError> {
    let mut reader = Reader::from_reader(bytes);
    reader.config_mut().check_end_names = false;
    let mut buffer = Vec::new();
    let mut meta = BTreeMap::new();
    let mut current: Option<String> = None;
    loop {
        let event = reader.read_event_into(&mut buffer).map_err(|_| corrupt())?;
        match event {
            Event::Start(element) => current = Some(element.local_name().as_ref().to_owned()),
            Event::End(_) => current = None,
            Event::Text(value) => {
                let Some(name) = current.as_deref() else {
                    continue;
                };
                let text = value.xml10_content();
                let value = match name {
                    "title" => Some(MetaValue::Text(text.trim().to_owned())),
                    "creator" => Some(MetaValue::Text(text.trim().to_owned())),
                    "created" => date_value(text.trim()),
                    "modified" => date_value(text.trim()),
                    _ => None,
                };
                if let Some(value) = value {
                    let key = match name {
                        "title" => "title",
                        "creator" => "author",
                        "created" => "created",
                        _ => "modified",
                    };
                    meta.insert(key.to_owned(), value);
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buffer.clear();
    }
    Ok(meta)
}

fn date_value(text: &str) -> Option<MetaValue> {
    parse_date(text).map(|ms| MetaValue::Text(format_ms(ms)))
}

fn corrupt() -> ReaderError {
    ReaderError::Corrupt {
        kind: ReaderKind::Docx,
        detail: "the document XML does not parse".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_take_text_tabs_and_breaks() {
        let xml = br#"<w:document><w:body><w:p><w:r><w:t>Hello</w:t></w:r><w:r><w:tab/></w:r><w:r><w:t>world</w:t></w:r></w:p></w:body></w:document>"#;
        let (text, truncated) = paragraphs(xml, 100, &Bounds::unbounded()).expect("text");
        assert_eq!(text, "Hello\tworld\n");
        assert!(!truncated);
    }

    #[test]
    fn a_document_over_the_depth_bound_is_corrupt() {
        let mut xml = String::from("<a>");
        for _ in 0..=READER_XML_DEPTH {
            xml.push_str("<a>");
        }
        let error = paragraphs(xml.as_bytes(), 100, &Bounds::unbounded()).expect_err("deep");
        assert!(matches!(error, ReaderError::Corrupt { .. }));
    }

    #[test]
    fn core_properties_are_named_as_the_result_expects() {
        let xml = br#"<cp:coreProperties xmlns:dc="dc" xmlns:dcterms="dcterms"><dc:title>Report</dc:title><dc:creator>Ada</dc:creator><dcterms:created>2026-12-15T09:30:00Z</dcterms:created></cp:coreProperties>"#;
        let meta = core_properties(xml).expect("meta");
        assert_eq!(
            meta.get("title"),
            Some(&MetaValue::Text("Report".to_owned()))
        );
        assert_eq!(meta.get("author"), Some(&MetaValue::Text("Ada".to_owned())));
        assert_eq!(
            meta.get("created"),
            Some(&MetaValue::Text("2026-12-15T09:30:00".to_owned()))
        );
    }
}
