//! Field cells and the `kind` label (`view.md` §6.1, decision Q4).

use engine_core::dto::EntryKind;
use view_model::field::FieldRef;
use view_model::format::{self, FormatTime, Formatted, ZoneOffsets};
use view_model::template::{ColumnSpec, FolderCell};
use view_model::tokens::Tone;
use view_model::value::{CellValue, ChildCount, FieldValue, FolderSize, KindText};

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

/// One drawn cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    /// The content.
    pub content: CellContent,
    /// The rule's tone.
    pub tone: Option<Tone>,
    /// Whether the text is drawn inside a badge.
    pub badge: bool,
    /// Whether the column's format did not fit the value.
    pub misfit: bool,
}

/// The `CellValue` of one field, borrowed from the entry.
pub fn value_of<'e>(entry: &'e StoreEntry, field: &FieldRef) -> Option<CellValue<'e>> {
    match field {
        FieldRef::Name => Some(CellValue::Text(&entry.name)),
        FieldRef::Size => entry.size.map(CellValue::Bytes),
        FieldRef::Modified => entry.modified.map(CellValue::Time),
        FieldRef::Created => entry.created.map(CellValue::Time),
        FieldRef::Accessed => entry.accessed.map(CellValue::Time),
        FieldRef::Mode => entry.mode.as_deref().map(CellValue::Text),
        FieldRef::Owner => entry.owner.as_deref().map(CellValue::Text),
        FieldRef::Group => entry.group.as_deref().map(CellValue::Text),
        FieldRef::Attributes => entry.attributes.as_deref().map(CellValue::Text),
        FieldRef::Kind => Some(CellValue::Kind(match entry.kind {
            EntryKind::Directory => KindText::Folder,
            EntryKind::File if !entry.ext.is_empty() => KindText::ExtFile(&entry.ext),
            EntryKind::File => KindText::File,
            EntryKind::Symlink => KindText::Link,
            _ => KindText::Other,
        })),
        FieldRef::Ext => Some(CellValue::Text(&entry.ext)),
        FieldRef::ChildCount => match (entry.kind, entry.child_count) {
            (EntryKind::Directory, Some(count)) => Some(CellValue::Count(count)),
            _ => None,
        },
        FieldRef::Computed(_) => None,
        FieldRef::Scraped(name) => match entry.fields.get(name)? {
            FieldValue::Text(text) => Some(CellValue::Text(text)),
            FieldValue::Number(number) => Some(CellValue::Number(*number)),
            FieldValue::Bool(value) => Some(CellValue::Bool(*value)),
            FieldValue::Time(time) => Some(CellValue::Time(*time)),
            FieldValue::List(items) => Some(CellValue::List(items)),
            FieldValue::File(id) => entry.file_names.get(id).map(|name| CellValue::Text(name)),
        },
    }
}

/// Formats and rules one cell the way the template draws it.
pub fn cell(entry: &StoreEntry, column: &ColumnSpec, at: FormatTime<'_>) -> Cell {
    let own = value_of(entry, &column.field);
    if let Some(computed) = &column.computed {
        let from_value = value_of(entry, &computed.from);
        let matched = view_model::rules::first_match(
            &column.rules,
            |field| match field {
                Some(field) => value_of(entry, field),
                None => from_value,
            },
            at.now_ms,
        );
        let (content, tone, badge) = match matched {
            Some(index) => {
                let effect = &column.rules[index].effect;
                let content = match &effect.text {
                    Some(text) => CellContent::Text(text.clone()),
                    None => match value_of(entry, &computed.from) {
                        Some(value) => content_of(entry, column, &value, &computed.from, at),
                        None => CellContent::Empty,
                    },
                };
                (content, effect.tone, effect.badge)
            }
            None => {
                let effect = &computed.default;
                let content = match &effect.text {
                    Some(text) => CellContent::Text(text.clone()),
                    None => CellContent::Empty,
                };
                (content, effect.tone, effect.badge)
            }
        };
        return Cell {
            content,
            tone,
            badge,
            misfit: false,
        };
    }

    let (mut content, misfit) = match &column.format {
        Some(format) => match own {
            Some(value) => match format::apply(format, &value, at) {
                Formatted::Text(text) => (CellContent::Text(text), false),
                Formatted::Misfit(text) => (CellContent::Text(text), true),
            },
            // A lazy folder value that is still loading says so instead of
            // looking unsupported.
            None if pending_folder_value(entry, column) => {
                (CellContent::Text("\u{2026}".to_owned()), false)
            }
            None => (CellContent::Empty, false),
        },
        None => (default_content(entry, column, at.zone), false),
    };

    let matched = view_model::rules::first_match(
        &column.rules,
        |field| match field {
            Some(field) => value_of(entry, field),
            None => own,
        },
        at.now_ms,
    );
    let mut tone = None;
    let mut badge = false;
    if let Some(effect) = matched.map(|index| &column.rules[index].effect) {
        tone = effect.tone;
        badge = effect.badge;
        if let Some(text) = &effect.text
            && !matches!(column.field, FieldRef::Name)
        {
            content = CellContent::Text(text.clone());
        }
    }
    Cell {
        content,
        tone,
        badge,
        misfit,
    }
}

fn content_of(
    entry: &StoreEntry,
    column: &ColumnSpec,
    value: &CellValue<'_>,
    field: &FieldRef,
    at: FormatTime<'_>,
) -> CellContent {
    match &column.format {
        Some(format) => match format::apply(format, value, at) {
            Formatted::Text(text) | Formatted::Misfit(text) => CellContent::Text(text),
        },
        None => match field {
            FieldRef::Size if column.folders == FolderCell::Count => {
                // An Items column belongs to folders; a file has no item
                // count, so it leaves the cell blank instead of showing its
                // own size.
                match (entry.kind, entry.child_count) {
                    (EntryKind::Directory, Some(count)) => CellContent::Text(count_text(count)),
                    (EntryKind::Directory, None) => CellContent::Text("\u{2026}".to_owned()),
                    _ => CellContent::Empty,
                }
            }
            FieldRef::Size if column.folders == FolderCell::Size => {
                match (entry.kind, entry.folder_size) {
                    (EntryKind::Directory, Some(size)) => {
                        CellContent::Text(folder_size_text(size))
                    }
                    // The walk is queued; an ellipsis says the size is coming.
                    (EntryKind::Directory, None) => CellContent::Text("\u{2026}".to_owned()),
                    _ => cell_text(entry, field, at.zone),
                }
            }
            _ => cell_text(entry, field, at.zone),
        },
    }
}

/// Whether a folder's cell is waiting on a lazy count or size.
fn pending_folder_value(entry: &StoreEntry, column: &ColumnSpec) -> bool {
    if entry.kind != EntryKind::Directory {
        return false;
    }
    match column.field {
        FieldRef::ChildCount => entry.child_count.is_none(),
        FieldRef::Size => match column.folders {
            FolderCell::Count => entry.child_count.is_none(),
            FolderCell::Size => entry.folder_size.is_none(),
            FolderCell::Default => false,
        },
        _ => false,
    }
}

fn default_content(entry: &StoreEntry, column: &ColumnSpec, zone: &dyn ZoneOffsets) -> CellContent {
    if matches!(column.field, FieldRef::Size) && column.folders == FolderCell::Count {
        return match (entry.kind, entry.child_count) {
            (EntryKind::Directory, Some(count)) => CellContent::Text(count_text(count)),
            (EntryKind::Directory, None) => CellContent::Text("\u{2026}".to_owned()),
            _ => CellContent::Empty,
        };
    }
    if matches!(column.field, FieldRef::Size)
        && column.folders == FolderCell::Size
        && entry.kind == EntryKind::Directory
    {
        return match entry.folder_size {
            Some(size) => CellContent::Text(folder_size_text(size)),
            None => CellContent::Text("\u{2026}".to_owned()),
        };
    }
    cell_text(entry, &column.field, zone)
}

/// The folder-size cell text, with `≥` when the walk was cut.
pub fn folder_size_text(size: FolderSize) -> String {
    let text = format::size(size.bytes);
    if size.cut {
        format!("\u{2265} {text}")
    } else {
        text
    }
}

/// The folder-count cell text, with `+` when the count was cut.
pub fn count_text(count: ChildCount) -> String {
    let text = format::count(u64::from(count.n), "item");
    if count.cut {
        text.replacen(' ', "+ ", 1)
    } else {
        text
    }
}

/// A line of text, or an empty cell when there is none.
fn text_or_empty(text: Option<&str>) -> CellContent {
    text.map_or(CellContent::Empty, |text| {
        CellContent::Text(text.to_owned())
    })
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
        FieldRef::Accessed => entry
            .accessed
            .map(|time| CellContent::Text(format::date(time, zone)))
            .unwrap_or(CellContent::Empty),
        FieldRef::Mode => text_or_empty(entry.mode.as_deref()),
        FieldRef::Owner => text_or_empty(entry.owner.as_deref()),
        FieldRef::Group => text_or_empty(entry.group.as_deref()),
        FieldRef::Attributes => text_or_empty(entry.attributes.as_deref()),
        FieldRef::Kind => CellContent::Text(KindLabel::of(entry).to_string()),
        FieldRef::Ext => {
            if entry.ext.is_empty() {
                CellContent::Empty
            } else {
                CellContent::Text(entry.ext.clone())
            }
        }
        // `child_count` means a folder's item count: a file has none, and a
        // folder whose listing is still queued says so with an ellipsis.
        FieldRef::ChildCount => match (entry.kind, entry.child_count) {
            (EntryKind::Directory, Some(count)) => CellContent::Text(count_text(count)),
            (EntryKind::Directory, None) => CellContent::Text("\u{2026}".to_owned()),
            _ => CellContent::Empty,
        },
        FieldRef::Computed(_) => CellContent::Empty,
        FieldRef::Scraped(name) => match entry.fields.get(name) {
            None => CellContent::Empty,
            Some(FieldValue::Text(text)) => CellContent::Text(text.clone()),
            Some(FieldValue::Number(number)) => CellContent::Text(format_number(*number)),
            Some(FieldValue::Bool(true)) => CellContent::Check,
            Some(FieldValue::Bool(false)) => CellContent::Empty,
            Some(FieldValue::Time(time)) => CellContent::Text(format::date(*time, zone)),
            Some(FieldValue::List(items)) => CellContent::Badges(items.clone()),
            Some(FieldValue::File(id)) => match entry.file_names.get(id) {
                Some(name) => CellContent::Text(name.clone()),
                None => CellContent::Empty,
            },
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
    use view_model::action::SessionId;
    use view_model::field::FieldName;
    use view_model::format::FixedOffset;
    use view_model::template::ColumnAlign;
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
            accessed: None,
            mode: None,
            owner: None,
            group: None,
            attributes: None,
            fields: FieldSet::new(),
            child_count: None,
            folder_size: None,
            file_names: std::collections::HashMap::new(),
            icon: None,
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

    fn default_column(field: FieldRef) -> ColumnSpec {
        ColumnSpec::of(
            field,
            std::num::NonZeroU16::new(1).expect("one"),
            ColumnAlign::Start,
        )
    }

    #[test]
    fn a_count_format_renders_folders_with_the_item_noun() {
        let mut folder = entry(EntryKind::Directory, "");
        folder.child_count = Some(ChildCount { n: 1, cut: false });
        let mut column = default_column(FieldRef::Size);
        column.folders = FolderCell::Count;
        let drawn = cell(
            &folder,
            &column,
            FormatTime {
                zone: &FixedOffset::UTC,
                now_ms: 0,
            },
        );
        assert_eq!(drawn.content, CellContent::Text("1 item".to_owned()));

        folder.child_count = Some(ChildCount {
            n: 10_000,
            cut: true,
        });
        let drawn = cell(
            &folder,
            &column,
            FormatTime {
                zone: &FixedOffset::UTC,
                now_ms: 0,
            },
        );
        assert_eq!(drawn.content, CellContent::Text("10,000+ items".to_owned()));
    }

    #[test]
    fn a_format_misfit_keeps_the_plain_text() {
        let mut file = entry(EntryKind::File, "");
        let title = FieldName::new("title").expect("valid field");
        file.fields
            .insert(title.clone(), FieldValue::Text("abc".to_owned()));
        let mut column = default_column(FieldRef::Scraped(title));
        column.format = Some(view_model::template::ColumnFormat::Money { currency: None });
        let drawn = cell(
            &file,
            &column,
            FormatTime {
                zone: &FixedOffset::UTC,
                now_ms: 0,
            },
        );
        assert!(drawn.misfit);
        assert_eq!(drawn.content, CellContent::Text("abc".to_owned()));
    }

    #[test]
    fn a_rule_sets_the_tone_badge_and_text() {
        use view_model::rules::{CellRule, Condition, Num, RuleEffect, RuleTest};

        let mut file = entry(EntryKind::File, "");
        let amount = FieldName::new("amount").expect("valid field");
        file.fields
            .insert(amount.clone(), FieldValue::Number(-12.5));
        let mut column = default_column(FieldRef::Scraped(amount));
        column.rules = vec![CellRule {
            test: RuleTest {
                field: None,
                condition: Condition::Lt(Num::new(0.0).expect("finite")),
            },
            effect: RuleEffect {
                tone: Some(Tone::Danger),
                badge: true,
                text: Some("Overdue".to_owned()),
            },
        }];
        let drawn = cell(
            &file,
            &column,
            FormatTime {
                zone: &FixedOffset::UTC,
                now_ms: 0,
            },
        );
        assert_eq!(drawn.content, CellContent::Text("Overdue".to_owned()));
        assert_eq!(drawn.tone, Some(Tone::Danger));
        assert!(drawn.badge);
    }

    #[test]
    fn a_computed_cell_uses_the_matching_rule_or_its_default() {
        use view_model::rules::{CellRule, Condition, RuleEffect, RuleTest};
        use view_model::template::ComputedSpec;

        let mut file = entry(EntryKind::File, "");
        let paid = FieldName::new("paid").expect("valid field");
        file.fields.insert(paid.clone(), FieldValue::Bool(true));
        let mut column = default_column(FieldRef::Computed(
            FieldName::new("status").expect("valid field"),
        ));
        column.computed = Some(ComputedSpec {
            from: FieldRef::Name,
            default: RuleEffect {
                text: Some("Open".to_owned()),
                ..Default::default()
            },
        });
        column.rules = vec![
            CellRule {
                test: RuleTest {
                    field: Some(FieldRef::Scraped(paid)),
                    condition: Condition::Equals(view_model::rules::Literal::Bool(true)),
                },
                effect: RuleEffect {
                    tone: Some(Tone::Success),
                    text: Some("Paid".to_owned()),
                    ..Default::default()
                },
            },
            CellRule {
                test: RuleTest {
                    field: None,
                    condition: Condition::Contains("report".to_owned()),
                },
                effect: RuleEffect {
                    tone: Some(Tone::Danger),
                    text: Some("Overdue".to_owned()),
                    ..Default::default()
                },
            },
        ];
        let drawn = cell(
            &file,
            &column,
            FormatTime {
                zone: &FixedOffset::UTC,
                now_ms: 0,
            },
        );
        assert_eq!(drawn.content, CellContent::Text("Paid".to_owned()));
        assert_eq!(drawn.tone, Some(Tone::Success));

        file.fields.clear();
        let drawn = cell(
            &file,
            &column,
            FormatTime {
                zone: &FixedOffset::UTC,
                now_ms: 0,
            },
        );
        assert_eq!(drawn.content, CellContent::Text("Overdue".to_owned()));
        assert_eq!(drawn.tone, Some(Tone::Danger));
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(128))]

        // Feature: plugin-mode, Property 14: Default formats reproduce today's cell text
        #[test]
        fn default_formats_reproduce_cell_text(
            name in "[a-zA-Z0-9 ._-]{0,24}",
            size in proptest::option::of(0_u64..1_000_000_000),
            modified in proptest::option::of(-1_000_000_000_i64..2_000_000_000),
            field in proptest::sample::select(vec![
                FieldRef::Name,
                FieldRef::Size,
                FieldRef::Modified,
                FieldRef::Created,
                FieldRef::Kind,
                FieldRef::Ext,
            ]),
        ) {
            let mut file = StoreEntry {
                id: SessionId::new("e1"),
                name: name.clone(),
                kind: EntryKind::File,
                ext: "txt".to_owned(),
                size,
                modified,
                created: modified,
                accessed: None,
                mode: None,
                owner: None,
                group: None,
                attributes: None,
                fields: FieldSet::new(),
                child_count: None,
                folder_size: None,
                file_names: std::collections::HashMap::new(),
                icon: None,
            };
            let column = default_column(field);
            let at = FormatTime { zone: &FixedOffset::UTC, now_ms: 0 };
            let value = cell(&file, &column, at);
            let oracle = cell_text(&file, &column.field, at.zone);
            proptest::prop_assert_eq!(value.content, oracle);
            proptest::prop_assert!(!value.misfit);

            file.kind = EntryKind::Directory;
            let value = cell(&file, &column, at);
            let oracle = cell_text(&file, &column.field, at.zone);
            proptest::prop_assert_eq!(value.content, oracle);
        }
    }
}
