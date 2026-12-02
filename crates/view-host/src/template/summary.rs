//! The Summary_Strip totals (Requirement 25).

use view_model::field::FieldRef;
use view_model::format::{self, FormatTime};
use view_model::template::{Aggregate, ColumnFormat, SummaryItem, SummaryValue};
use view_model::value::{CellValue, ChildCount};

use crate::template::kind::value_of;
use crate::template::store::StoreEntry;

/// Computes every summary item over the displayed entries (Requirement 25.3).
pub fn compute<'e>(
    items: &[SummaryItem],
    entries: impl Iterator<Item = &'e StoreEntry>,
    at: FormatTime<'_>,
    scraping: bool,
) -> Vec<SummaryValue> {
    let entries: Vec<&StoreEntry> = entries.collect();
    items
        .iter()
        .map(|item| compute_one(item, &entries, at, scraping))
        .collect()
}

fn compute_one<'e>(
    item: &SummaryItem,
    entries: &[&'e StoreEntry],
    at: FormatTime<'_>,
    scraping: bool,
) -> SummaryValue {
    let mut count = 0_u64;
    let mut sum = 0.0_f64;
    let mut sum_count = 0_u64;
    let mut extreme: Option<CellValue<'e>> = None;
    let pending = scraping && reads_scraped(item);

    for entry in entries {
        if let Some(filter) = &item.filter {
            let field = filter.field.as_ref().or(item.field.as_ref());
            let value = field.and_then(|field| value_of(entry, field));
            if !view_model::rules::holds(&filter.condition, value.as_ref(), at.now_ms) {
                continue;
            }
        }
        match item.aggregate {
            Aggregate::Count => {
                if let Some(field) = &item.field {
                    if value_of(entry, field).is_some() {
                        count += 1;
                    }
                } else {
                    count += 1;
                }
            }
            Aggregate::Sum | Aggregate::Avg => {
                if let Some(value) = item.field.as_ref().and_then(|field| value_of(entry, field))
                    && let Some(number) = value.as_number()
                {
                    sum += number;
                    sum_count += 1;
                }
            }
            Aggregate::Min | Aggregate::Max => {
                if let Some(value) = item.field.as_ref().and_then(|field| value_of(entry, field))
                    && let Some(number) = value.as_number()
                {
                    let replace = match &extreme {
                        None => true,
                        Some(current) => {
                            let current = current.as_number().unwrap_or(number);
                            if item.aggregate == Aggregate::Min {
                                number < current
                            } else {
                                number > current
                            }
                        }
                    };
                    if replace {
                        extreme = Some(value);
                    }
                }
            }
        }
    }

    let (text, any) = match item.aggregate {
        Aggregate::Count => {
            let text = match &item.format {
                Some(format) => format_value(
                    format,
                    &CellValue::Count(ChildCount {
                        n: u32::try_from(count).unwrap_or(u32::MAX),
                        cut: false,
                    }),
                    at,
                ),
                None => format::count(count, ""),
            };
            (text, true)
        }
        Aggregate::Sum => {
            let text = match &item.format {
                Some(format) => format_value(format, &CellValue::Number(sum), at),
                None => format::number(sum, 2).unwrap_or_else(|| sum.to_string()),
            };
            (text, sum_count > 0)
        }
        Aggregate::Avg => {
            let value = if sum_count == 0 {
                None
            } else {
                Some(sum / sum_count as f64)
            };
            let text = match (value, &item.format) {
                (Some(value), Some(format)) => format_value(format, &CellValue::Number(value), at),
                (Some(value), None) => {
                    format::number(value, 2).unwrap_or_else(|| value.to_string())
                }
                (None, _) => "–".to_owned(),
            };
            (text, value.is_some())
        }
        Aggregate::Min | Aggregate::Max => {
            let text = match (&extreme, &item.format) {
                (Some(value), Some(format)) => format_value(format, value, at),
                (Some(value), None) => default_text(value, at),
                (None, _) => "–".to_owned(),
            };
            (text, extreme.is_some())
        }
    };

    SummaryValue {
        label: item.label.clone(),
        text: if any { text } else { "–".to_owned() },
        pending,
    }
}

fn reads_scraped(item: &SummaryItem) -> bool {
    fn scraped(field: &FieldRef) -> bool {
        matches!(field, FieldRef::Scraped(_))
    }
    item.field.as_ref().is_some_and(scraped)
        || item
            .filter
            .as_ref()
            .and_then(|filter| filter.field.as_ref())
            .is_some_and(scraped)
}

fn format_value(format: &ColumnFormat, value: &CellValue<'_>, at: FormatTime<'_>) -> String {
    match format::apply(format, value, at) {
        format::Formatted::Text(text) | format::Formatted::Misfit(text) => text,
    }
}

fn default_text(value: &CellValue<'_>, at: FormatTime<'_>) -> String {
    match value {
        CellValue::Time(time) => format::date(*time, at.zone),
        CellValue::Bytes(bytes) => format::size(*bytes),
        CellValue::Count(count) => {
            let text = format::count(u64::from(count.n), "");
            if count.cut {
                text.replacen(' ', "+ ", 1)
            } else {
                text
            }
        }
        CellValue::Text(text) => (*text).to_owned(),
        CellValue::Bool(value) => value.to_string(),
        CellValue::Number(number) => {
            format::number(*number, 2).unwrap_or_else(|| number.to_string())
        }
        CellValue::Kind(kind) => kind.to_string(),
        CellValue::List(items) => items.join(", "),
    }
}

#[cfg(test)]
mod tests {
    use engine_core::dto::EntryKind;
    use proptest::prelude::*;
    use view_model::action::SessionId;
    use view_model::field::FieldName;
    use view_model::rules::{Condition, Num, RuleTest};
    use view_model::value::FieldValue;

    use super::*;
    use crate::template::store::FixtureStore;

    fn at() -> FormatTime<'static> {
        FormatTime {
            zone: &view_model::format::FixedOffset::UTC,
            now_ms: 0,
        }
    }

    fn item(label: &str, aggregate: Aggregate, field: Option<FieldRef>) -> SummaryItem {
        SummaryItem {
            label: label.to_owned(),
            aggregate,
            field,
            format: None,
            filter: None,
        }
    }

    fn entries(values: &[f64]) -> Vec<StoreEntry> {
        values
            .iter()
            .enumerate()
            .map(|(index, value)| {
                let mut entry = FixtureStore::file(&format!("e{index}"), &format!("n{index}"));
                entry.fields.insert(
                    FieldName::new("n").expect("field"),
                    FieldValue::Number(*value),
                );
                entry
            })
            .collect()
    }

    #[test]
    fn the_aggregates_follow_the_design_table() {
        let store = FixtureStore::store(entries(&[1.0, 2.0, 4.0]));
        let field = FieldRef::Scraped(FieldName::new("n").expect("field"));
        let items = vec![
            item("Count", Aggregate::Count, None),
            item("Sum", Aggregate::Sum, Some(field.clone())),
            item("Min", Aggregate::Min, Some(field.clone())),
            item("Max", Aggregate::Max, Some(field.clone())),
            item("Avg", Aggregate::Avg, Some(field)),
        ];
        let values = compute(&items, store.entries().iter(), at(), false);
        assert_eq!(values[0].text, "3");
        assert_eq!(values[1].text, "7");
        assert_eq!(values[2].text, "1");
        assert_eq!(values[3].text, "4");
        assert_eq!(values[4].text, "2.33");
    }

    #[test]
    fn an_empty_selection_shows_an_en_dash() {
        let store = FixtureStore::store(Vec::new());
        let items = vec![item(
            "Sum",
            Aggregate::Sum,
            Some(FieldRef::Scraped(FieldName::new("n").expect("field"))),
        )];
        let values = compute(&items, store.entries().iter(), at(), false);
        assert_eq!(values[0].text, "–");
    }

    #[test]
    fn a_where_filter_selects_the_contributing_entries() {
        let store = FixtureStore::store(entries(&[1.0, 2.0, 4.0]));
        let field = FieldRef::Scraped(FieldName::new("n").expect("field"));
        let mut sum = item("Sum", Aggregate::Sum, Some(field.clone()));
        sum.filter = Some(RuleTest {
            field: Some(field.clone()),
            condition: Condition::Gt(Num::new(1.5).expect("finite")),
        });
        let values = compute(&[sum], store.entries().iter(), at(), false);
        assert_eq!(values[0].text, "6");
    }

    #[test]
    fn scraping_marks_an_item_that_reads_a_scraped_field_pending() {
        let store = FixtureStore::store(entries(&[1.0]));
        let sum = item(
            "Sum",
            Aggregate::Sum,
            Some(FieldRef::Scraped(FieldName::new("n").expect("field"))),
        );
        let values = compute(&[sum], store.entries().iter(), at(), true);
        assert!(values[0].pending);
        let count = item("Count", Aggregate::Count, None);
        let values = compute(&[count], store.entries().iter(), at(), true);
        assert!(!values[0].pending);
    }

    #[test]
    fn fixture_entries_are_files() {
        let store = FixtureStore::store(entries(&[1.0]));
        assert_eq!(store.entries()[0].kind, EntryKind::File);
        assert_eq!(store.entries()[0].id, SessionId::new("e0"));
    }

    // Feature: plugin-mode, Property 17: Summary aggregates equal a reference computation
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn aggregates_equal_a_plain_loop(values in prop::collection::vec(-1_000.0f64..1_000.0, 0..30)) {
            let store = FixtureStore::store(entries(&values));
            let field = FieldRef::Scraped(FieldName::new("n").expect("field"));
            let items = vec![
                item("Count", Aggregate::Count, Some(field.clone())),
                item("Sum", Aggregate::Sum, Some(field.clone())),
                item("Avg", Aggregate::Avg, Some(field.clone())),
                item("Min", Aggregate::Min, Some(field.clone())),
                item("Max", Aggregate::Max, Some(field.clone())),
            ];
            let computed_values = compute(&items, store.entries().iter(), at(), false);
            let mut sum = 0.0;
            let mut min = f64::INFINITY;
            let mut max = f64::NEG_INFINITY;
            for value in &values {
                sum += value;
                min = min.min(*value);
                max = max.max(*value);
            }
            let expected_count = values.len().to_string();
            prop_assert_eq!(computed_values[0].text.as_str(), expected_count.as_str());
            if values.is_empty() {
                prop_assert_eq!(computed_values[1].text.as_str(), "–");
            } else {
                let expected_sum = format::number(sum, 2).unwrap_or_else(|| sum.to_string());
                prop_assert_eq!(computed_values[1].text.as_str(), expected_sum.as_str());
            }
            if values.is_empty() {
                prop_assert_eq!(computed_values[2].text.as_str(), "–");
            } else {
                let avg = sum / values.len() as f64;
                let expected_avg = format::number(avg, 2).unwrap_or_else(|| avg.to_string());
                prop_assert_eq!(computed_values[2].text.as_str(), expected_avg.as_str());
                let expected_min = format::number(min, 2).unwrap_or_else(|| min.to_string());
                prop_assert_eq!(computed_values[3].text.as_str(), expected_min.as_str());
                let expected_max = format::number(max, 2).unwrap_or_else(|| max.to_string());
                prop_assert_eq!(computed_values[4].text.as_str(), expected_max.as_str());
            }
        }
    }
}
