//! The PDF reader: a bounded pre-scan, the information dictionary, the page
//! count and the extractable text of the first pages.

use lopdf::{Dictionary, Document, Object};

use crate::limits::{READER_MAX_PAGES, READER_MAX_TEXT_BYTES, READER_PDF_DEPTH};

use super::bounds::{Bounds, char_boundary};
use super::date::{format_ms, pdf_date};
use super::{MetaValue, ReadOpts, ReaderError, ReaderKind, ReaderResult};

/// Reads a PDF document.
pub(crate) fn read(
    bytes: &[u8],
    opts: &ReadOpts,
    bounds: &mut Bounds,
) -> Result<ReaderResult, ReaderError> {
    pre_scan(bytes, bounds)?;
    let document = Document::load_mem(bytes).map_err(|_| corrupt())?;
    if document.is_encrypted() {
        return Err(ReaderError::Unsupported {
            what: "encrypted document",
        });
    }

    let pages = document.get_pages();
    let total = pages.len();
    let max_text = opts.max_text.clamp(1, READER_MAX_TEXT_BYTES) as usize;
    let requested = opts.pages.clamp(1, READER_MAX_PAGES);

    let mut result = ReaderResult::new(ReaderKind::Pdf);
    result
        .meta
        .insert("pages".to_owned(), MetaValue::Integer(total as i64));

    if let Some(info) = information(&document) {
        for (key, name) in [
            (b"Title".as_slice(), "title"),
            (b"Author".as_slice(), "author"),
        ] {
            if let Some(value) = info.get(key).ok().and_then(string_of) {
                result.meta.insert(name.to_owned(), MetaValue::Text(value));
            }
        }
        if let Some(created) = info
            .get(b"CreationDate")
            .ok()
            .and_then(string_of)
            .and_then(|text| pdf_date(&text))
        {
            result
                .meta
                .insert("created".to_owned(), MetaValue::Text(format_ms(created)));
        }
    }

    let mut text = String::new();
    for page in pages.keys().take(requested as usize) {
        bounds.deadline.check()?;
        if let Ok(page_text) = document.extract_text(&[*page])
            && !page_text.is_empty()
        {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&page_text);
            if text.len() > max_text {
                let end = char_boundary(&text, max_text);
                text.truncate(end);
                result.truncated = true;
                break;
            }
        }
    }
    if !text.is_empty() {
        result.text = Some(text);
    }
    Ok(result)
}

fn information(document: &Document) -> Option<&Dictionary> {
    let info = document.trailer.get(b"Info").ok()?;
    match info {
        Object::Reference(id) => match document.get_object(*id).ok()? {
            Object::Dictionary(dictionary) => Some(dictionary),
            _ => None,
        },
        Object::Dictionary(dictionary) => Some(dictionary),
        _ => None,
    }
}

fn string_of(object: &Object) -> Option<String> {
    match object {
        Object::String(bytes, _) => Some(decode_pdf_string(bytes)),
        Object::Name(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}

fn decode_pdf_string(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_be_bytes(*pair))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// Tracks `[`/`<<` nesting, skips strings and stream bodies, inflates the
/// `FlateDecode` streams it meets and refuses the filters it cannot bound.
fn pre_scan(bytes: &[u8], bounds: &mut Bounds) -> Result<(), ReaderError> {
    if contains(bytes, b"LZWDecode") || contains(bytes, b"RunLengthDecode") {
        return Err(ReaderError::Unsupported {
            what: "stream filter",
        });
    }
    let mut index = 0_usize;
    let mut depth = 0_usize;
    while index < bytes.len() {
        bounds.deadline.check()?;
        match bytes[index] {
            b'(' => index = skip_literal(bytes, index + 1),
            b'%' => {
                index = bytes[index..]
                    .iter()
                    .position(|byte| *byte == b'\n')
                    .map_or(bytes.len(), |offset| index + offset + 1);
            }
            b'<' if bytes.get(index + 1) == Some(&b'<') => {
                depth += 1;
                if depth > READER_PDF_DEPTH {
                    return Err(ReaderError::Corrupt {
                        kind: ReaderKind::Pdf,
                        detail: "the PDF object graph nests too deeply".to_owned(),
                    });
                }
                index += 2;
            }
            b'>' if bytes.get(index + 1) == Some(&b'>') => {
                depth = depth.saturating_sub(1);
                index += 2;
            }
            b'<' => index = skip_hex(bytes, index + 1),
            b'[' => {
                depth += 1;
                if depth > READER_PDF_DEPTH {
                    return Err(ReaderError::Corrupt {
                        kind: ReaderKind::Pdf,
                        detail: "the PDF object graph nests too deeply".to_owned(),
                    });
                }
                index += 1;
            }
            b']' => {
                depth = depth.saturating_sub(1);
                index += 1;
            }
            _ if bytes[index..].starts_with(b"stream") => {
                let body = index + 6;
                let body = if bytes.get(body) == Some(&b'\r') && bytes.get(body + 1) == Some(&b'\n')
                {
                    body + 2
                } else if matches!(bytes.get(body), Some(b'\r' | b'\n')) {
                    body + 1
                } else {
                    body
                };
                let end = find(&bytes[body..], b"endstream")
                    .map(|offset| body + offset)
                    .unwrap_or(bytes.len());
                let header_start = index.saturating_sub(1024);
                if contains(&bytes[header_start..index], b"/FlateDecode") {
                    match bounds
                        .inflate
                        .inflate_zlib(&bytes[body..end], &bounds.deadline)
                    {
                        Ok(_) | Err(ReaderError::Corrupt { .. }) => {}
                        Err(error) => return Err(error),
                    }
                }
                index = end.saturating_add(b"endstream".len());
            }
            _ => index += 1,
        }
    }
    Ok(())
}

fn skip_literal(bytes: &[u8], mut index: usize) -> usize {
    let mut depth = 1_usize;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 2,
            b'(' => {
                depth += 1;
                index += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                index += 1;
                if depth == 0 {
                    return index;
                }
            }
            _ => index += 1,
        }
    }
    bytes.len()
}

fn skip_hex(bytes: &[u8], mut index: usize) -> usize {
    while index < bytes.len() {
        if bytes[index] == b'>' {
            return index + 1;
        }
        index += 1;
    }
    bytes.len()
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    find(haystack, needle).is_some()
}

fn corrupt() -> ReaderError {
    ReaderError::Corrupt {
        kind: ReaderKind::Pdf,
        detail: "the PDF does not parse".to_owned(),
    }
}

/// The info keys this reader reads, for tests.
#[cfg(test)]
fn info_keys() -> std::collections::BTreeMap<&'static str, &'static [u8]> {
    std::collections::BTreeMap::from([
        ("title", b"Title".as_slice()),
        ("author", b"Author".as_slice()),
        ("created", b"CreationDate".as_slice()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deep_object_graph_is_corrupt_before_lopdf_runs() {
        let mut bytes = b"%PDF-1.7\n".to_vec();
        for _ in 0..=READER_PDF_DEPTH {
            bytes.extend_from_slice(b"<<");
        }
        let error = pre_scan(&bytes, &mut Bounds::unbounded()).expect_err("deep");
        assert!(matches!(error, ReaderError::Corrupt { .. }));
    }

    #[test]
    fn literals_and_comments_do_not_count_as_nesting() {
        let bytes = b"%PDF-1.7\n% <<<<\n(a [ ( << ) ] )\n<< /Type /Catalog >>\n";
        pre_scan(bytes, &mut Bounds::unbounded()).expect("balanced");
    }

    #[test]
    fn an_unboundable_filter_is_unsupported() {
        let error =
            pre_scan(b"%PDF-1.7\n/LZWDecode", &mut Bounds::unbounded()).expect_err("filter");
        assert!(matches!(
            error,
            ReaderError::Unsupported {
                what: "stream filter"
            }
        ));
    }

    #[test]
    fn pdf_strings_decode_utf16be_and_latin1() {
        assert_eq!(decode_pdf_string(b"\xFE\xFF\0A\0B"), "AB");
        assert_eq!(decode_pdf_string(b"plain"), "plain");
        assert_eq!(info_keys().len(), 3);
    }
}
