//! Cell-rule evaluation over a store entry (Requirement 21).
//!
//! The rules themselves live in `view-model`; this module only supplies the
//! entry's values, so a rule reads exactly what the template draws.

use view_model::field::FieldRef;
use view_model::rules::{CellRule, RuleEffect};
use view_model::template::ComputedSpec;
use view_model::value::CellValue;

use crate::template::kind::value_of;
use crate::template::store::StoreEntry;

/// The effect of the first matching rule.
pub fn apply<'a>(
    rules: &'a [CellRule],
    entry: &StoreEntry,
    own: &FieldRef,
    now_ms: i64,
) -> Option<&'a RuleEffect> {
    let index = view_model::rules::first_match(
        rules,
        |field| value_of(entry, field.unwrap_or(own)),
        now_ms,
    )?;
    Some(&rules[index].effect)
}

/// A computed column's sort key: the rule index, then its `from` value.
pub fn computed_key<'e>(
    spec: &ComputedSpec,
    rules: &[CellRule],
    entry: &'e StoreEntry,
    now_ms: i64,
) -> (usize, Option<CellValue<'e>>) {
    let from = value_of(entry, &spec.from);
    let index = view_model::rules::first_match(
        rules,
        |field| match field {
            Some(field) => value_of(entry, field),
            None => from,
        },
        now_ms,
    )
    .unwrap_or(rules.len());
    (index, from)
}

#[cfg(test)]
mod tests {
    use engine_core::dto::EntryKind;
    use proptest::prelude::*;
    use view_model::action::SessionId;
    use view_model::field::FieldName;
    use view_model::rules::{CellRule, Condition, Literal, Num, RuleEffect, RuleTest};
    use view_model::template::ComputedSpec;
    use view_model::value::FieldSet;

    use super::*;

    fn entry(size: u64) -> StoreEntry {
        StoreEntry {
            id: SessionId::new("e1"),
            name: "a".to_owned(),
            kind: EntryKind::File,
            ext: String::new(),
            size: Some(size),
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

    fn rules(bound: f64) -> Vec<CellRule> {
        vec![
            CellRule {
                test: RuleTest {
                    field: None,
                    condition: Condition::Lt(Num::new(bound).expect("finite")),
                },
                effect: RuleEffect {
                    text: Some("small".to_owned()),
                    ..Default::default()
                },
            },
            CellRule {
                test: RuleTest {
                    field: None,
                    condition: Condition::Lt(Num::new(bound + 1.0).expect("finite")),
                },
                effect: RuleEffect {
                    text: Some("medium".to_owned()),
                    ..Default::default()
                },
            },
        ]
    }

    // Feature: plugin-mode, Property 15: The first matching cell rule wins
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn the_first_matching_rule_is_the_minimum_index(size in 0u64..1_000, bound in 0.0f64..1_000.0) {
            let rules = rules(bound);
            let entry = entry(size);
            let spec = ComputedSpec {
                from: FieldRef::Size,
                default: RuleEffect::default(),
            };
            let (index, from) = computed_key(&spec, &rules, &entry, 0);
            let reference = (0..rules.len())
                .find(|index| view_model::rules::holds(
                    &rules[*index].test.condition,
                    Some(&view_model::value::CellValue::Bytes(size)),
                    0,
                ))
                .unwrap_or(rules.len());
            prop_assert_eq!(index, reference);
            prop_assert_eq!(from, Some(view_model::value::CellValue::Bytes(size)));

            let applied = apply(&rules, &entry, &FieldRef::Size, 0);
            match reference.cmp(&rules.len()) {
                std::cmp::Ordering::Less => {
                    prop_assert_eq!(applied, Some(&rules[reference].effect));
                }
                _ => prop_assert!(applied.is_none()),
            }
        }

        #[test]
        fn a_rule_field_overrides_the_column_field(size in 0u64..1_000, name_has_a in any::<bool>()) {
            let rules = vec![CellRule {
                test: RuleTest {
                    field: Some(FieldRef::Scraped(FieldName::new("a").expect("field"))),
                    condition: Condition::Equals(Literal::Bool(true)),
                },
                effect: RuleEffect {
                    text: Some("hit".to_owned()),
                    ..Default::default()
                },
            }];
            let mut entry = entry(size);
            entry.fields.insert(
                FieldName::new("a").expect("field"),
                view_model::value::FieldValue::Bool(name_has_a),
            );
            let applied = apply(&rules, &entry, &FieldRef::Size, 0);
            prop_assert_eq!(applied.is_some(), name_has_a);
        }
    }
}
