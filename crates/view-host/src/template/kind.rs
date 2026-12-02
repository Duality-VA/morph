//! Field cells and the `kind` label (`view.md` §6.1, decision Q4).

use engine_core::dto::EntryKind;
use view_model::field::FieldRef;
use view_model::format::{self, ZoneOffsets};
use view_model::value::FieldValue;

use crate::template::store::StoreEntry;

/// The `kind` field's text, borrowed from the entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindLabel<'a> {
    /// A directory.
    Folder,
    /// A file whose extension is known: `<EXT> file`.
    ExtFile(&'a str),
    /// A file without an extension.
    File,
    /// A symbolic link.
    Link,
    /// Anything the host does not classify further.
    Other,
}

impl<'a> KindLabel<'a> {
    /// The label for an entry.
    pub fn of(entry: &'a StoreEntry) -> Self {
        match entry.kind {
            EntryKind::Directory => Self::Folder,
            EntryKind::File if !entry.ext.is_empty() => Self::ExtFile(&entry.ext),
            EntryKind::File => Self::File,
            EntryKind::Symlink => Self::Link,
            EntryKind::Other => Self::Other,
            _ => Self::Other,
        }
    }

    /// The fixed text of every variant but [`Self::ExtFile`].
    pub fn as_static(self) -> Option<&'static str> {
        match self {
            Self::Folder => Some("Folder"),
            Self::ExtFile(_) => None,
            Self::File => Some("File"),
            Self::Link => Some("Link"),
            Self::Other => Some("Other"),
        }
    }

    /// The label's characters, produced without allocating.
    pub fn chars(self) -> KindChars<'a> {
        match self {
            Self::Folder => KindChars::Static("Folder".chars()),
            Self::ExtFile(ext) => KindChars::Ext(
                ext.chars()
                    .flat_map(char::to_uppercase as fn(char) -> std::char::ToUppercase)
                    .chain(" file".chars()),
            ),
            Self::File => KindChars::Static("File".chars()),
            Self::Link => KindChars::Static("Link".chars()),
            Self::Other => KindChars::Static("Other".chars()),
        }
    }
}

impl std::fmt::Display for KindLabel<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for character in self.chars() {
            formatter.write_str(character.encode_utf8(&mut [0; 4]))?;
        }
        Ok(())
    }
}

type ExtChars<'a> = std::iter::Chain<
    std::iter::FlatMap<
        std::str::Chars<'a>,
        std::char::ToUppercase,
        fn(char) -> std::char::ToUppercase,
    >,
    std::str::Chars<'static>,
>;

/// The iterator returned by [`KindLabel::chars`].
#[derive(Debug, Clone)]
pub enum KindChars<'a> {
    /// The fixed text of a variant.
    Static(std::str::Chars<'a>),
    /// An uppercased extension followed by ` file`.
    Ext(ExtChars<'a>),
}

impl Iterator for KindChars<'_> {
    type Item = char;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Static(chars) => chars.next(),
            Self::Ext(chars) => chars.next(),
        }
    }
}

/// One cell's content, ready for the table, tree or grid renderer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CellContent {
    /// No value: no Render_Note.
    Empty,
    /// One line of text.
    Text(String),
    /// The `check` icon.
    Check,
    /// One badge per list item.
    Badges(Vec<String>),
}

/// Formats one field reference for one entry.
pub fn cell_text(entry: &StoreEntry, field: &FieldRef, zone: &dyn ZoneOffsets) -> CellContent {
    match field {
        FieldRef::Name => CellContent::Text(entry.name.clone()),
        FieldRef::Size => entry
            .size
            .map(|size| CellContent::Text(format::size(size)))
            .unwrap_or(CellContent::Empty),
        FieldRef::Modified => entry
            .modified
            .map(|time| CellContent::Text(format::date(time, zone)))
            .unwrap_or(CellContent::Empty),
        FieldRef::Created => entry
            .created
            .map(|time| CellContent::Text(format::date(time, zone)))
            .unwrap_or(CellContent::Empty),
        FieldRef::Kind => CellContent::Text(KindLabel::of(entry).to_string()),
        FieldRef::Ext => {
            if entry.ext.is_empty() {
                CellContent::Empty
            } else {
                CellContent::Text(entry.ext.clone())
            }
        }
        FieldRef::ChildCount | FieldRef::Computed(_) => CellContent::Empty,
        FieldRef::Scraped(name) => match entry.fields.get(name) {
            None => CellContent::Empty,
            Some(FieldValue::Text(text)) => CellContent::Text(text.clone()),
            Some(FieldValue::Number(number)) => CellContent::Text(format_number(*number)),
            Some(FieldValue::Bool(true)) => CellContent::Check,
            Some(FieldValue::Bool(false)) => CellContent::Empty,
            Some(FieldValue::Time(time)) => CellContent::Text(format::date(*time, zone)),
            Some(FieldValue::List(items)) => CellContent::Badges(items.clone()),
        },
    }
}

fn format_number(number: f64) -> String {
    if number.is_finite() && number.fract() == 0.0 && number.abs() < 9_007_199_254_740_992.0 {
        format!("{}", number as i64)
    } else {
        format!("{number}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::dto::EntryKind;
    use view_model::action::SessionId;
    use view_model::field::FieldName;
    use view_model::format::FixedOffset;
    use view_model::value::FieldSet;

    fn entry(kind: EntryKind, ext: &str) -> StoreEntry {
        StoreEntry {
            id: SessionId::new("e1"),
            name: "report.pdf".to_owned(),
            kind,
            ext: ext.to_owned(),
            size: None,
            modified: None,
            created: None,
            fields: FieldSet::new(),
        }
    }

    #[test]
    fn kind_labels_match_the_decision() {
        assert_eq!(
            KindLabel::of(&entry(EntryKind::Directory, "")).to_string(),
            "Folder"
        );
        assert_eq!(
            KindLabel::of(&entry(EntryKind::File, "pdf")).to_string(),
            "PDF file"
        );
        assert_eq!(
            KindLabel::of(&entry(EntryKind::File, "")).to_string(),
            "File"
        );
        assert_eq!(
            KindLabel::of(&entry(EntryKind::Symlink, "")).to_string(),
            "Link"
        );
        assert_eq!(
            KindLabel::of(&entry(EntryKind::Other, "")).to_string(),
            "Other"
        );
    }

    #[test]
    fn cells_cover_the_field_references() {
        let mut file = entry(EntryKind::File, "pdf");
        file.size = Some(12_400);
        file.modified = Some(0);
        file.created = Some(0);

        assert_eq!(
            cell_text(&file, &FieldRef::Name, &FixedOffset::UTC),
            CellContent::Text("report.pdf".to_owned())
        );
        assert_eq!(
            cell_text(&file, &FieldRef::Size, &FixedOffset::UTC),
            CellContent::Text("12.4 kB".to_owned())
        );
        assert_eq!(
            cell_text(&file, &FieldRef::Kind, &FixedOffset::UTC),
            CellContent::Text("PDF file".to_owned())
        );
        assert_eq!(
            cell_text(&file, &FieldRef::Ext, &FixedOffset::UTC),
            CellContent::Text("pdf".to_owned())
        );
        assert_eq!(
            cell_text(&file, &FieldRef::Modified, &FixedOffset::UTC),
            CellContent::Text("1970-01-01 00:00".to_owned())
        );
        assert_eq!(
            cell_text(&file, &FieldRef::Created, &FixedOffset::UTC),
            CellContent::Text("1970-01-01 00:00".to_owned())
        );
    }

    #[test]
    fn scraped_values_are_formatted_by_type() {
        let mut file = entry(EntryKind::File, "");
        let title = FieldName::new("title").expect("valid field");
        let width = FieldName::new("width").expect("valid field");
        let done = FieldName::new("done").expect("valid field");
        let tags = FieldName::new("tags").expect("valid field");

        file.fields
            .insert(title.clone(), FieldValue::Text("Notes".to_owned()));
        file.fields.insert(width.clone(), FieldValue::Number(12.0));
        file.fields.insert(done.clone(), FieldValue::Bool(true));
        file.fields.insert(
            tags.clone(),
            FieldValue::List(vec!["a".to_owned(), "b".to_owned()]),
        );

        assert_eq!(
            cell_text(&file, &FieldRef::Scraped(title), &FixedOffset::UTC),
            CellContent::Text("Notes".to_owned())
        );
        assert_eq!(
            cell_text(&file, &FieldRef::Scraped(width), &FixedOffset::UTC),
            CellContent::Text("12".to_owned())
        );
        assert_eq!(
            cell_text(&file, &FieldRef::Scraped(done), &FixedOffset::UTC),
            CellContent::Check
        );
        assert_eq!(
            cell_text(&file, &FieldRef::Scraped(tags), &FixedOffset::UTC),
            CellContent::Badges(vec!["a".to_owned(), "b".to_owned()])
        );

        let missing = FieldName::new("missing").expect("valid field");
        assert_eq!(
            cell_text(&file, &FieldRef::Scraped(missing), &FixedOffset::UTC),
            CellContent::Empty
        );
    }
}
