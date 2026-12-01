//! Validation of one `run` result against the declared fields (Requirement 20).

use view_model::field::FieldName;
use view_model::value::FieldType;

use super::spec::ScraperSpec;
use super::{ScrapedFields, ScrapedValue};
use crate::convert::source::{KeyShape, Shape, Source};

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
pub(crate) fn validate<S: Source>(value: &S, spec: &ScraperSpec) -> Validated {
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
        match parse(*field_type, &read) {
            Ok(value) => {
                fields.insert(field_name, value);
            }
            Err(reason) => drops.push((name, reason)),
        }
    }
    Validated { fields, drops }
}

fn parse<S: Source>(field_type: FieldType, value: &S) -> Result<ScrapedValue, DropReason> {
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
        ] {
            fields.insert(FieldName::new(name).expect("field"), kind);
        }
        ScraperSpec { version: 1, fields }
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
        let validated = validate(&source, &spec());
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
        for ((source, reason), name) in cases.into_iter().zip(fields) {
            let table = OwnedSource::table().with(name, source);
            let validated = validate(&table, &spec());
            assert_eq!(validated.drops, vec![(name.to_owned(), reason)], "{name}");
        }
    }

    #[test]
    fn undeclared_and_non_string_keys_drop() {
        let table = OwnedSource::table()
            .with("other", OwnedSource::string("x"))
            .with_index(1, OwnedSource::string("x"));
        let validated = validate(&table, &spec());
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
            let validated = validate(&table, &spec());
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
