//! Owned scraped field values (`plugin.md` §9.1), shared by plugin-host and the templates.
//!
//! A `FieldValue` is one validated value of a declared [`FieldType`]. The limits
//! are the ones a scraper must meet: `text` is at most 1 KiB of UTF-8, `number`
//! is finite, `time` is Unix epoch milliseconds and `list` holds at most 32 texts
//! of at most 1 KiB each.

use crate::field::FieldName;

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
            _ => None,
        }
    }
}

/// One entry's validated fields, keyed by declared field name.
pub type FieldSet = std::collections::BTreeMap<FieldName, FieldValue>;
