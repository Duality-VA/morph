//! The Readers: bounded, panic-safe parsing of one file's bytes.
//!
//! Why this file exists: `doc.read` and `peek_file` need one place that turns
//! bytes into generic structure without naming a domain word. Every reader
//! returns the same [`ReaderResult`], and [`read_bytes`] is the only entry
//! point callers use.

use std::collections::BTreeMap;

pub(crate) mod archive;
pub(crate) mod bounds;
pub(crate) mod date;
pub(crate) mod delimited;
pub(crate) mod docx;
pub(crate) mod image;
pub(crate) mod json;
pub(crate) mod pdf;
pub(crate) mod pool;
pub(crate) mod print;
pub(crate) mod sniff;
pub(crate) mod spreadsheet;
pub(crate) mod text;

use crate::limits::READER_INPUT_BYTES;
pub use bounds::{Bounds, Deadline, InflateBudget, OutputBudget};
pub use pool::{ReadJob, ReaderPool};
pub use print::text_form;

/// What kind of content a Reader found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReaderKind {
    /// A spreadsheet: xlsx, xlsb, xls, ods, csv or tsv.
    Spreadsheet,
    /// A PDF document.
    Pdf,
    /// A docx document.
    Docx,
    /// An image header.
    Image,
    /// UTF-8 text or Markdown.
    Text,
    /// A JSON document.
    Json,
    /// An archive index.
    Archive,
    /// A file no Reader recognises.
    Unknown,
}

/// One metadata value a Reader reports.
#[derive(Debug, Clone, PartialEq)]
pub enum MetaValue {
    /// A text value.
    Text(String),
    /// A whole number.
    Integer(i64),
    /// A decimal number.
    Number(f64),
    /// A boolean.
    Bool(bool),
    /// An ordered list.
    List(Vec<MetaValue>),
    /// A keyed map.
    Map(BTreeMap<String, MetaValue>),
}

/// One table a Reader returns.
#[derive(Debug, Clone, PartialEq)]
pub struct ReaderTable {
    /// The table's name.
    pub name: String,
    /// The width of the widest row.
    pub columns: u32,
    /// The rows, each cut to the cell and text limits.
    pub rows: Vec<Vec<Cell>>,
    /// Set when every cell of the first row is non-empty text.
    pub header: Option<Vec<String>>,
}

/// One spreadsheet cell.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    /// An empty cell.
    Empty,
    /// A text cell.
    Text(String),
    /// A whole-number cell.
    Integer(i64),
    /// A decimal-number cell.
    Number(f64),
    /// A boolean cell.
    Bool(bool),
}

impl Cell {
    /// The cell's text for the bounded print form.
    pub(crate) fn display(&self) -> String {
        match self {
            Self::Empty => String::new(),
            Self::Text(text) => text.clone(),
            Self::Integer(value) => value.to_string(),
            Self::Number(value) => {
                if value.fract() == 0.0 && value.is_finite() {
                    format!("{value:.0}")
                } else {
                    value.to_string()
                }
            }
            Self::Bool(value) => value.to_string(),
        }
    }
}

/// The options one read accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadOpts {
    /// The sheets to return, by name or 1-based index. Empty means the first.
    pub sheets: Vec<SheetSel>,
    /// Rows per returned sheet.
    pub max_rows: u32,
    /// Bytes of text.
    pub max_text: u32,
    /// PDF pages to read.
    pub pages: u8,
    /// The entry's file name, used to name a delimited table after its stem.
    pub name: Option<String>,
}

impl Default for ReadOpts {
    fn default() -> Self {
        Self {
            sheets: Vec::new(),
            max_rows: 200,
            max_text: 16 * 1024,
            pages: 3,
            name: None,
        }
    }
}

/// How a caller selects a sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SheetSel {
    /// By sheet name.
    Name(String),
    /// By 1-based position.
    Index(u32),
}

/// Why a Reader produced no result.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReaderError {
    /// A size, member, inflate or ratio bound was crossed.
    #[error("TooLarge: {limit}")]
    TooLarge {
        /// The bound that was crossed.
        limit: &'static str,
    },
    /// The deadline passed.
    #[error("Timeout")]
    Timeout,
    /// A recognised format the Reader cannot read.
    #[error("Unsupported: {what}")]
    Unsupported {
        /// A short reason that names no path.
        what: &'static str,
    },
    /// A recognised signature whose content does not parse.
    #[error("Corrupt: {detail}")]
    Corrupt {
        /// The kind that was being read.
        kind: ReaderKind,
        /// A short reason that names no path.
        detail: String,
    },
    /// A Reader panicked.
    #[error("Internal: {kind:?} reader panicked")]
    Internal {
        /// The kind that was being read.
        kind: ReaderKind,
    },
}

/// The bytes one Reader returns.
#[derive(Debug, Clone, PartialEq)]
pub struct ReaderResult {
    /// The detected kind.
    pub kind: ReaderKind,
    /// Format metadata.
    pub meta: BTreeMap<String, MetaValue>,
    /// Text content, when the kind has any.
    pub text: Option<String>,
    /// Tables.
    pub tables: Vec<ReaderTable>,
    /// Whether any bound cut the result.
    pub truncated: bool,
}

impl ReaderResult {
    /// An empty result of one kind.
    pub(crate) fn new(kind: ReaderKind) -> Self {
        Self {
            kind,
            meta: BTreeMap::new(),
            text: None,
            tables: Vec::new(),
            truncated: false,
        }
    }
}

/// Reads one file's bytes. Pure apart from allocation: no filesystem call and
/// no global state.
///
/// `ext` is the entry's extension without the dot, used only when no content
/// signature matched.
pub fn read_bytes(
    bytes: &[u8],
    ext: &str,
    opts: &ReadOpts,
    bounds: &mut Bounds,
) -> Result<ReaderResult, ReaderError> {
    if bytes.len() as u64 > READER_INPUT_BYTES {
        return Err(ReaderError::TooLarge { limit: "input" });
    }
    #[cfg(feature = "test-hooks")]
    match ext {
        "panic" => panic!("reader test panic"),
        "slow" => std::thread::sleep(std::time::Duration::from_millis(300)),
        _ => {}
    }
    bounds.deadline.check()?;
    let detected = sniff::sniff(bytes, ext)?;
    let mut result = match detected {
        sniff::Detected::Text => text::read(bytes, opts, bounds),
        sniff::Detected::Json => json::read(bytes, opts, bounds),
        sniff::Detected::Delimited => delimited::read(bytes, ext, opts, bounds),
        sniff::Detected::Xlsx
        | sniff::Detected::Xlsb
        | sniff::Detected::Xls
        | sniff::Detected::Ods => spreadsheet::read(detected, bytes, opts, bounds),
        sniff::Detected::Pdf => pdf::read(bytes, opts, bounds),
        sniff::Detected::Docx => docx::read(bytes, opts, bounds),
        sniff::Detected::Image => image::read(bytes, opts, bounds),
        sniff::Detected::Zip
        | sniff::Detected::Tar
        | sniff::Detected::Gzip
        | sniff::Detected::SevenZ => archive::read(detected, bytes, opts, bounds),
        sniff::Detected::Unknown => {
            let mut result = ReaderResult::new(ReaderKind::Unknown);
            result
                .meta
                .insert("size".to_owned(), MetaValue::Integer(bytes.len() as i64));
            result
                .meta
                .insert("ext".to_owned(), MetaValue::Text(ext.to_ascii_lowercase()));
            Ok(result)
        }
    }?;
    bounds.output.fit(&mut result);
    Ok(result)
}

/// Detects the content kind without parsing the body.
///
/// The detection is deterministic and is what [`read_bytes`] uses.
pub fn detect_kind(bytes: &[u8], ext: &str) -> ReaderKind {
    match sniff::sniff(bytes, ext) {
        Ok(detected) => detected.kind(),
        Err(_) => ReaderKind::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_input_reads_as_empty_text() {
        let mut bounds = Bounds::unbounded();
        let result = read_bytes(b"", "bin", &ReadOpts::default(), &mut bounds).expect("text");
        assert_eq!(result.kind, ReaderKind::Text);
        assert_eq!(result.text.as_deref(), Some(""));
    }

    #[test]
    fn kind_detection_is_stable() {
        assert_eq!(detect_kind(b"", "txt"), ReaderKind::Text);
        assert_eq!(detect_kind(b"{\"a\":1}", "json"), ReaderKind::Json);
        assert_eq!(detect_kind(b"a;b\n1;2\n", "csv"), ReaderKind::Spreadsheet);
        assert_eq!(
            detect_kind(b"\x89PNG\r\n\x1a\n...", "bin"),
            ReaderKind::Image
        );
        assert_eq!(detect_kind(b"%PDF-1.7", "pdf"), ReaderKind::Pdf);
    }
}
