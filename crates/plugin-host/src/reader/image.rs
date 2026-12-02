//! The image-header reader: dimensions through `imagesize`, EXIF through
//! `kamadak-exif`. No pixel is decoded.

use std::io::Cursor;

use exif::{In, Tag};

use super::bounds::Bounds;
use super::date::{format_ms, parse_date};
use super::{MetaValue, ReadOpts, ReaderError, ReaderKind, ReaderResult};

/// Reads an image header and its EXIF metadata.
pub(crate) fn read(
    bytes: &[u8],
    _opts: &ReadOpts,
    _bounds: &mut Bounds,
) -> Result<ReaderResult, ReaderError> {
    let size = imagesize::blob_size(bytes).map_err(|_| ReaderError::Corrupt {
        kind: ReaderKind::Image,
        detail: "the image header does not parse".to_owned(),
    })?;
    let format = imagesize::image_type(bytes)
        .ok()
        .map(format_name)
        .unwrap_or("unknown");

    let mut result = ReaderResult::new(ReaderKind::Image);
    result
        .meta
        .insert("width".to_owned(), MetaValue::Integer(size.width as i64));
    result
        .meta
        .insert("height".to_owned(), MetaValue::Integer(size.height as i64));
    result
        .meta
        .insert("format".to_owned(), MetaValue::Text(format.to_owned()));

    let mut cursor = Cursor::new(bytes);
    if let Ok(exif) = exif::Reader::new().read_from_container(&mut cursor) {
        if let Some(taken) = exif_time(&exif) {
            result
                .meta
                .insert("taken".to_owned(), MetaValue::Text(taken));
        }
        if let Some(camera) = camera(&exif) {
            result
                .meta
                .insert("camera".to_owned(), MetaValue::Text(camera));
        }
        if let Some(orientation) = exif
            .get_field(Tag::Orientation, In::PRIMARY)
            .and_then(|field| field.value.get_uint(0))
            .filter(|value| (1..=8).contains(value))
        {
            result.meta.insert(
                "orientation".to_owned(),
                MetaValue::Integer(i64::from(orientation)),
            );
        }
    }
    Ok(result)
}

fn format_name(format: imagesize::ImageType) -> &'static str {
    match format {
        imagesize::ImageType::Png => "png",
        imagesize::ImageType::Jpeg => "jpeg",
        imagesize::ImageType::Gif => "gif",
        imagesize::ImageType::Webp => "webp",
        imagesize::ImageType::Bmp => "bmp",
        imagesize::ImageType::Tiff => "tiff",
        _ => "unknown",
    }
}

fn exif_time(exif: &exif::Exif) -> Option<String> {
    let field = exif
        .get_field(Tag::DateTimeOriginal, In::PRIMARY)
        .or_else(|| exif.get_field(Tag::DateTime, In::PRIMARY))?;
    let text = field.display_value().to_string();
    parse_exif_date(text.trim()).map(format_ms)
}

fn parse_exif_date(text: &str) -> Option<i64> {
    let text = text.trim();
    if text.len() >= 19 && text.as_bytes().get(4) == Some(&b':') {
        let iso = format!(
            "{}-{}-{}T{}",
            &text[0..4],
            &text[5..7],
            &text[8..10],
            &text[11..]
        );
        parse_date(&iso)
    } else {
        parse_date(text)
    }
}

fn camera(exif: &exif::Exif) -> Option<String> {
    let make = text_field(exif, Tag::Make);
    let model = text_field(exif, Tag::Model);
    match (make, model) {
        (Some(make), Some(model)) => {
            if model.starts_with(&make) {
                Some(model)
            } else {
                Some(format!("{make} {model}"))
            }
        }
        (Some(make), None) => Some(make),
        (None, Some(model)) => Some(model),
        (None, None) => None,
    }
}

fn text_field(exif: &exif::Exif, tag: Tag) -> Option<String> {
    let value = exif
        .get_field(tag, In::PRIMARY)?
        .display_value()
        .to_string();
    let value = value.trim().trim_matches('"').trim().to_owned();
    (!value.is_empty()).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exif_dates_use_the_documented_separators() {
        assert_eq!(
            parse_exif_date("2026:12:15 09:30:00"),
            parse_date("2026-12-15T09:30:00")
        );
        assert_eq!(parse_exif_date("2026-12-15"), parse_date("2026-12-15"));
    }

    #[test]
    fn a_non_image_is_corrupt() {
        let error = read(
            b"not an image",
            &ReadOpts::default(),
            &mut Bounds::unbounded(),
        )
        .expect_err("corrupt");
        assert!(matches!(error, ReaderError::Corrupt { .. }));
    }
}
