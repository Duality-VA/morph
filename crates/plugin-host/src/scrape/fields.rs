//! Validation of one `run` result against the declared fields (Requirement 20).

use view_model::field::FieldName;
use view_model::value::FieldType;

use super::spec::ScraperSpec;
use super::{ScrapedFields, ScrapedValue};
use crate::convert::source::{KeyShape, Shape, Source};
use crate::session::{IdTable, SessionId};

/// The largest accepted `text` or `list` item.
pub(crate) const TEXT_LIMIT: usize = crate::limits::FIELD_TEXT_BYTES;
/// The most items a `list` may hold.
pub(crate) const LIST_LIMIT: usize = crate::limits::FIELD_LIST_ITEMS;

/// Why one returned key was dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum DropReason {
    /// The key is not a declared field name.
    Undeclared,
    /// The key is not a string.
    KeyNotString,
    /// The value is not of the declared type.
    WrongType,
    /// A `text` or list item is over 1,024 bytes.
    Oversize,
    /// A `text` or list item is not valid UTF-8.
    InvalidUtf8,
    /// A `number` is NaN or infinite.
    NonFinite,
    /// A `time` float is not integral.
    NonIntegralTime,
    /// A `list` is not a gapless sequence or has more than 32 items.
    NotSequence,
    /// A `file` id does not name the scraped entry or an entry below it.
    NotInScrapedEntry,
    /// A `file` id names a hidden entry while the toggle is off.
    HiddenEntry,
}

impl DropReason {
    /// The reason as a Diagnostic phrase.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Undeclared => "undeclared field",
            Self::KeyNotString => "non-string field key",
            Self::WrongType => "wrong type",
            Self::Oversize => "oversize",
            Self::InvalidUtf8 => "invalid UTF-8",
            Self::NonFinite => "non-finite number",
            Self::NonIntegralTime => "non-integral time",
            Self::NotSequence => "not a sequence",
            Self::NotInScrapedEntry => "not in the scraped entry",
            Self::HiddenEntry => "hidden entry",
        }
    }
}

/// The kept fields and the drops.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Validated {
    pub(crate) fields: ScrapedFields,
    pub(crate) drops: Vec<(String, DropReason)>,
}

/// Validates one `run` result. Total: it never panics and never truncates.
pub(crate) fn validate<S: Source>(
    value: &S,
    spec: &ScraperSpec,
    scraped: &SessionId,
    ids: &IdTable,
) -> Validated {
    let mut fields = ScrapedFields::new();
    let mut drops = Vec::new();
    let Shape::Table(table) = value.shape() else {
        return Validated { fields, drops };
    };
    let keys = match table.keys() {
        Ok(keys) => keys,
        Err(_) => return Validated { fields, drops },
    };
    for key in keys {
        let name = match &key {
            KeyShape::Str(bytes) => match std::str::from_utf8(bytes) {
                Ok(name) => name.to_owned(),
                Err(_) => {
                    drops.push((
                        String::from_utf8_lossy(bytes).into_owned(),
                        DropReason::InvalidUtf8,
                    ));
                    continue;
                }
            },
            _ => {
                drops.push(("<key>".to_owned(), DropReason::KeyNotString));
                continue;
            }
        };
        let Some(field_name) = FieldName::new(&name).ok() else {
            drops.push((name, DropReason::Undeclared));
            continue;
        };
        let Some(field_type) = spec.fields.get(&field_name) else {
            drops.push((name, DropReason::Undeclared));
            continue;
        };
        let read = match &key {
            KeyShape::Str(_) => table.get(&name),
            _ => table.get(&name),
        };
        let Ok(read) = read else {
            drops.push((name, DropReason::WrongType));
            continue;
        };
        match parse(*field_type, &read, scraped, ids) {
            Ok(value) => {
                fields.insert(field_name, value);
            }
            Err(reason) => drops.push((name, reason)),
        }
    }
    Validated { fields, drops }
}

fn parse<S: Source>(
    field_type: FieldType,
    value: &S,
    scraped: &SessionId,
    ids: &IdTable,
) -> Result<ScrapedValue, DropReason> {
    match field_type {
        FieldType::Text => match value.shape() {
            Shape::Str(bytes) => text(bytes.as_ref()).map(ScrapedValue::Text),
            _ => Err(DropReason::WrongType),
        },
        FieldType::Number => match value.shape() {
            Shape::Integer(value) => Ok(ScrapedValue::Integer(value)),
            Shape::Number(value) if value.is_finite() => Ok(ScrapedValue::Number(value)),
            Shape::Number(_) => Err(DropReason::NonFinite),
            _ => Err(DropReason::WrongType),
        },
        FieldType::Bool => match value.shape() {
            Shape::Bool(value) => Ok(ScrapedValue::Bool(value)),
            _ => Err(DropReason::WrongType),
        },
        FieldType::Time => match value.shape() {
            Shape::Integer(value) => Ok(ScrapedValue::Time(value)),
            Shape::Number(value) if value.is_finite() && value.fract() == 0.0 => {
                Ok(ScrapedValue::Time(value as i64))
            }
            Shape::Number(_) => Err(DropReason::NonIntegralTime),
            _ => Err(DropReason::WrongType),
        },
        FieldType::List => {
            let Shape::Table(table) = value.shape() else {
                return Err(DropReason::WrongType);
            };
            let keys = table.keys().map_err(|_| DropReason::WrongType)?;
            let integers: Vec<i64> = keys
                .iter()
                .filter_map(|key| match key {
                    KeyShape::Integer(value) => Some(*value),
                    _ => None,
                })
                .collect();
            if integers.len() != keys.len() || integers.len() > LIST_LIMIT {
                return Err(DropReason::NotSequence);
            }
            let length = integers.len() as i64;
            if (1..=length).any(|index| !integers.contains(&index)) {
                return Err(DropReason::NotSequence);
            }
            let mut items = Vec::with_capacity(integers.len());
            for index in 1..=length {
                let item = table.index(index).map_err(|_| DropReason::WrongType)?;
                let Shape::Str(bytes) = item.shape() else {
                    return Err(DropReason::WrongType);
                };
                items.push(text(bytes.as_ref())?);
            }
            Ok(ScrapedValue::List(items))
        }
        FieldType::File => match value.shape() {
            Shape::Str(bytes) => {
                let text =
                    std::str::from_utf8(bytes.as_ref()).map_err(|_| DropReason::InvalidUtf8)?;
                let id = SessionId::new(text);
                let Some(record) = ids.lookup(&id) else {
                    return Err(DropReason::NotInScrapedEntry);
                };
                let Some(owner) = ids.lookup(scraped) else {
                    return Err(DropReason::NotInScrapedEntry);
                };
                if !record.path.is_within(&owner.path) || record.depth < owner.depth {
                    return Err(DropReason::NotInScrapedEntry);
                }
                if record.hidden && !ids.show_hidden() {
                    return Err(DropReason::HiddenEntry);
                }
                Ok(ScrapedValue::File(id))
            }
            _ => Err(DropReason::WrongType),
        },
    }
}

fn text(bytes: &[u8]) -> Result<String, DropReason> {
    if bytes.len() > TEXT_LIMIT {
        return Err(DropReason::Oversize);
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| DropReason::InvalidUtf8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::source::OwnedSource;
    use crate::scrape::spec::ScraperSpec;
    use engine_core::VfsPath;
    use proptest::prelude::*;
    use std::collections::BTreeMap;
    use view_model::field::FieldName;
    use view_model::value::FieldType;

    fn spec() -> ScraperSpec {
        let mut fields = BTreeMap::new();
        for (name, kind) in [
            ("title", FieldType::Text),
            ("count", FieldType::Number),
            ("done", FieldType::Bool),
            ("when", FieldType::Time),
            ("tags", FieldType::List),
            ("poster", FieldType::File),
        ] {
            fields.insert(FieldName::new(name).expect("field"), kind);
        }
        ScraperSpec { version: 1, fields }
    }

    fn fixture() -> (IdTable, SessionId) {
        let mut table = IdTable::new();
        let provider = engine_core::ProviderId::new("test");
        let root = VfsPath::new(provider.clone(), std::env::temp_dir().join("morph-fields"))
            .expect("absolute");
        let (_, scraped) = table.open(root);
        (table, scraped)
    }

    fn entry(id: &str, name: &str, parent: &str) -> engine_core::Entry {
        let provider = engine_core::ProviderId::new("test");
        let path = VfsPath::new(
            provider,
            std::env::temp_dir()
                .join("morph-fields")
                .join(parent)
                .join(name),
        )
        .expect("absolute");
        engine_core::Entry {
            id: engine_core::EntryId::new(id),
            path,
            display_name: name.to_owned(),
            kind: engine_core::EntryKind::File,
            size: Some(4),
            modified_at: None,
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
            details: Default::default(),
        }
    }

    #[test]
    fn valid_values_are_kept_and_integer_and_float_stay_apart() {
        let source = OwnedSource::table()
            .with("title", OwnedSource::string("hi"))
            .with("count", OwnedSource::integer(3))
            .with("done", OwnedSource::boolean(true))
            .with("when", OwnedSource::number(1.0))
            .with(
                "tags",
                OwnedSource::table()
                    .with_index(1, OwnedSource::string("a"))
                    .with_index(2, OwnedSource::string("b")),
            );
        let (ids, scraped) = fixture();
        let validated = validate(&source, &spec(), &scraped, &ids);
        assert!(validated.drops.is_empty(), "{:?}", validated.drops);
        assert_eq!(validated.fields.len(), 5);
        assert!(matches!(
            validated
                .fields
                .get(&FieldName::new("count").expect("field")),
            Some(ScrapedValue::Integer(3))
        ));
        assert!(matches!(
            validated
                .fields
                .get(&FieldName::new("when").expect("field")),
            Some(ScrapedValue::Time(1))
        ));
    }

    #[test]
    fn every_rule_drops_with_one_reason() {
        let fields = [
            "count", "title", "title", "count", "count", "done", "when", "tags",
        ];
        let cases: Vec<(OwnedSource, DropReason)> = vec![
            (OwnedSource::string("x"), DropReason::WrongType),
            (OwnedSource::bytes(vec![0xFF]), DropReason::InvalidUtf8),
            (
                OwnedSource::bytes(vec![b'a'; TEXT_LIMIT + 1]),
                DropReason::Oversize,
            ),
            (OwnedSource::number(f64::NAN), DropReason::NonFinite),
            (OwnedSource::number(f64::INFINITY), DropReason::NonFinite),
            (OwnedSource::string("x"), DropReason::WrongType),
            (OwnedSource::number(1.5), DropReason::NonIntegralTime),
            (
                OwnedSource::table().with_index(2, OwnedSource::string("x")),
                DropReason::NotSequence,
            ),
        ];
        let (ids, scraped) = fixture();
        for ((source, reason), name) in cases.into_iter().zip(fields) {
            let table = OwnedSource::table().with(name, source);
            let validated = validate(&table, &spec(), &scraped, &ids);
            assert_eq!(validated.drops, vec![(name.to_owned(), reason)], "{name}");
        }
    }

    #[test]
    fn undeclared_and_non_string_keys_drop() {
        let table = OwnedSource::table()
            .with("other", OwnedSource::string("x"))
            .with_index(1, OwnedSource::string("x"));
        let (ids, scraped) = fixture();
        let validated = validate(&table, &spec(), &scraped, &ids);
        assert_eq!(validated.drops.len(), 2);
        assert!(
            validated
                .drops
                .iter()
                .any(|(_, reason)| *reason == DropReason::Undeclared)
        );
        assert!(
            validated
                .drops
                .iter()
                .any(|(_, reason)| *reason == DropReason::KeyNotString)
        );
    }

    #[test]
    fn a_file_value_must_be_the_scraped_entry_or_below_it() {
        let mut ids = IdTable::new();
        let provider = engine_core::ProviderId::new("test");
        let root = VfsPath::new(provider.clone(), std::env::temp_dir().join("morph-fields"))
            .expect("absolute");
        let (_, location) = ids.open(root.clone());
        let game_path = root.join("game").expect("child");
        let game = engine_core::Entry {
            id: engine_core::EntryId::new("game"),
            path: game_path.clone(),
            display_name: "game".to_owned(),
            kind: engine_core::EntryKind::Directory,
            size: None,
            modified_at: None,
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
            details: Default::default(),
        };
        let game_id = ids.entry_id(&game, 1);
        let poster_id = ids.entry_id(&entry("poster", "poster.png", "game"), 2);
        let sibling_id = ids.entry_id(&entry("sibling", "poster.png", "other"), 1);
        let own_file_id = ids.entry_id(&entry("own", "own.txt", "game"), 2);

        let with = |value: &str| {
            let source = OwnedSource::table().with("poster", OwnedSource::string(value));
            validate(&source, &spec(), &game_id, &ids)
        };
        assert!(with(game_id.as_str()).drops.is_empty(), "the folder itself");
        assert!(
            with(poster_id.as_str()).drops.is_empty(),
            "an entry below it"
        );
        assert_eq!(
            with(sibling_id.as_str()).drops,
            vec![("poster".to_owned(), DropReason::NotInScrapedEntry)]
        );
        assert_eq!(
            with(location.as_str()).drops,
            vec![("poster".to_owned(), DropReason::NotInScrapedEntry)]
        );
        assert_eq!(
            with("not-an-id").drops,
            vec![("poster".to_owned(), DropReason::NotInScrapedEntry)]
        );

        // A file entry may only point at itself.
        assert!(
            validate(
                &OwnedSource::table().with("poster", OwnedSource::string(own_file_id.as_str())),
                &spec(),
                &own_file_id,
                &ids
            )
            .drops
            .is_empty()
        );
        assert_eq!(
            validate(
                &OwnedSource::table().with("poster", OwnedSource::string(poster_id.as_str())),
                &spec(),
                &own_file_id,
                &ids
            )
            .drops,
            vec![("poster".to_owned(), DropReason::NotInScrapedEntry)]
        );

        // An id from an ended session no longer resolves.
        let (_, _) = ids.open(root);
        assert_eq!(
            validate(
                &OwnedSource::table().with("poster", OwnedSource::string(poster_id.as_str())),
                &spec(),
                &game_id,
                &ids
            )
            .drops,
            vec![("poster".to_owned(), DropReason::NotInScrapedEntry)]
        );
    }

    fn scoping_fixture() -> (IdTable, SessionId, Vec<String>, Vec<String>) {
        let mut ids = IdTable::new();
        let provider = engine_core::ProviderId::new("test");
        let root =
            VfsPath::new(provider, std::env::temp_dir().join("morph-fields")).expect("absolute");
        let (_, location) = ids.open(root.clone());
        let game = engine_core::Entry {
            id: engine_core::EntryId::new("game"),
            path: root.join("game").expect("child"),
            display_name: "game".to_owned(),
            kind: engine_core::EntryKind::Directory,
            size: None,
            modified_at: None,
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
            details: Default::default(),
        };
        let game_id = ids.entry_id(&game, 1);
        let child = ids.entry_id(&entry("child", "poster.png", "game"), 2);
        let sibling = ids.entry_id(&entry("sibling", "poster.png", "other"), 1);
        (
            ids,
            game_id.clone(),
            vec![game_id.as_str().to_owned(), child.as_str().to_owned()],
            vec![sibling.as_str().to_owned(), location.as_str().to_owned()],
        )
    }

    // Feature: plugin-mode, Property 25: `file` field values are always scoped
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn a_file_value_is_kept_only_when_it_is_in_the_scraped_entry(
            arbitrary in "\\PC{0,24}",
            allowed_pick in 0_usize..2,
            denied_pick in 0_usize..2,
        ) {
            let (ids, scraped, allowed, denied) = scoping_fixture();
            let owner = ids.lookup(&scraped).expect("owner").path.clone();
            for candidate in [&allowed[allowed_pick], &denied[denied_pick], &arbitrary] {
                let source = OwnedSource::table()
                    .with("poster", OwnedSource::string(candidate));
                let validated = validate(&source, &spec(), &scraped, &ids);
                match validated.fields.get(&FieldName::new("poster").expect("field")) {
                    Some(ScrapedValue::File(id)) => {
                        let record = ids.lookup(id).expect("kept id resolves");
                        prop_assert!(record.path.is_within(&owner));
                        prop_assert!(record.depth >= ids.lookup(&scraped).expect("owner").depth);
                    }
                    Some(_) => prop_assert!(false, "a poster must be a file value"),
                    None => {
                        prop_assert!(
                            validated.drops.iter().any(|(name, reason)| name == "poster"
                                && *reason == DropReason::NotInScrapedEntry),
                            "{:?}",
                            validated.drops
                        );
                    }
                }
            }
        }
    }

    // Feature: plugin-render-actions-scrapers, Property 7: Field validation is total and sound
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn validation_never_panics_and_every_drop_has_one_reason(
            text in proptest::collection::vec(any::<u8>(), 0..2_000),
            number in any::<f64>(),
            key in "\\PC{0,30}",
            items in proptest::collection::vec(
                proptest::collection::vec(any::<u8>(), 0..1_100),
                0..34,
            ),
        ) {
            let tags = OwnedSource::table();
            for (index, item) in items.into_iter().enumerate() {
                tags.set_index(index as i64 + 1, OwnedSource::bytes(item));
            }
            let table = OwnedSource::table()
                .with("title", OwnedSource::bytes(text))
                .with("count", OwnedSource::number(number))
                .with("tags", tags)
                .with(&key, OwnedSource::boolean(true));
            let (ids, scraped) = fixture();
            let validated = validate(&table, &spec(), &scraped, &ids);
            let drops = validated.drops.len();
            prop_assert!(drops <= 4);
            for (_, reason) in &validated.drops {
                prop_assert!(!reason.as_str().is_empty());
            }
            for name in validated.fields.keys() {
                prop_assert!(spec().fields.contains_key(name));
            }
        }
    }
}
