//! Owned scraped field values (`plugin.md` §9.1), shared by plugin-host and the templates.
//!
//! A `FieldValue` is one validated value of a declared [`FieldType`]. The limits
//! are the ones a scraper must meet: `text` is at most 1 KiB of UTF-8, `number`
//! is finite, `time` is Unix epoch milliseconds and `list` holds at most 32 texts
//! of at most 1 KiB each.

use crate::action::SessionId;
use crate::field::FieldName;

/// One value a template cell can show, borrowed from the entry or the view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CellValue<'a> {
    /// Text.
    Text(&'a str),
    /// A finite or infinite number.
    Number(f64),
    /// A boolean.
    Bool(bool),
    /// Unix epoch milliseconds.
    Time(i64),
    /// A list of strings.
    List(&'a [String]),
    /// A byte count.
    Bytes(u64),
    /// The built-in `child_count`.
    Count(ChildCount),
    /// The built-in `kind`, as its display label.
    Kind(KindText<'a>),
}

/// The `kind` field's label, borrowed from the entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindText<'a> {
    /// A directory.
    Folder,
    /// A file whose extension is known.
    ExtFile(&'a str),
    /// A file without an extension.
    File,
    /// A symbolic link.
    Link,
    /// Anything else.
    Other,
}

impl std::fmt::Display for KindText<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Folder => formatter.write_str("Folder"),
            Self::File => formatter.write_str("File"),
            Self::Link => formatter.write_str("Link"),
            Self::Other => formatter.write_str("Other"),
            Self::ExtFile(ext) => {
                for character in ext.chars().flat_map(char::to_uppercase) {
                    formatter.write_str(character.encode_utf8(&mut [0; 4]))?;
                }
                formatter.write_str(" file")
            }
        }
    }
}

impl CellValue<'_> {
    /// The numeric view of the value, when it has one.
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(*value),
            Self::Bytes(bytes) => Some(*bytes as f64),
            Self::Count(count) => Some(f64::from(count.n)),
            Self::Time(time) => Some(*time as f64),
            _ => None,
        }
    }
}

/// A folder's item count, and whether it was cut at the limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChildCount {
    /// The number of children, capped.
    pub n: u32,
    /// Whether more children exist than `n` reports.
    pub cut: bool,
}

/// A folder's total size in bytes, and whether the walk was cut at the limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FolderSize {
    /// The bytes of every file inside, as far as the walk reached.
    pub bytes: u64,
    /// Whether the walk stopped at its entry limit.
    pub cut: bool,
}

/// One validated scraped value.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    /// `text`: at most 1 KiB of UTF-8.
    Text(String),
    /// `number`: a finite number.
    Number(f64),
    /// `bool`.
    Bool(bool),
    /// `time`: Unix epoch milliseconds.
    Time(i64),
    /// `list`: at most 32 texts.
    List(Vec<String>),
    /// `file`: a Session_Id of an entry at or below the scraped entry.
    File(SessionId),
}

/// The declared type of one scraped field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FieldType {
    /// `text`: a UTF-8 string of 0 to 1,024 bytes.
    Text,
    /// `number`: a Lua integer or a finite Lua float.
    Number,
    /// `bool`: `true` or `false`.
    Bool,
    /// `time`: Unix epoch milliseconds.
    Time,
    /// `list`: at most 32 texts of 0 to 1,024 bytes.
    List,
    /// `file`: a Session_Id of an entry at or below the scraped entry.
    File,
}

impl FieldType {
    /// The type's Lua spelling from `plugin.md` §9.1.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Number => "number",
            Self::Bool => "bool",
            Self::Time => "time",
            Self::List => "list",
            Self::File => "file",
        }
    }

    /// Parses the type's Lua spelling, case-sensitively.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "text" => Some(Self::Text),
            "number" => Some(Self::Number),
            "bool" => Some(Self::Bool),
            "time" => Some(Self::Time),
            "list" => Some(Self::List),
            "file" => Some(Self::File),
            _ => None,
        }
    }
}

/// One entry's validated fields, keyed by declared field name.
pub type FieldSet = std::collections::BTreeMap<FieldName, FieldValue>;
