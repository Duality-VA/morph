//! The text and Markdown reader.

use std::collections::BTreeMap;

use crate::limits::READER_MAX_TEXT_BYTES;

use super::bounds::{Bounds, char_boundary, cut_text};
use super::{MetaValue, ReadOpts, ReaderKind, ReaderResult};

/// Reads UTF-8 text or Markdown.
pub(crate) fn read(
    bytes: &[u8],
    opts: &ReadOpts,
    _bounds: &mut Bounds,
) -> Result<ReaderResult, super::ReaderError> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let text = String::from_utf8_lossy(bytes);
    let mut result = ReaderResult::new(ReaderKind::Text);

    let max_text = opts.max_text.clamp(1, READER_MAX_TEXT_BYTES) as usize;
    let end = char_boundary(&text, max_text);
    let body = text[..end].to_owned();
    if end < text.len() {
        result.truncated = true;
    }

    let mut meta = BTreeMap::new();
    meta.insert(
        "lines".to_owned(),
        MetaValue::Integer(text.lines().count() as i64),
    );
    if let Some(title) = title_of(&text) {
        meta.insert("title".to_owned(), MetaValue::Text(title));
    }
    result.meta = meta;
    result.text = Some(body);
    Ok(result)
}

fn title_of(text: &str) -> Option<String> {
    if let Some(title) = front_matter_title(text) {
        return Some(title);
    }
    for line in text.lines() {
        if let Some(rest) = atx_heading(line.trim_start()) {
            return Some(cut_text(rest.trim(), 256).to_owned());
        }
    }
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            return Some(cut_text(trimmed, 256).to_owned());
        }
    }
    None
}

fn front_matter_title(text: &str) -> Option<String> {
    let mut lines = text.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    for line in lines {
        if line.trim() == "---" {
            return None;
        }
        if let Some(value) = line.trim().strip_prefix("title:") {
            let value = value.trim().trim_matches(['"', '\'']);
            if !value.is_empty() {
                return Some(cut_text(value, 256).to_owned());
            }
        }
    }
    None
}

fn atx_heading(line: &str) -> Option<&str> {
    let hashes = line.bytes().take_while(|byte| *byte == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = &line[hashes..];
    rest.strip_prefix(' ')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_text(bytes: &[u8]) -> ReaderResult {
        read(bytes, &ReadOpts::default(), &mut Bounds::unbounded()).expect("text")
    }

    #[test]
    fn a_bom_is_skipped_and_the_title_comes_from_the_front_matter() {
        let result = read_text(b"\xEF\xBB\xBF---\ntitle: Notes\n---\nbody\n");
        assert_eq!(result.kind, ReaderKind::Text);
        assert_eq!(
            result.meta.get("title"),
            Some(&MetaValue::Text("Notes".to_owned()))
        );
        assert!(!result.text.expect("text").contains('\u{feff}'));
    }

    #[test]
    fn the_first_atx_heading_wins_over_plain_text() {
        let result = read_text(b"intro\n# Heading\nbody");
        assert_eq!(
            result.meta.get("title"),
            Some(&MetaValue::Text("Heading".to_owned()))
        );
    }

    #[test]
    fn the_first_non_empty_line_is_the_fallback_title() {
        let result = read_text(b"\n\nplain title\nmore");
        assert_eq!(
            result.meta.get("title"),
            Some(&MetaValue::Text("plain title".to_owned()))
        );
    }

    #[test]
    fn the_text_cut_keeps_a_character_boundary() {
        let opts = ReadOpts {
            max_text: 4,
            ..ReadOpts::default()
        };
        let result = read("ééé".as_bytes(), &opts, &mut Bounds::unbounded()).expect("text");
        assert!(result.text.expect("text").len() <= 4);
        assert!(result.truncated);
    }

    #[test]
    fn lines_counts_the_whole_file() {
        let result = read_text(b"a\nb\nc\n");
        assert_eq!(result.meta.get("lines"), Some(&MetaValue::Integer(3)));
    }
}
