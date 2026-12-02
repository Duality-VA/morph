//! Field references, field names, element ids and fractions.

use std::fmt;
use std::str::FromStr;

/// A field reference: a built-in entry field or a scraped one (`view.md` §6.1).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FieldRef {
    /// The entry's display name.
    Name,
    /// The entry's size in bytes.
    Size,
    /// The entry's last-modified time.
    Modified,
    /// The entry's creation time.
    Created,
    /// The entry's last-access time.
    Accessed,
    /// The permission bits as `rwxr-xr-x`, where the platform has them.
    Mode,
    /// The owner's name.
    Owner,
    /// The owning group's name.
    Group,
    /// The Windows attributes as four letters, `RHSA` with `-` for each one
    /// that is off.
    Attributes,
    /// The entry's kind.
    Kind,
    /// The entry's extension.
    Ext,
    /// The folder's item count.
    ChildCount,
    /// A computed column's value.
    Computed(FieldName),
    /// A field scraped by a plugin.
    Scraped(FieldName),
}

impl fmt::Display for FieldRef {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name => formatter.write_str("name"),
            Self::Size => formatter.write_str("size"),
            Self::Modified => formatter.write_str("modified"),
            Self::Created => formatter.write_str("created"),
            Self::Accessed => formatter.write_str("accessed"),
            Self::Mode => formatter.write_str("mode"),
            Self::Owner => formatter.write_str("owner"),
            Self::Group => formatter.write_str("group"),
            Self::Attributes => formatter.write_str("attributes"),
            Self::Kind => formatter.write_str("kind"),
            Self::Ext => formatter.write_str("ext"),
            Self::ChildCount => formatter.write_str("child_count"),
            Self::Computed(name) => write!(formatter, "computed.{}", name.as_str()),
            Self::Scraped(name) => write!(formatter, "fields.{}", name.as_str()),
        }
    }
}

impl FromStr for FieldRef {
    type Err = FieldRefError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        match input {
            "name" => Ok(Self::Name),
            "size" => Ok(Self::Size),
            "modified" => Ok(Self::Modified),
            "created" => Ok(Self::Created),
            "accessed" => Ok(Self::Accessed),
            "mode" => Ok(Self::Mode),
            "owner" => Ok(Self::Owner),
            "group" => Ok(Self::Group),
            "attributes" => Ok(Self::Attributes),
            "kind" => Ok(Self::Kind),
            "ext" => Ok(Self::Ext),
            "child_count" => Ok(Self::ChildCount),
            _ => {
                if let Some(name) = input.strip_prefix("computed.") {
                    return FieldName::new(name)
                        .map(Self::Computed)
                        .map_err(|_| FieldRefError {
                            input: input.to_owned(),
                        });
                }
                let Some(name) = input.strip_prefix("fields.") else {
                    return Err(FieldRefError {
                        input: input.to_owned(),
                    });
                };

                FieldName::new(name)
                    .map(Self::Scraped)
                    .map_err(|_| FieldRefError {
                        input: input.to_owned(),
                    })
            }
        }
    }
}

/// A scraped field's name: `[a-z][a-z0-9_]*`, at most 64 bytes (`view.md` §6.1).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FieldName(String);

impl FieldName {
    /// Validates a scraped field name.
    pub fn new(name: &str) -> Result<Self, FieldRefError> {
        let mut characters = name.chars();
        let first = characters.next();
        let valid = !name.is_empty()
            && name.len() <= 64
            && first.is_some_and(|character| character.is_ascii_lowercase())
            && characters.all(|character| {
                character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
            });

        if valid {
            Ok(Self(name.to_owned()))
        } else {
            Err(FieldRefError {
                input: name.to_owned(),
            })
        }
    }

    /// The field name as a string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An element id: non-empty, at most 64 bytes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ElementId(String);

impl ElementId {
    /// Returns `Some` when `id` is non-empty and at most 64 bytes.
    pub fn new(id: &str) -> Option<Self> {
        (!id.is_empty() && id.len() <= 64).then(|| Self(id.to_owned()))
    }

    /// The id as a string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A value in the range `0.0 ..= 1.0`, stored as per-mille so it is `Eq` and never NaN.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Fraction(u16);

impl Fraction {
    /// Clamps a finite or infinite value to `0.0 ..= 1.0`; `NaN` gives `None`.
    pub fn from_f64(value: f64) -> Option<Self> {
        if value.is_nan() {
            return None;
        }

        let clamped = value.clamp(0.0, 1.0);
        Some(Self((clamped * 1000.0).round() as u16))
    }

    /// The value as an `f64` in `0.0 ..= 1.0`.
    pub fn as_f64(self) -> f64 {
        f64::from(self.0) / 1000.0
    }
}

/// A string that is not a valid field reference or scraped field name.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("invalid field reference `{input}`")]
pub struct FieldRefError {
    /// The input that was rejected.
    pub input: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn field_name_strategy() -> impl Strategy<Value = FieldName> {
        (
            prop::sample::select((b'a'..=b'z').collect::<Vec<_>>()),
            proptest::collection::vec(
                prop_oneof![
                    (b'a'..=b'z').prop_map(char::from),
                    (b'0'..=b'9').prop_map(char::from),
                    Just('_'),
                ],
                0..=63,
            ),
        )
            .prop_map(|(first, rest)| {
                let mut name = String::new();
                name.push(char::from(first));
                name.extend(rest);
                FieldName::new(&name).expect("generated field name is valid")
            })
    }

    fn field_ref_strategy() -> impl Strategy<Value = FieldRef> {
        prop_oneof![
            Just(FieldRef::Name),
            Just(FieldRef::Size),
            Just(FieldRef::Modified),
            Just(FieldRef::Created),
            Just(FieldRef::Kind),
            Just(FieldRef::Ext),
            Just(FieldRef::ChildCount),
            field_name_strategy().prop_map(FieldRef::Computed),
            field_name_strategy().prop_map(FieldRef::Scraped),
        ]
    }

    fn valid_field_name(input: &str) -> bool {
        let mut characters = input.chars();
        !input.is_empty()
            && input.len() <= 64
            && characters
                .next()
                .is_some_and(|character| character.is_ascii_lowercase())
            && characters.all(|character| {
                character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
            })
    }

    #[test]
    fn built_in_field_refs_parse_and_print() {
        for (text, field) in [
            ("name", FieldRef::Name),
            ("size", FieldRef::Size),
            ("modified", FieldRef::Modified),
            ("created", FieldRef::Created),
            ("accessed", FieldRef::Accessed),
            ("mode", FieldRef::Mode),
            ("owner", FieldRef::Owner),
            ("group", FieldRef::Group),
            ("attributes", FieldRef::Attributes),
            ("kind", FieldRef::Kind),
            ("ext", FieldRef::Ext),
        ] {
            assert_eq!(text.parse::<FieldRef>(), Ok(field.clone()));
            assert_eq!(field.to_string(), text);
        }
    }

    #[test]
    fn scraped_field_refs_parse_and_print() {
        let field = "fields.title".parse::<FieldRef>().expect("valid reference");

        assert_eq!(field.to_string(), "fields.title");
        assert!(matches!(&field, FieldRef::Scraped(name) if name.as_str() == "title"));
    }

    #[test]
    fn invalid_field_refs_keep_the_input() {
        let too_long = format!("fields.{}", "a".repeat(65));

        for input in [
            "",
            "Name",
            "fields.",
            "fields.Title",
            "fields.9title",
            "other.title",
            too_long.as_str(),
        ] {
            let error = input.parse::<FieldRef>().expect_err("must be rejected");
            assert_eq!(error.input, input);
        }
    }

    #[test]
    fn field_name_grammar_and_element_ids() {
        for valid in ["a", "title", "a_b", "a0", &"a".repeat(64)] {
            assert!(FieldName::new(valid).is_ok(), "{valid:?}");
            assert!(ElementId::new(valid).is_some(), "{valid:?}");
        }
        assert!(ElementId::new("").is_none());
        assert!(ElementId::new(&"a".repeat(65)).is_none());

        for invalid in ["", "A", "0a", "a-b", &"a".repeat(65)] {
            assert!(FieldName::new(invalid).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn fractions_clamp_and_reject_nan() {
        assert_eq!(Fraction::from_f64(f64::NAN), None);
        assert_eq!(Fraction::from_f64(-1.0).expect("clamped").as_f64(), 0.0);
        assert_eq!(Fraction::from_f64(2.0).expect("clamped").as_f64(), 1.0);
        assert_eq!(
            Fraction::from_f64(f64::NEG_INFINITY)
                .expect("clamped")
                .as_f64(),
            0.0
        );
        assert_eq!(
            Fraction::from_f64(f64::INFINITY).expect("clamped").as_f64(),
            1.0
        );
        assert_eq!(Fraction::from_f64(0.5).expect("finite").as_f64(), 0.5);
    }

    // Feature: view-frame, Property 6: Field references round-trip and never panic
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn field_refs_round_trip(field in field_ref_strategy()) {
            let printed = field.to_string();
            prop_assert_eq!(printed.parse::<FieldRef>(), Ok(field));
        }

        #[test]
        fn arbitrary_strings_are_parsed_or_reported(input in any::<String>()) {
            match input.parse::<FieldRef>() {
                Ok(field) => prop_assert_eq!(field.to_string(), input),
                Err(error) => prop_assert_eq!(error.input, input),
            }
        }
    }

    // Feature: view-frame, Property 7: Validated newtypes accept exactly their domain
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn element_ids_accept_exactly_their_domain(input in any::<String>()) {
            prop_assert_eq!(
                ElementId::new(&input).is_some(),
                !input.is_empty() && input.len() <= 64
            );
        }

        #[test]
        fn field_names_accept_exactly_their_domain(input in any::<String>()) {
            prop_assert_eq!(FieldName::new(&input).is_ok(), valid_field_name(&input));
        }

        #[test]
        fn fractions_clamp_within_one_per_mille(value in any::<f64>()) {
            match Fraction::from_f64(value) {
                None => prop_assert!(value.is_nan()),
                Some(fraction) => {
                    let expected = value.clamp(0.0, 1.0);
                    prop_assert!((fraction.as_f64() - expected).abs() <= 0.001);
                }
            }
        }
    }
}
