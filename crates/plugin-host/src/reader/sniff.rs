//! Kind detection: the content signature first and the extension second.
//!
//! Why this file exists: a misnamed file must be read by its real format, and
//! calamine must never see bytes whose ZIP or CFB signature was not checked.

use std::io::{Cursor, Read};

use super::bounds::zip_index;
use super::{ReaderError, ReaderKind};

/// What the bytes are, before a reader parses them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Detected {
    /// An xlsx workbook.
    Xlsx,
    /// An xlsb workbook.
    Xlsb,
    /// An xls workbook.
    Xls,
    /// An ods workbook.
    Ods,
    /// csv or tsv.
    Delimited,
    /// A PDF document.
    Pdf,
    /// A docx document.
    Docx,
    /// An image header.
    Image,
    /// UTF-8 text.
    Text,
    /// JSON.
    Json,
    /// A plain zip archive.
    Zip,
    /// A tar archive.
    Tar,
    /// A gzip archive.
    Gzip,
    /// A 7z archive.
    SevenZ,
    /// No signature and no useful extension.
    Unknown,
}

impl Detected {
    /// The public kind.
    pub(crate) fn kind(self) -> ReaderKind {
        match self {
            Self::Xlsx | Self::Xlsb | Self::Xls | Self::Ods | Self::Delimited => {
                ReaderKind::Spreadsheet
            }
            Self::Pdf => ReaderKind::Pdf,
            Self::Docx => ReaderKind::Docx,
            Self::Image => ReaderKind::Image,
            Self::Text => ReaderKind::Text,
            Self::Json => ReaderKind::Json,
            Self::Zip | Self::Tar | Self::Gzip | Self::SevenZ => ReaderKind::Archive,
            Self::Unknown => ReaderKind::Unknown,
        }
    }
}

const CFB_SIGNATURE: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// Detects the format of `bytes`, using `ext` only when no signature matches.
pub(crate) fn sniff(bytes: &[u8], ext: &str) -> Result<Detected, ReaderError> {
    if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
        return sniff_zip(bytes);
    }
    if bytes.starts_with(&CFB_SIGNATURE) {
        return sniff_cfb(bytes);
    }
    if bytes
        .get(..1024.min(bytes.len()))
        .is_some_and(|head| contains(head, b"%PDF-"))
    {
        return Ok(Detected::Pdf);
    }
    if is_image(bytes) {
        return Ok(Detected::Image);
    }
    if bytes.starts_with(&[0x1F, 0x8B]) {
        return Ok(Detected::Gzip);
    }
    if bytes.starts_with(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) {
        return Ok(Detected::SevenZ);
    }
    if bytes.get(257..262) == Some(b"ustar") {
        return Ok(Detected::Tar);
    }

    let text = std::str::from_utf8(strip_bom(bytes));
    if let Ok(text) = text
        && !text.as_bytes().contains(&0)
    {
        let head = text.trim_start();
        if head.starts_with('{') || head.starts_with('[') {
            return Ok(Detected::Json);
        }
        let ext = ext.to_ascii_lowercase();
        if ext == "csv" || ext == "tsv" {
            return Ok(Detected::Delimited);
        }
        return Ok(Detected::Text);
    }
    Ok(Detected::Unknown)
}

fn sniff_zip(bytes: &[u8]) -> Result<Detected, ReaderError> {
    let index = zip_index(bytes)?;
    if index.names.iter().any(|name| name == "xl/workbook.xml") {
        return Ok(Detected::Xlsx);
    }
    if index.names.iter().any(|name| name == "xl/workbook.bin") {
        return Ok(Detected::Xlsb);
    }
    if index.names.iter().any(|name| name == "word/document.xml") {
        return Ok(Detected::Docx);
    }
    if index.names.iter().any(|name| name == "mimetype") {
        let mut archive =
            zip::ZipArchive::new(Cursor::new(bytes)).map_err(|error| ReaderError::Corrupt {
                kind: ReaderKind::Archive,
                detail: format!("the zip central directory does not parse ({error})"),
            })?;
        if let Ok(member) = archive.by_name("mimetype") {
            let mut kind = String::new();
            if member.take(256).read_to_string(&mut kind).is_ok()
                && kind == "application/vnd.oasis.opendocument.spreadsheet"
            {
                return Ok(Detected::Ods);
            }
        }
    }
    Ok(Detected::Zip)
}

fn sniff_cfb(bytes: &[u8]) -> Result<Detected, ReaderError> {
    let file =
        cfb::CompoundFile::open(Cursor::new(bytes)).map_err(|error| ReaderError::Corrupt {
            kind: ReaderKind::Unknown,
            detail: format!("the compound file does not parse ({error})"),
        })?;
    for name in ["EncryptedPackage", "EncryptionInfo"] {
        if file.exists(name) {
            return Err(ReaderError::Unsupported {
                what: "encrypted document",
            });
        }
    }
    if file.exists("Workbook") || file.exists("Book") {
        Ok(Detected::Xls)
    } else {
        Ok(Detected::Unknown)
    }
}

fn is_image(bytes: &[u8]) -> bool {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || bytes.starts_with(b"II*\0")
        || bytes.starts_with(b"MM\0*")
    {
        return true;
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return true;
    }
    if bytes.starts_with(b"BM") {
        let header = bytes
            .get(14..18)
            .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
        if matches!(header, Some(12 | 40 | 52 | 56 | 108 | 124)) {
            return true;
        }
    }
    false
}

fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_win_over_a_wrong_extension() {
        assert_eq!(sniff(b"%PDF-1.7 ...", "txt").expect("pdf"), Detected::Pdf);
        assert_eq!(
            sniff(b"\x89PNG\r\n\x1a\n....", "jpg").expect("png"),
            Detected::Image
        );
        assert_eq!(sniff(b"GIF89a....", "bin").expect("gif"), Detected::Image);
        assert_eq!(
            sniff(b"RIFF\0\0\0\0WEBPVP8 ", "bin").expect("webp"),
            Detected::Image
        );
        assert_eq!(sniff(b"{\"a\": 1}", "txt").expect("json"), Detected::Json);
        assert_eq!(
            sniff(b"a,b\n1,2\n", "tsv").expect("csv"),
            Detected::Delimited
        );
        assert_eq!(sniff(b"hello", "bin").expect("text"), Detected::Text);
    }

    #[test]
    fn a_bmp_needs_the_dib_header() {
        let mut fake = b"BM".to_vec();
        fake.extend_from_slice(&[0; 12]);
        fake.extend_from_slice(&7_u32.to_le_bytes());
        fake.extend_from_slice(&[0; 32]);
        assert_eq!(sniff(&fake, "bin").expect("unknown"), Detected::Unknown);
        let mut real = b"BM".to_vec();
        real.extend_from_slice(&[0; 12]);
        real.extend_from_slice(&40_u32.to_le_bytes());
        real.extend_from_slice(&[0; 32]);
        assert_eq!(sniff(&real, "bin").expect("bmp"), Detected::Image);
    }

    #[test]
    fn a_nul_byte_is_not_text() {
        assert_eq!(
            sniff(b"hello\0world", "txt").expect("unknown"),
            Detected::Unknown
        );
    }

    #[test]
    fn signatures_for_the_archive_family() {
        assert_eq!(
            sniff(&[0x1F, 0x8B, 0x08], "bin").expect("gzip"),
            Detected::Gzip
        );
        assert_eq!(
            sniff(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C], "bin").expect("7z"),
            Detected::SevenZ
        );
        let mut tar = vec![0_u8; 500];
        tar[257..262].copy_from_slice(b"ustar");
        assert_eq!(sniff(&tar, "bin").expect("tar"), Detected::Tar);
    }
}
