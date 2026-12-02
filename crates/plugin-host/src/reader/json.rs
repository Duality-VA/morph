//! The JSON reader.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::limits::{READER_MAX_TEXT_BYTES, READER_META_KEYS};

use super::bounds::{Bounds, char_boundary, cut_text};
use super::{MetaValue, ReadOpts, ReaderError, ReaderKind, ReaderResult};

/// Reads a JSON document.
pub(crate) fn read(
    bytes: &[u8],
    opts: &ReadOpts,
    _bounds: &mut Bounds,
) -> Result<ReaderResult, ReaderError> {
    let max_text = opts.max_text.clamp(1, READER_MAX_TEXT_BYTES) as usize;
    let value: Value = match serde_json::from_slice(bytes) {
        Ok(value) => value,
        Err(error) => return Ok(as_text(bytes, max_text, &error.to_string())),
    };

    let pretty = serde_json::to_string_pretty(&value).unwrap_or_default();
    let end = char_boundary(&pretty, max_text);
    let mut result = ReaderResult::new(ReaderKind::Json);
    if end < pretty.len() {
        result.truncated = true;
    }
    result.text = Some(pretty[..end].to_owned());

    let mut meta = BTreeMap::new();
    if let Value::Object(object) = &value {
        let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();
        meta.insert(
            "top_keys".to_owned(),
            MetaValue::List(
                keys.iter()
                    .take(READER_META_KEYS)
                    .map(|key| MetaValue::Text((*key).to_owned()))
                    .collect(),
            ),
        );

        let mut fields = BTreeMap::new();
        for (key, value) in object {
            if fields.len() >= READER_META_KEYS {
                break;
            }
            let mapped = match value {
                Value::String(text) => Some(MetaValue::Text(cut_text(text, 1024).to_owned())),
                Value::Number(number) => number
                    .as_i64()
                    .map(MetaValue::Integer)
                    .or_else(|| number.as_f64().map(MetaValue::Number)),
                Value::Bool(value) => Some(MetaValue::Bool(*value)),
                _ => None,
            };
            if let Some(mapped) = mapped {
                fields.insert(key.clone(), mapped);
            }
        }
        if let Some(title) = object
            .get("title")
            .or_else(|| object.get("name"))
            .and_then(Value::as_str)
        {
            meta.insert(
                "title".to_owned(),
                MetaValue::Text(cut_text(title, 256).to_owned()),
            );
        }
        if !fields.is_empty() {
            meta.insert("fields".to_owned(), MetaValue::Map(fields));
        }
    }
    result.meta = meta;
    Ok(result)
}

fn as_text(bytes: &[u8], max_text: usize, error: &str) -> ReaderResult {
    let text = String::from_utf8_lossy(bytes);
    let end = char_boundary(&text, max_text);
    let mut result = ReaderResult::new(ReaderKind::Text);
    if end < text.len() {
        result.truncated = true;
    }
    result.text = Some(text[..end].to_owned());
    result
        .meta
        .insert("parse_error".to_owned(), MetaValue::Text(error.to_owned()));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_json(bytes: &[u8]) -> ReaderResult {
        read(bytes, &ReadOpts::default(), &mut Bounds::unbounded()).expect("json")
    }

    #[test]
    fn an_object_lists_sorted_keys_and_its_title() {
        let result = read_json(br#"{"title":"Notes","count":3,"ok":true,"nested":{"x":1}}"#);
        assert_eq!(result.kind, ReaderKind::Json);
        assert_eq!(
            result.meta.get("title"),
            Some(&MetaValue::Text("Notes".to_owned()))
        );
        let Some(MetaValue::List(keys)) = result.meta.get("top_keys") else {
            panic!("no top keys");
        };
        assert_eq!(keys.first(), Some(&MetaValue::Text("count".to_owned())));
        assert!(result.meta.contains_key("fields"));
    }

    #[test]
    fn unparsable_json_falls_back_to_text_with_a_reason() {
        let result = read_json(b"{not json}");
        assert_eq!(result.kind, ReaderKind::Text);
        assert!(result.meta.contains_key("parse_error"));
    }

    #[test]
    fn a_root_array_has_text_but_no_keys() {
        let result = read_json(b"[1,2,3]");
        assert!(!result.meta.contains_key("top_keys"));
        assert!(result.text.expect("text").contains('1'));
    }

    #[test]
    fn the_text_is_pretty_printed_and_cut() {
        let opts = ReadOpts {
            max_text: 4,
            ..ReadOpts::default()
        };
        let result = read(b"{\"a\":1}", &opts, &mut Bounds::unbounded()).expect("json");
        assert!(result.text.expect("text").len() <= 4);
        assert!(result.truncated);
    }
}
