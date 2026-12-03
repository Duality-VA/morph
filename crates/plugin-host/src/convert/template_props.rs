//! Parsing of the F3 template properties (Requirements 20, 21 and 27).
//!
//! The new properties warn and drop on a malformed value and keep the rest of
//! the Definition (Requirement 21.7, 26.5). They therefore never reject except
//! for a Lua read error or a budget breach.

use std::str::FromStr;

use view_model::field::{FieldName, FieldRef};
use view_model::layout::{CornerRadius, Length, MaxWidth, Sizing};
use view_model::node::Align;
use view_model::rules::{CellRule, Condition, Literal, Num, RuleEffect, RuleTest};
use view_model::template::{Aggregate, ColumnFormat, ComputedSpec, Currency, GroupBy, SummaryItem};
use view_model::tokens::Tone;

use super::elements::{
    Rejection, STRING_LIMIT, Sequence, Walker, WarningReason, keys_of, type_name,
};
use super::path::ElementPath;
use super::source::{Shape, Source};

/// The most rules one column or card field may have.
pub(super) const RULE_LIMIT: usize = crate::limits::VIEW_RULES_PER_COLUMN;
/// The most values one `one_of` condition may hold.
pub(super) const ONE_OF_LIMIT: usize = crate::limits::VIEW_ONE_OF_VALUES;
/// The most bytes one rule's effect text may hold.
pub(super) const RULE_TEXT_BYTES: usize = 64;
/// How deeply `all`, `any` and `not` may nest.
const MAX_CONDITION_DEPTH: usize = 8;
/// The most tests one `all` or `any` may hold.
const MAX_CONDITION_TERMS: usize = 16;

const CONDITIONS: [&str; 13] = [
    "equals",
    "one_of",
    "lt",
    "lte",
    "gt",
    "gte",
    "before_now",
    "after_now",
    "empty",
    "contains",
    "all",
    "any",
    "not",
];

/// Reads the `format`, `decimals` and `currency` keys.
pub(super) fn format<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
    at: &str,
) -> Result<Option<ColumnFormat>, Rejection> {
    let name = raw_string(w, table, path, "format", &format!("{at}.format"))?;
    let decimals_present = !matches!(
        table
            .get("decimals")
            .map_err(|error| Rejection::at(path, error.0))?
            .shape(),
        Shape::Nil
    );
    let currency_present = !matches!(
        table
            .get("currency")
            .map_err(|error| Rejection::at(path, error.0))?
            .shape(),
        Shape::Nil
    );

    let format = match name.as_deref() {
        None => {
            if decimals_present {
                w.warn(path, format!("{at}.decimals"), WarningReason::Ignored, None);
            }
            if currency_present {
                w.warn(path, format!("{at}.currency"), WarningReason::Ignored, None);
            }
            return Ok(None);
        }
        Some(name) => match name {
            "text" => Some(ColumnFormat::Text),
            "size" => Some(ColumnFormat::Size),
            "count" => Some(ColumnFormat::Count),
            "date" => Some(ColumnFormat::Date),
            "relative" => Some(ColumnFormat::Relative),
            "number" => Some(ColumnFormat::Number { decimals: 2 }),
            "money" => Some(ColumnFormat::Money { currency: None }),
            "percent" => Some(ColumnFormat::Percent),
            other => {
                w.warn(
                    path,
                    format!("{at}.format"),
                    WarningReason::InvalidToken,
                    Some(other.to_owned()),
                );
                None
            }
        },
    };

    let Some(mut format) = format else {
        if decimals_present {
            w.warn(path, format!("{at}.decimals"), WarningReason::Ignored, None);
        }
        if currency_present {
            w.warn(path, format!("{at}.currency"), WarningReason::Ignored, None);
        }
        return Ok(None);
    };

    match &mut format {
        ColumnFormat::Number { decimals } => {
            if decimals_present {
                let value = raw_integer(w, table, path, "decimals", &format!("{at}.decimals"))?;
                if let Some(value) = value {
                    if (0..=6).contains(&value) {
                        *decimals = value as u8;
                    } else {
                        w.warn(
                            path,
                            format!("{at}.decimals"),
                            WarningReason::InvalidToken,
                            Some(value.to_string()),
                        );
                    }
                }
            }
            if currency_present {
                w.warn(path, format!("{at}.currency"), WarningReason::Ignored, None);
            }
        }
        ColumnFormat::Money { currency } => {
            if currency_present {
                let code = raw_string(w, table, path, "currency", &format!("{at}.currency"))?;
                if let Some(code) = code {
                    match Currency::new(&code) {
                        Some(parsed) => *currency = Some(parsed),
                        None => w.warn(
                            path,
                            format!("{at}.currency"),
                            WarningReason::InvalidToken,
                            Some(code),
                        ),
                    }
                }
            }
            if decimals_present {
                w.warn(path, format!("{at}.decimals"), WarningReason::Ignored, None);
            }
        }
        _ => {
            if decimals_present {
                w.warn(path, format!("{at}.decimals"), WarningReason::Ignored, None);
            }
            if currency_present {
                w.warn(path, format!("{at}.currency"), WarningReason::Ignored, None);
            }
        }
    }
    Ok(Some(format))
}

/// Reads the `rules` sequence of one column or card field.
pub(super) fn rules<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
    at: &str,
) -> Result<Vec<CellRule>, Rejection> {
    let label = format!("{at}.rules");
    let value = table
        .get("rules")
        .map_err(|error| Rejection::at(path, error.0))?;
    let Shape::Table(rules) = value.shape() else {
        if matches!(value.shape(), Shape::Nil) {
            return Ok(Vec::new());
        }
        w.warn(
            path,
            label,
            WarningReason::RuleDropped,
            Some(type_name(&value).to_owned()),
        );
        return Ok(Vec::new());
    };
    let keys = keys_of(&rules).map_err(|error| Rejection::at(path, error))?;
    let sequence = Sequence::from_keys(&keys);
    if sequence.length > RULE_LIMIT {
        w.warn(
            path,
            &label,
            WarningReason::TooMany,
            Some(sequence.length.to_string()),
        );
    }
    let mut result = Vec::with_capacity(sequence.length.min(RULE_LIMIT));
    for index in 1..=sequence.length.min(RULE_LIMIT) {
        let rule = rules
            .index(index as i64)
            .map_err(|error| Rejection::at(path, error.0))?;
        let rule_label = format!("{at}.rules[{index}]");
        let Shape::Table(rule_table) = rule.shape() else {
            w.warn(
                path,
                &rule_label,
                WarningReason::RuleDropped,
                Some(type_name(&rule).to_owned()),
            );
            continue;
        };
        w.count(path)?;
        if let Some(rule) = parse_rule(w, &rule_table, path, &rule_label)? {
            result.push(rule);
        }
    }
    Ok(result)
}

/// Reads one Cell_Rule's `where`-style condition, for a summary item.
pub(super) fn rule_test<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
    at: &str,
    depth: usize,
) -> Result<Option<RuleTest>, Rejection> {
    let field = match raw_string(w, table, path, "field", &format!("{at}.field"))? {
        None => None,
        Some(text) => match FieldRef::from_str(&text) {
            Ok(field) => Some(field),
            Err(_) => {
                w.warn(
                    path,
                    format!("{at}.field"),
                    WarningReason::RuleDropped,
                    Some(text),
                );
                return Ok(None);
            }
        },
    };
    match condition(w, table, path, at, depth)? {
        Some(condition) => Ok(Some(RuleTest { field, condition })),
        None => Ok(None),
    }
}

/// Reads the `key`, `from` and `default` keys of one computed column.
pub(super) fn computed<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
    index: usize,
    at: &str,
) -> Result<Option<(FieldName, ComputedSpec)>, Rejection> {
    let from = match raw_string(w, table, path, "from", &format!("{at}.from"))? {
        None => return Ok(None),
        Some(text) => match FieldRef::from_str(&text) {
            Ok(FieldRef::Computed(_)) | Err(_) => {
                w.warn(
                    path,
                    format!("{at}.from"),
                    WarningReason::UnknownComputed,
                    Some(text),
                );
                return Ok(None);
            }
            Ok(field) => field,
        },
    };
    let key = match raw_string(w, table, path, "key", &format!("{at}.key"))? {
        Some(text) => match FieldName::new(&text) {
            Ok(name) => name,
            Err(_) => {
                w.warn(
                    path,
                    format!("{at}.key"),
                    WarningReason::InvalidToken,
                    Some(text),
                );
                fallback_key(index)
            }
        },
        None => fallback_key(index),
    };
    let default = match table
        .get("default")
        .map_err(|error| Rejection::at(path, error.0))?
        .shape()
    {
        Shape::Nil => RuleEffect::default(),
        Shape::Table(default) => effect(w, &default, path, &format!("{at}.default"))?,
        _ => {
            w.warn(
                path,
                format!("{at}.default"),
                WarningReason::InvalidToken,
                Some(
                    type_name(
                        &table
                            .get("default")
                            .map_err(|error| Rejection::at(path, error.0))?,
                    )
                    .to_owned(),
                ),
            );
            RuleEffect::default()
        }
    };
    Ok(Some((key, ComputedSpec { from, default })))
}

/// Drops `computed.<key>` references that name no Computed_Column.
pub(super) fn check_computed_refs(
    w: &mut Walker,
    path: &ElementPath,
    spec: &mut view_model::template::TableSpec,
) {
    let keys: std::collections::HashSet<String> = spec
        .columns
        .iter()
        .filter_map(|column| match &column.field {
            FieldRef::Computed(key) => Some(key.as_str().to_owned()),
            _ => None,
        })
        .collect();
    let mut sort_unset = false;
    if let Some(sort) = &spec.sort
        && let FieldRef::Computed(key) = &sort.by
        && !keys.contains(key.as_str())
    {
        w.warn(
            path,
            "sort.by",
            WarningReason::UnknownComputed,
            Some(format!("computed.{}", key.as_str())),
        );
        sort_unset = true;
    }
    if sort_unset {
        spec.sort = None;
    }
    for (index, column) in spec.columns.iter_mut().enumerate() {
        column.rules.retain(|rule| match &rule.test.field {
            Some(FieldRef::Computed(key)) if !keys.contains(key.as_str()) => {
                w.warn(
                    path,
                    format!("columns[{}].rules", index + 1),
                    WarningReason::RuleDropped,
                    Some(format!("computed.{}", key.as_str())),
                );
                false
            }
            _ => true,
        });
    }
}

#[allow(
    clippy::expect_used,
    reason = "`c1` is a valid field name by construction"
)]
fn fallback_key(index: usize) -> FieldName {
    FieldName::new(&format!("c{index}")).unwrap_or_else(|_| {
        // `c` followed by a 1-based index always satisfies FieldName.
        FieldName::new("c1").expect("a fallback key")
    })
}

/// A free computed key for column `index`, inserted into `taken`.
pub(super) fn unique_key(taken: &mut std::collections::HashSet<String>, index: usize) -> FieldName {
    let candidate = fallback_key(index);
    if taken.insert(candidate.as_str().to_owned()) {
        return candidate;
    }
    let mut suffix = 2_u32;
    loop {
        let text = format!("c{index}_{suffix}");
        if let Ok(key) = FieldName::new(&text)
            && taken.insert(text)
        {
            return key;
        }
        suffix += 1;
    }
}

fn parse_rule<S: Source>(
    w: &mut Walker,
    rule: &S,
    path: &ElementPath,
    at: &str,
) -> Result<Option<CellRule>, Rejection> {
    let field = match raw_string(w, rule, path, "field", &format!("{at}.field"))? {
        None => None,
        Some(text) => match FieldRef::from_str(&text) {
            Ok(field) => Some(field),
            Err(_) => {
                w.warn(
                    path,
                    format!("{at}.field"),
                    WarningReason::RuleDropped,
                    Some(text),
                );
                return Ok(None);
            }
        },
    };
    let Some(condition) = condition(w, rule, path, at, 0)? else {
        return Ok(None);
    };
    let rule_effect = effect(w, rule, path, at)?;
    if rule_effect.is_empty() {
        w.warn(path, at, WarningReason::RuleDropped, None);
        return Ok(None);
    }
    Ok(Some(CellRule {
        test: RuleTest { field, condition },
        effect: rule_effect,
    }))
}

fn condition<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
    at: &str,
    depth: usize,
) -> Result<Option<Condition>, Rejection> {
    if depth > MAX_CONDITION_DEPTH {
        w.warn(
            path,
            at,
            WarningReason::RuleDropped,
            Some("conditions nest too deeply".to_owned()),
        );
        return Ok(None);
    }
    let mut found: Vec<&str> = Vec::new();
    for name in CONDITIONS {
        let value = table
            .get(name)
            .map_err(|error| Rejection::at(path, error.0))?;
        if !matches!(value.shape(), Shape::Nil) {
            found.push(name);
        }
    }
    if found.len() != 1 {
        w.warn(
            path,
            at,
            WarningReason::RuleDropped,
            Some(format!("{} condition keys", found.len())),
        );
        return Ok(None);
    }
    let name = found[0];
    let value = table
        .get(name)
        .map_err(|error| Rejection::at(path, error.0))?;
    let condition = match name {
        "equals" => match literal(w, &value, path, at, name)? {
            Some(literal) => Condition::Equals(literal),
            None => return Ok(None),
        },
        "one_of" => {
            let Shape::Table(values) = value.shape() else {
                w.warn(
                    path,
                    format!("{at}.one_of"),
                    WarningReason::RuleDropped,
                    Some(type_name(&value).to_owned()),
                );
                return Ok(None);
            };
            let keys = keys_of(&values).map_err(|error| Rejection::at(path, error))?;
            let sequence = Sequence::from_keys(&keys);
            if sequence.length == 0 {
                w.warn(
                    path,
                    format!("{at}.one_of"),
                    WarningReason::RuleDropped,
                    None,
                );
                return Ok(None);
            }
            if sequence.length > ONE_OF_LIMIT {
                w.warn(
                    path,
                    format!("{at}.one_of"),
                    WarningReason::TooMany,
                    Some(sequence.length.to_string()),
                );
            }
            let mut literals = Vec::with_capacity(sequence.length.min(ONE_OF_LIMIT));
            for index in 1..=sequence.length.min(ONE_OF_LIMIT) {
                let item = values
                    .index(index as i64)
                    .map_err(|error| Rejection::at(path, error.0))?;
                match literal(w, &item, path, at, name)? {
                    Some(literal) => literals.push(literal),
                    None => return Ok(None),
                }
            }
            Condition::OneOf(literals)
        }
        "lt" | "lte" | "gt" | "gte" => {
            let Some(number) = number(&value) else {
                w.warn(
                    path,
                    format!("{at}.{name}"),
                    WarningReason::RuleDropped,
                    Some(type_name(&value).to_owned()),
                );
                return Ok(None);
            };
            match name {
                "lt" => Condition::Lt(number),
                "lte" => Condition::Lte(number),
                "gt" => Condition::Gt(number),
                _ => Condition::Gte(number),
            }
        }
        "before_now" | "after_now" | "empty" => {
            let Shape::Bool(want) = value.shape() else {
                w.warn(
                    path,
                    format!("{at}.{name}"),
                    WarningReason::RuleDropped,
                    Some(type_name(&value).to_owned()),
                );
                return Ok(None);
            };
            match name {
                "before_now" => Condition::BeforeNow(want),
                "after_now" => Condition::AfterNow(want),
                _ => Condition::Empty(want),
            }
        }
        "contains" => {
            let Shape::Str(bytes) = value.shape() else {
                w.warn(
                    path,
                    format!("{at}.contains"),
                    WarningReason::RuleDropped,
                    Some(type_name(&value).to_owned()),
                );
                return Ok(None);
            };
            if bytes.len() > STRING_LIMIT {
                w.warn(
                    path,
                    format!("{at}.contains"),
                    WarningReason::TooMany,
                    Some(bytes.len().to_string()),
                );
                return Ok(None);
            }
            Condition::Contains(String::from_utf8_lossy(&bytes).to_lowercase())
        }
        "all" | "any" => {
            let Shape::Table(values) = value.shape() else {
                w.warn(
                    path,
                    format!("{at}.{name}"),
                    WarningReason::RuleDropped,
                    Some(type_name(&value).to_owned()),
                );
                return Ok(None);
            };
            let keys = keys_of(&values).map_err(|error| Rejection::at(path, error))?;
            let sequence = Sequence::from_keys(&keys);
            if sequence.length == 0 {
                w.warn(
                    path,
                    format!("{at}.{name}"),
                    WarningReason::RuleDropped,
                    None,
                );
                return Ok(None);
            }
            if sequence.length > MAX_CONDITION_TERMS {
                w.warn(
                    path,
                    format!("{at}.{name}"),
                    WarningReason::TooMany,
                    Some(sequence.length.to_string()),
                );
            }
            let mut tests = Vec::with_capacity(sequence.length.min(MAX_CONDITION_TERMS));
            for index in 1..=sequence.length.min(MAX_CONDITION_TERMS) {
                let item = values
                    .index(index as i64)
                    .map_err(|error| Rejection::at(path, error.0))?;
                match rule_test(
                    w,
                    &item,
                    path,
                    &format!("{at}.{name}[{index}]"),
                    depth + 1,
                )? {
                    Some(test) => tests.push(test),
                    None => return Ok(None),
                }
            }
            if name == "all" {
                Condition::All(tests)
            } else {
                Condition::Any(tests)
            }
        }
        "not" => {
            let Shape::Table(inner) = value.shape() else {
                w.warn(
                    path,
                    format!("{at}.not"),
                    WarningReason::RuleDropped,
                    Some(type_name(&value).to_owned()),
                );
                return Ok(None);
            };
            match rule_test(w, &inner, path, &format!("{at}.not"), depth + 1)? {
                Some(test) => Condition::Not(Box::new(test)),
                None => return Ok(None),
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(condition))
}

fn literal<S: Source>(
    w: &mut Walker,
    value: &S,
    path: &ElementPath,
    at: &str,
    name: &str,
) -> Result<Option<Literal>, Rejection> {
    let literal = match value.shape() {
        Shape::Str(bytes) => {
            if bytes.len() > STRING_LIMIT {
                w.warn(
                    path,
                    format!("{at}.{name}"),
                    WarningReason::TooMany,
                    Some(bytes.len().to_string()),
                );
                return Ok(None);
            }
            Literal::Text(String::from_utf8_lossy(&bytes).into_owned())
        }
        Shape::Integer(value) => match Num::new(value as f64) {
            Some(number) => Literal::Number(number),
            None => return Ok(None),
        },
        Shape::Number(value) => match Num::new(value) {
            Some(number) => Literal::Number(number),
            None => {
                w.warn(
                    path,
                    format!("{at}.{name}"),
                    WarningReason::RuleDropped,
                    Some(value.to_string()),
                );
                return Ok(None);
            }
        },
        Shape::Bool(value) => Literal::Bool(value),
        _ => {
            w.warn(
                path,
                format!("{at}.{name}"),
                WarningReason::RuleDropped,
                Some(type_name(value).to_owned()),
            );
            return Ok(None);
        }
    };
    Ok(Some(literal))
}

fn number<S: Source>(value: &S) -> Option<Num> {
    match value.shape() {
        Shape::Integer(value) => Num::new(value as f64),
        Shape::Number(value) => Num::new(value),
        _ => None,
    }
}

fn effect<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
    at: &str,
) -> Result<RuleEffect, Rejection> {
    let mut effect = RuleEffect::default();
    if let Some(name) = raw_string(w, table, path, "tone", &format!("{at}.tone"))? {
        match Tone::from_name(&name) {
            Some(tone) => effect.tone = Some(tone),
            None => w.warn(
                path,
                format!("{at}.tone"),
                WarningReason::InvalidToken,
                Some(name),
            ),
        }
    }
    let badge = table
        .get("badge")
        .map_err(|error| Rejection::at(path, error.0))?;
    match badge.shape() {
        Shape::Nil => {}
        Shape::Bool(value) => effect.badge = value,
        _ => w.warn(
            path,
            format!("{at}.badge"),
            WarningReason::InvalidToken,
            Some(type_name(&badge).to_owned()),
        ),
    }
    if let Some(text) = raw_string(w, table, path, "text", &format!("{at}.text"))? {
        if text.len() > RULE_TEXT_BYTES {
            w.warn(
                path,
                format!("{at}.text"),
                WarningReason::TooMany,
                Some(text.len().to_string()),
            );
            effect.text = Some(cut(&text, RULE_TEXT_BYTES));
        } else {
            effect.text = Some(text);
        }
    }
    Ok(effect)
}

/// Reads one boolean property, warning `InvalidToken` for a wrong type.
pub(super) fn boolean<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
    key: &str,
    label: &str,
) -> Result<Option<bool>, Rejection> {
    let value = table
        .get(key)
        .map_err(|error| Rejection::at(path, error.0))?;
    match value.shape() {
        Shape::Nil => Ok(None),
        Shape::Bool(value) => Ok(Some(value)),
        _ => {
            w.warn(
                path,
                label,
                WarningReason::InvalidToken,
                Some(type_name(&value).to_owned()),
            );
            Ok(None)
        }
    }
}

/// Reads one token from a fixed set, warning `InvalidToken` for a wrong one.
pub(super) fn token<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
    key: &str,
    label: &str,
    names: &[&str],
) -> Result<Option<String>, Rejection> {
    let Some(text) = raw_string(w, table, path, key, label)? else {
        return Ok(None);
    };
    if names.contains(&text.as_str()) {
        Ok(Some(text))
    } else {
        w.warn(path, label, WarningReason::InvalidToken, Some(text));
        Ok(None)
    }
}

/// Cuts `text` to at most `bytes` bytes at a character boundary.
fn cut(text: &str, bytes: usize) -> String {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

pub(super) fn raw_string<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
    key: &str,
    label: &str,
) -> Result<Option<String>, Rejection> {
    let value = table
        .get(key)
        .map_err(|error| Rejection::at(path, error.0))?;
    match value.shape() {
        Shape::Nil => Ok(None),
        Shape::Str(bytes) => {
            if bytes.len() > STRING_LIMIT {
                w.warn(
                    path,
                    label,
                    WarningReason::TooMany,
                    Some(bytes.len().to_string()),
                );
                return Ok(None);
            }
            match String::from_utf8(bytes.into_owned()) {
                Ok(text) => Ok(Some(text)),
                Err(error) => {
                    w.warn(path, label, WarningReason::InvalidUtf8, None);
                    Ok(Some(String::from_utf8_lossy(error.as_bytes()).into_owned()))
                }
            }
        }
        _ => {
            w.warn(
                path,
                label,
                WarningReason::InvalidToken,
                Some(type_name(&value).to_owned()),
            );
            Ok(None)
        }
    }
}

fn raw_integer<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
    key: &str,
    label: &str,
) -> Result<Option<i64>, Rejection> {
    let value = table
        .get(key)
        .map_err(|error| Rejection::at(path, error.0))?;
    match value.shape() {
        Shape::Integer(value) => Ok(Some(value)),
        Shape::Number(value) if value.is_finite() && value.fract() == 0.0 => Ok(Some(value as i64)),
        Shape::Nil => Ok(None),
        _ => {
            w.warn(
                path,
                label,
                WarningReason::InvalidToken,
                Some(type_name(&value).to_owned()),
            );
            Ok(None)
        }
    }
}

/// The most summary items one template may show.
pub(super) const SUMMARY_LIMIT: usize = crate::limits::VIEW_SUMMARY_ITEMS;
/// The most card fields one cards template may show.
pub(super) const CARD_FIELD_LIMIT: usize = crate::limits::VIEW_CARD_FIELDS;
/// The most bytes one summary label may hold.
pub(super) const SUMMARY_LABEL_BYTES: usize = 64;

/// Reads one field reference leniently, warning `InvalidToken` for a bad one.
pub(super) fn field_value<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
    key: &str,
    label: &str,
) -> Result<Option<FieldRef>, Rejection> {
    let Some(text) = raw_string(w, table, path, key, label)? else {
        return Ok(None);
    };
    match FieldRef::from_str(&text) {
        Ok(field) => Ok(Some(field)),
        Err(_) => {
            w.warn(path, label, WarningReason::InvalidToken, Some(text));
            Ok(None)
        }
    }
}

/// Reads the `group_by` key of a table, grid or cards template.
pub(super) fn group_by<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
) -> Result<Option<GroupBy>, Rejection> {
    let value = table
        .get("group_by")
        .map_err(|error| Rejection::at(path, error.0))?;
    let Shape::Table(group_by) = value.shape() else {
        if matches!(value.shape(), Shape::Nil) {
            return Ok(None);
        }
        if let Shape::Str(bytes) = value.shape() {
            let text = String::from_utf8_lossy(&bytes);
            return match FieldRef::from_str(&text) {
                Ok(field) => {
                    w.count(path)?;
                    Ok(Some(GroupBy {
                        field,
                        bucket: None,
                    }))
                }
                Err(_) => {
                    w.warn(
                        path,
                        "group_by",
                        WarningReason::InvalidToken,
                        Some(text.into_owned()),
                    );
                    Ok(None)
                }
            };
        }
        w.warn(
            path,
            "group_by",
            WarningReason::InvalidToken,
            Some(type_name(&value).to_owned()),
        );
        return Ok(None);
    };
    w.count(path)?;
    let Some(field) = field_value(w, &group_by, path, "field", "group_by.field")? else {
        w.warn(path, "group_by.field", WarningReason::InvalidToken, None);
        return Ok(None);
    };
    let bucket = match raw_string(w, &group_by, path, "bucket", "group_by.bucket")? {
        None => None,
        Some(name) => match view_model::template::Bucket::from_name(&name) {
            Some(bucket) => Some(bucket),
            None => {
                w.warn(
                    path,
                    "group_by.bucket",
                    WarningReason::InvalidToken,
                    Some(name),
                );
                None
            }
        },
    };
    Ok(Some(GroupBy { field, bucket }))
}

/// Reads the `summary` sequence of a table, tree, grid or cards template.
pub(super) fn summary<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
    at: &str,
) -> Result<Vec<SummaryItem>, Rejection> {
    let value = table
        .get("summary")
        .map_err(|error| Rejection::at(path, error.0))?;
    let Shape::Table(items) = value.shape() else {
        if matches!(value.shape(), Shape::Nil) {
            return Ok(Vec::new());
        }
        w.warn(
            path,
            format!("{at}.summary"),
            WarningReason::InvalidToken,
            Some(type_name(&value).to_owned()),
        );
        return Ok(Vec::new());
    };
    let keys = keys_of(&items).map_err(|error| Rejection::at(path, error))?;
    let sequence = Sequence::from_keys(&keys);
    if sequence.length > SUMMARY_LIMIT {
        w.warn(
            path,
            format!("{at}.summary"),
            WarningReason::TooMany,
            Some(sequence.length.to_string()),
        );
    }
    let mut result = Vec::with_capacity(sequence.length.min(SUMMARY_LIMIT));
    for index in 1..=sequence.length.min(SUMMARY_LIMIT) {
        let item = items
            .index(index as i64)
            .map_err(|error| Rejection::at(path, error.0))?;
        let label = format!("{at}.summary[{index}]");
        let Shape::Table(item_table) = item.shape() else {
            w.warn(
                path,
                &label,
                WarningReason::InvalidToken,
                Some(type_name(&item).to_owned()),
            );
            continue;
        };
        w.count(path)?;
        if let Some(parsed) = summary_item(w, &item_table, path, &label)? {
            result.push(parsed);
        }
    }
    Ok(result)
}

fn summary_item<S: Source>(
    w: &mut Walker,
    item: &S,
    path: &ElementPath,
    at: &str,
) -> Result<Option<SummaryItem>, Rejection> {
    let Some(label) = raw_string(w, item, path, "label", &format!("{at}.label"))? else {
        w.warn(
            path,
            format!("{at}.label"),
            WarningReason::InvalidToken,
            None,
        );
        return Ok(None);
    };
    let label = if label.len() > SUMMARY_LABEL_BYTES {
        w.warn(
            path,
            format!("{at}.label"),
            WarningReason::TooMany,
            Some(label.len().to_string()),
        );
        cut(&label, SUMMARY_LABEL_BYTES)
    } else {
        label
    };
    let aggregate_name = raw_string(w, item, path, "aggregate", &format!("{at}.aggregate"))?;
    let Some(aggregate) = aggregate_name.as_deref().and_then(Aggregate::from_name) else {
        w.warn(
            path,
            format!("{at}.aggregate"),
            WarningReason::InvalidToken,
            aggregate_name,
        );
        return Ok(None);
    };
    let field = field_value(w, item, path, "field", &format!("{at}.field"))?;
    if field.is_none() && aggregate != Aggregate::Count {
        w.warn(
            path,
            format!("{at}.field"),
            WarningReason::InvalidToken,
            None,
        );
        return Ok(None);
    }
    let format = format(w, item, path, at)?;
    let where_value = item
        .get("where")
        .map_err(|error| Rejection::at(path, error.0))?;
    let mut filter = match where_value.shape() {
        Shape::Nil => None,
        Shape::Table(where_table) => {
            rule_test(w, &where_table, path, &format!("{at}.where"), 0)?
        }
        _ => {
            w.warn(
                path,
                format!("{at}.where"),
                WarningReason::RuleDropped,
                Some(type_name(&where_value).to_owned()),
            );
            None
        }
    };
    if field.is_none()
        && let Some(test) = &filter
        && test.field.is_none()
    {
        w.warn(
            path,
            format!("{at}.where"),
            WarningReason::RuleDropped,
            None,
        );
        filter = None;
    }
    Ok(Some(SummaryItem {
        label,
        aggregate,
        field,
        format,
        filter,
    }))
}

/// Reads the `width` and `height` keys of a sizable primitive.
pub(super) fn sizing<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
) -> Result<Sizing, Rejection> {
    Ok(Sizing {
        width: length(w, table, path, "width")?.unwrap_or(Length::Shrink),
        height: length(w, table, path, "height")?.unwrap_or(Length::Shrink),
    })
}

fn length<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
    key: &str,
) -> Result<Option<Length>, Rejection> {
    let value = table
        .get(key)
        .map_err(|error| Rejection::at(path, error.0))?;
    match value.shape() {
        Shape::Nil => Ok(None),
        Shape::Str(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            match text.as_ref() {
                "fill" => Ok(Some(Length::Fill)),
                "shrink" => Ok(Some(Length::Shrink)),
                _ => {
                    w.warn(
                        path,
                        key,
                        WarningReason::InvalidToken,
                        Some(text.into_owned()),
                    );
                    Ok(None)
                }
            }
        }
        Shape::Table(table) => {
            let portion = table
                .get("portion")
                .map_err(|error| Rejection::at(path, error.0))?;
            let portion = match portion.shape() {
                Shape::Integer(value) if (1..=12).contains(&value) => Some(value as u8),
                Shape::Number(value)
                    if value.is_finite()
                        && value.fract() == 0.0
                        && (1.0..=12.0).contains(&value) =>
                {
                    Some(value as u8)
                }
                _ => {
                    w.warn(
                        path,
                        key,
                        WarningReason::InvalidToken,
                        Some(type_name(&portion).to_owned()),
                    );
                    None
                }
            };
            match portion.and_then(std::num::NonZeroU8::new) {
                Some(portion) => Ok(Some(Length::Portion(portion))),
                None => Ok(None),
            }
        }
        _ => {
            w.warn(
                path,
                key,
                WarningReason::InvalidToken,
                Some(type_name(&value).to_owned()),
            );
            Ok(None)
        }
    }
}

/// Reads `align_x` or `align_y`.
pub(super) fn align_axis<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
    key: &str,
) -> Result<Option<Align>, Rejection> {
    let value = table
        .get(key)
        .map_err(|error| Rejection::at(path, error.0))?;
    match value.shape() {
        Shape::Nil => Ok(None),
        Shape::Str(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            match Align::from_name(&text) {
                Some(align) => Ok(Some(align)),
                None => {
                    w.warn(
                        path,
                        key,
                        WarningReason::InvalidToken,
                        Some(text.into_owned()),
                    );
                    Ok(None)
                }
            }
        }
        _ => {
            w.warn(
                path,
                key,
                WarningReason::InvalidToken,
                Some(type_name(&value).to_owned()),
            );
            Ok(None)
        }
    }
}

/// Reads the `max_width` key.
pub(super) fn max_width<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
) -> Result<Option<MaxWidth>, Rejection> {
    let value = table
        .get("max_width")
        .map_err(|error| Rejection::at(path, error.0))?;
    match value.shape() {
        Shape::Nil => Ok(None),
        Shape::Str(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            match MaxWidth::from_name(&text) {
                Some(width) => Ok(Some(width)),
                None => {
                    w.warn(
                        path,
                        "max_width",
                        WarningReason::InvalidToken,
                        Some(text.into_owned()),
                    );
                    Ok(None)
                }
            }
        }
        _ => {
            w.warn(
                path,
                "max_width",
                WarningReason::InvalidToken,
                Some(type_name(&value).to_owned()),
            );
            Ok(None)
        }
    }
}

/// Reads the `radius` key of a container.
pub(super) fn radius<S: Source>(
    w: &mut Walker,
    table: &S,
    path: &ElementPath,
) -> Result<Option<CornerRadius>, Rejection> {
    let value = table
        .get("radius")
        .map_err(|error| Rejection::at(path, error.0))?;
    match value.shape() {
        Shape::Nil => Ok(None),
        Shape::Str(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            match CornerRadius::from_name(&text) {
                Some(radius) => Ok(Some(radius)),
                None => {
                    w.warn(
                        path,
                        "radius",
                        WarningReason::InvalidToken,
                        Some(text.into_owned()),
                    );
                    Ok(None)
                }
            }
        }
        _ => {
            w.warn(
                path,
                "radius",
                WarningReason::InvalidToken,
                Some(type_name(&value).to_owned()),
            );
            Ok(None)
        }
    }
}
