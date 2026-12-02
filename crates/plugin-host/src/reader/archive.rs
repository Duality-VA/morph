//! The archive-index reader: zip, tar, gzip and the 7z signature.
//!
//! No archived member content is inflated for Lua.

use std::io::Cursor;

use crate::limits::READER_ARCHIVE_NAMES;

use super::bounds::{Bounds, zip_index};
use super::sniff::Detected;
use super::{MetaValue, ReadOpts, ReaderError, ReaderKind, ReaderResult};

/// Reads an archive index.
pub(crate) fn read(
    detected: Detected,
    bytes: &[u8],
    _opts: &ReadOpts,
    bounds: &mut Bounds,
) -> Result<ReaderResult, ReaderError> {
    match detected {
        Detected::Zip => {
            let index = zip_index(bytes)?;
            Ok(result("zip", Some(&index.names), index.names.len(), true))
        }
        Detected::Tar => {
            let names = tar_names(bytes, bounds)?;
            Ok(result("tar", Some(&names), names.len(), true))
        }
        Detected::Gzip => gzip(bytes, bounds),
        Detected::SevenZ => Ok(result("7z", None, 0, false)),
        _ => Err(ReaderError::Unsupported {
            what: "archive reader",
        }),
    }
}

fn result(format: &str, names: Option<&[String]>, entries: usize, index: bool) -> ReaderResult {
    let mut result = ReaderResult::new(ReaderKind::Archive);
    result
        .meta
        .insert("format".to_owned(), MetaValue::Text(format.to_owned()));
    result
        .meta
        .insert("entries".to_owned(), MetaValue::Integer(entries as i64));
    result
        .meta
        .insert("index".to_owned(), MetaValue::Bool(index));
    if let Some(names) = names {
        let text = names
            .iter()
            .take(READER_ARCHIVE_NAMES)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        if !text.is_empty() {
            result.text = Some(text);
        }
    }
    result
}

fn gzip(bytes: &[u8], bounds: &mut Bounds) -> Result<ReaderResult, ReaderError> {
    let name = gzip_name(bytes);
    let inflated = bounds.inflate.inflate_gzip(bytes, &bounds.deadline)?;
    if inflated.get(257..262) == Some(b"ustar") {
        let names = tar_names(&inflated, bounds)?;
        let mut result = result("tar.gz", Some(&names), names.len(), true);
        if let Some(name) = name {
            result.meta.insert("name".to_owned(), MetaValue::Text(name));
        }
        return Ok(result);
    }
    let names: Vec<String> = name.clone().into_iter().collect();
    let mut result = result("gzip", Some(&names), names.len(), true);
    if let Some(name) = name {
        result.text = Some(name);
    }
    Ok(result)
}

fn tar_names(bytes: &[u8], bounds: &Bounds) -> Result<Vec<String>, ReaderError> {
    let mut archive = tar::Archive::new(Cursor::new(bytes));
    let mut names = Vec::new();
    let entries = archive.entries().map_err(|_| corrupt())?;
    for entry in entries {
        bounds.deadline.check()?;
        let entry = entry.map_err(|_| corrupt())?;
        let path = entry.path().map_err(|_| corrupt())?;
        names.push(path.to_string_lossy().into_owned());
    }
    Ok(names)
}

fn gzip_name(bytes: &[u8]) -> Option<String> {
    let name = raw_gzip_name(bytes)?;
    (!name.is_empty()).then_some(name)
}

fn raw_gzip_name(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 10 || !bytes.starts_with(&[0x1F, 0x8B]) {
        return None;
    }
    let flags = bytes[3];
    let mut index = 10_usize;
    if flags & 0x04 != 0 {
        let length = u16::from_le_bytes([*bytes.get(index)?, *bytes.get(index + 1)?]) as usize;
        index += 2 + length;
    }
    if flags & 0x08 != 0 {
        let start = index.min(bytes.len());
        index = start;
        while index < bytes.len() && bytes[index] != 0 {
            index += 1;
        }
        return Some(String::from_utf8_lossy(&bytes[start..index]).into_owned());
    }
    None
}

fn corrupt() -> ReaderError {
    ReaderError::Corrupt {
        kind: ReaderKind::Archive,
        detail: "the archive index does not parse".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gzip_with_name(name: &str) -> Vec<u8> {
        use flate2::Compression;
        use flate2::write::GzEncoder;
        use std::io::Write;
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(b"hello").expect("write");
        let mut bytes = encoder.finish().expect("finish");
        if name.is_empty() {
            return bytes;
        }
        // Rewrite the fixed header with FNAME set and the name inserted.
        bytes[3] |= 0x08;
        let mut named = bytes[..10].to_vec();
        named.extend_from_slice(name.as_bytes());
        named.push(0);
        named.extend_from_slice(&bytes[10..]);
        named
    }

    #[test]
    fn a_gzip_header_name_is_read() {
        let bytes = gzip_with_name("notes.txt");
        assert_eq!(gzip_name(&bytes).as_deref(), Some("notes.txt"));
    }

    #[test]
    fn a_gzip_without_a_name_has_no_entry() {
        let bytes = gzip_with_name("");
        let result = read(
            Detected::Gzip,
            &bytes,
            &ReadOpts::default(),
            &mut Bounds::unbounded(),
        )
        .expect("gzip");
        assert_eq!(
            result.meta.get("format"),
            Some(&MetaValue::Text("gzip".to_owned()))
        );
        assert_eq!(result.meta.get("entries"), Some(&MetaValue::Integer(0)));
    }
}
