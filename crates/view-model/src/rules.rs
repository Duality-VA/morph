//! Cell rules and computed-column keys (Requirement 21).
//!
//! Rules are pure data: the host evaluates them in `view-host`, so they cost no
//! Lua budget. The first rule whose condition holds wins and its effect does
//! not combine with another rule's.

use crate::field::FieldRef;
use crate::tokens::Tone;
use crate::value::CellValue;

/// One Cell_Rule (Requirement 21.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellRule {
    /// The condition and the field it reads.
    pub test: RuleTest,
    /// What a match changes.
    pub effect: RuleEffect,
}

/// A condition and the field it reads; `None` means the column's own field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleTest {
    /// The field to test, or the column's default field.
    pub field: Option<FieldRef>,
    /// The condition.
    pub condition: Condition,
}

/// The conditions of Requirement 21.2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Condition {
    /// The value equals the literal.
    Equals(Literal),
    /// The value equals any of one to sixteen literals.
    OneOf(Vec<Literal>),
    /// Less than.
    Lt(Num),
    /// Less than or equal.
    Lte(Num),
    /// Greater than.
    Gt(Num),
    /// Greater than or equal.
    Gte(Num),
    /// Before the render time (`true`) or at/after it (`false`).
    BeforeNow(bool),
    /// After the render time (`true`) or at/before it (`false`).
    AfterNow(bool),
    /// Empty (`true`) or not (`false`).
    Empty(bool),
    /// Contains the text, after Unicode lowercasing.
    Contains(String),
    /// Every nested test holds.
    All(Vec<RuleTest>),
    /// At least one nested test holds.
    Any(Vec<RuleTest>),
    /// The nested test does not hold.
    Not(Box<RuleTest>),
}

/// A condition's literal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Literal {
    /// A text value.
    Text(String),
    /// A finite number.
    Number(Num),
    /// A boolean.
    Bool(bool),
}

/// A finite number with `Eq`: `-0.0` is stored as `0.0` and compared by bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Num(u64);

impl Num {
    /// A finite number, or `None` for NaN and infinities.
    pub fn new(value: f64) -> Option<Self> {
        if !value.is_finite() {
            return None;
        }
        let value = if value == 0.0 { 0.0 } else { value };
        Some(Self(value.to_bits()))
    }

    /// The number.
    pub fn get(self) -> f64 {
        f64::from_bits(self.0)
    }
}

/// What a matching rule changes. At least one field is set by a kept rule.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RuleEffect {
    /// The cell's tone.
    pub tone: Option<Tone>,
    /// Whether the text is drawn inside a badge.
    pub badge: bool,
    /// Text that replaces the formatted value, at most 64 bytes.
    pub text: Option<String>,
}

impl RuleEffect {
    /// Whether the effect changes anything.
    pub fn is_empty(&self) -> bool {
        self.tone.is_none() && !self.badge && self.text.is_none()
    }
}

/// Whether `condition` holds for `value` (`None` = missing) at `now_ms`.
///
/// A nested `all`, `any` or `not` test cannot name a field this way; use
/// [`holds_with`] when the condition reads more than one field.
pub fn holds(condition: &Condition, value: Option<&CellValue<'_>>, now_ms: i64) -> bool {
    holds_with(condition, &|_| value.copied(), now_ms)
}

/// Whether `condition` holds, resolving each test's field through `value_of`.
///
/// A nested test that omits `field` reads its parent's field, so
/// `{ field = "kind", all = { { equals = "Folder" } } }` reads `kind` twice.
pub fn holds_with<'v>(
    condition: &Condition,
    value_of: &dyn Fn(Option<&FieldRef>) -> Option<CellValue<'v>>,
    now_ms: i64,
) -> bool {
    test(condition, None, value_of, None, now_ms)
}

fn test<'v>(
    condition: &Condition,
    field: Option<&FieldRef>,
    value_of: &dyn Fn(Option<&FieldRef>) -> Option<CellValue<'v>>,
    fallback: Option<&FieldRef>,
    now_ms: i64,
) -> bool {
    let own = field.or(fallback);
    match condition {
        Condition::All(terms) => terms
            .iter()
            .all(|term| test(&term.condition, term.field.as_ref(), value_of, own, now_ms)),
        Condition::Any(terms) => terms
            .iter()
            .any(|term| test(&term.condition, term.field.as_ref(), value_of, own, now_ms)),
        Condition::Not(inner) => !test(
            &inner.condition,
            inner.field.as_ref(),
            value_of,
            own,
            now_ms,
        ),
        _ => holds_leaf(condition, value_of(own).as_ref(), now_ms),
    }
}

fn holds_leaf(condition: &Condition, value: Option<&CellValue<'_>>, now_ms: i64) -> bool {
    match condition {
        Condition::Equals(literal) => value.is_some_and(|value| equals(literal, value)),
        Condition::OneOf(literals) => {
            value.is_some_and(|value| literals.iter().any(|literal| equals(literal, value)))
        }
        Condition::Lt(number) => compare(value, number.get(), |left, right| left < right),
        Condition::Lte(number) => compare(value, number.get(), |left, right| left <= right),
        Condition::Gt(number) => compare(value, number.get(), |left, right| left > right),
        Condition::Gte(number) => compare(value, number.get(), |left, right| left >= right),
        Condition::BeforeNow(want) => match time_of(value) {
            Some(time) => (time < now_ms) == *want,
            None => false,
        },
        Condition::AfterNow(want) => match time_of(value) {
            Some(time) => (time > now_ms) == *want,
            None => false,
        },
        Condition::Empty(want) => {
            let empty = match value {
                None => true,
                Some(CellValue::Text(text)) => text.is_empty(),
                Some(CellValue::List(items)) => items.is_empty(),
                Some(_) => false,
            };
            if *want {
                empty
            } else {
                value.is_some() && !empty
            }
        }
        Condition::Contains(needle) => value.is_some_and(|value| contains(needle, value)),
        Condition::All(_) | Condition::Any(_) | Condition::Not(_) => false,
    }
}

/// The index of the first rule whose test holds (Requirement 21.3).
pub fn first_match<'v>(
    rules: &[CellRule],
    value_of: impl Fn(Option<&FieldRef>) -> Option<CellValue<'v>>,
    now_ms: i64,
) -> Option<usize> {
    rules.iter().position(|rule| {
        test(
            &rule.test.condition,
            rule.test.field.as_ref(),
            &value_of,
            None,
            now_ms,
        )
    })
}

fn equals(literal: &Literal, value: &CellValue<'_>) -> bool {
    match (literal, value) {
        (Literal::Text(text), CellValue::Text(value)) => text == value,
        (Literal::Text(text), CellValue::List(items)) => items.iter().any(|item| item == text),
        (Literal::Text(text), CellValue::Kind(kind)) => text == &kind.to_string(),
        (Literal::Number(number), value) => {
            value.as_number().is_some_and(|value| value == number.get())
        }
        (Literal::Bool(want), CellValue::Bool(value)) => want == value,
        _ => false,
    }
}

fn compare(value: Option<&CellValue<'_>>, bound: f64, test: impl Fn(f64, f64) -> bool) -> bool {
    value
        .and_then(CellValue::as_number)
        .is_some_and(|value| test(value, bound))
}

fn time_of(value: Option<&CellValue<'_>>) -> Option<i64> {
    match value {
        Some(CellValue::Time(time)) => Some(*time),
        Some(CellValue::Number(number)) if number.is_finite() => Some(*number as i64),
        _ => None,
    }
}

fn contains(needle: &str, value: &CellValue<'_>) -> bool {
    let needle = needle.to_lowercase();
    match value {
        CellValue::Text(text) => text.to_lowercase().contains(&needle),
        CellValue::List(items) => items
            .iter()
            .any(|item| item.to_lowercase().contains(&needle)),
        CellValue::Kind(kind) => kind.to_string().to_lowercase().contains(&needle),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn text(value: &str) -> Option<CellValue<'_>> {
        Some(CellValue::Text(value))
    }

    #[test]
    fn the_conditions_follow_the_table() {
        assert!(holds(
            &Condition::Equals(Literal::Text("a".to_owned())),
            text("a").as_ref(),
            0
        ));
        assert!(holds(
            &Condition::Equals(Literal::Text("a".to_owned())),
            Some(CellValue::List(&["b".to_owned(), "a".to_owned()])).as_ref(),
            0
        ));
        assert!(holds(
            &Condition::Lt(Num::new(2.0).expect("finite")),
            Some(CellValue::Number(1.0)).as_ref(),
            0
        ));
        assert!(holds(
            &Condition::BeforeNow(true),
            Some(CellValue::Time(5)).as_ref(),
            10
        ));
        assert!(holds(&Condition::Empty(true), None, 0));
        assert!(!holds(&Condition::Empty(false), None, 0));
        assert!(holds(
            &Condition::Contains("ne".to_owned()),
            text("Needle").as_ref(),
            0
        ));
        assert!(!holds(
            &Condition::Contains("ne".to_owned()),
            Some(CellValue::Number(1.0)).as_ref(),
            0
        ));
    }

    #[test]
    fn a_missing_value_matches_only_empty_true() {
        assert!(holds(&Condition::Empty(true), None, 0));
        for condition in [
            Condition::Equals(Literal::Text("a".to_owned())),
            Condition::Lt(Num::new(1.0).expect("finite")),
            Condition::BeforeNow(true),
            Condition::AfterNow(true),
            Condition::Empty(false),
            Condition::Contains("a".to_owned()),
        ] {
            assert!(!holds(&condition, None, 0), "{condition:?}");
        }
    }

    fn rules_strategy() -> impl Strategy<Value = Vec<CellRule>> {
        prop::collection::vec(
            (0u8..4, prop::option::of(Just(FieldRef::Name))).prop_map(|(kind, field)| {
                let condition = match kind {
                    0 => Condition::Empty(true),
                    1 => Condition::Equals(Literal::Text("x".to_owned())),
                    2 => Condition::Lt(Num::new(3.0).expect("finite")),
                    _ => Condition::BeforeNow(true),
                };
                CellRule {
                    test: RuleTest { field, condition },
                    effect: RuleEffect {
                        text: Some("hit".to_owned()),
                        ..Default::default()
                    },
                }
            }),
            0..8,
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        // Feature: plugin-mode, Property 15: The first matching cell rule wins
        #[test]
        fn first_match_is_the_minimum_holding_index(rules in rules_strategy(), text in "[a-z]{0,6}") {
            let value = CellValue::Text(text.as_str());
            let expected = (0..rules.len())
                .find(|index| holds(&rules[*index].test.condition, Some(&value), 5));
            let actual = first_match(&rules, |_| Some(value), 5);
            prop_assert_eq!(actual, expected);
        }
    }
}
