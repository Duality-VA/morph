//! Host-built groups for `group_by` (Requirement 22.2).

use view_model::action::SessionId;
use view_model::field::FieldRef;
use view_model::format::{self, FormatTime};
use view_model::group::{self, GroupKey, ResolvedGroup};
use view_model::template::{Bucket, ColumnFormat, ColumnSpec, GroupBy};
use view_model::value::{CellValue, KindText};

use crate::template::kind::value_of;
use crate::template::store::{EntryStore, StoreEntry};
use crate::template::{TemplateSpec, rules};
use crate::view_area::analysis::{RenderNote, RenderNoteKind};

/// Builds the groups a `group_by` asks for, in ascending key order.
pub fn groups(
    store: &EntryStore,
    spec: &TemplateSpec,
    sorted: &[SessionId],
    by: &GroupBy,
    columns: &[ColumnSpec],
    at: FormatTime<'_>,
) -> (Vec<ResolvedGroup>, Vec<RenderNote>) {
    let column = columns.iter().find(|column| column.field == by.field);
    let format = column.and_then(|column| column.format.clone());
    let mut misfit = false;
    let (resolved, cut) = group::bucket(sorted, |id| {
        let entry = store.get(id)?;
        if let FieldRef::Computed(_) = &by.field {
            return computed_group(store, entry, by, spec, at, &mut misfit);
        }
        let value = value_of(entry, &by.field)?;
        key_and_title(&value, by.bucket, format.as_ref(), at, &mut misfit)
    });

    let mut notes = Vec::new();
    if misfit {
        notes.push(RenderNote {
            kind: RenderNoteKind::Substitution,
            message: format!(
                "group_by bucket \"{}\" does not fit these values; every entry is in Other",
                by.bucket.map(Bucket::as_str).unwrap_or("first_letter")
            ),
        });
    }
    if cut {
        notes.push(RenderNote {
            kind: RenderNoteKind::Substitution,
            message: format!(
                "group_by built more than {} groups; the rest are in Other",
                view_model::group::MAX_GROUPS
            ),
        });
    }
    (resolved, notes)
}

fn computed_group(
    store: &EntryStore,
    entry: &StoreEntry,
    by: &GroupBy,
    spec: &TemplateSpec,
    at: FormatTime<'_>,
    misfit: &mut bool,
) -> Option<(GroupKey, String)> {
    let FieldRef::Computed(key) = &by.field else {
        return None;
    };
    let column = spec
        .columns
        .iter()
        .find(|column| matches!(&column.field, FieldRef::Computed(other) if other == key))?;
    let computed = column.computed.as_ref()?;
    let (index, from) = rules::computed_key(computed, &column.rules, entry, at.now_ms);
    let effect = if index < column.rules.len() {
        &column.rules[index].effect
    } else {
        &computed.default
    };
    let from_value = from?;
    let title = match &effect.text {
        Some(text) => text.clone(),
        None => key_and_title(&from_value, by.bucket, column.format.as_ref(), at, misfit)?.1,
    };
    let _ = store;
    let number = view_model::rules::Num::new(index as f64)?;
    Some((GroupKey::Number(number), title))
}

fn key_and_title(
    value: &CellValue<'_>,
    bucket: Option<Bucket>,
    format: Option<&ColumnFormat>,
    at: FormatTime<'_>,
    misfit: &mut bool,
) -> Option<(GroupKey, String)> {
    match value {
        CellValue::Text(text) => match bucket {
            Some(Bucket::FirstLetter) => {
                let first = text.chars().next()?;
                let title = if first.is_ascii_digit() {
                    "#".to_owned()
                } else {
                    first.to_uppercase().collect::<String>()
                };
                Some((GroupKey::Text(title.clone()), title))
            }
            Some(_) => {
                *misfit = true;
                None
            }
            None => Some((GroupKey::Text((*text).to_owned()), (*text).to_owned())),
        },
        CellValue::Kind(kind) => {
            let text = match kind {
                KindText::Folder => "Folder",
                KindText::File => "File",
                KindText::Link => "Link",
                KindText::Other => "Other",
                KindText::ExtFile(ext) => {
                    return key_and_title(&CellValue::Text(ext), bucket, format, at, misfit);
                }
            };
            Some((GroupKey::Text(text.to_owned()), text.to_owned()))
        }
        CellValue::Number(number) => {
            let number = view_model::rules::Num::new(*number)?;
            Some((
                GroupKey::Number(number),
                title_of(value, number.get(), format, at),
            ))
        }
        CellValue::Bytes(bytes) => {
            let number = view_model::rules::Num::new(*bytes as f64)?;
            Some((
                GroupKey::Number(number),
                title_of(value, number.get(), format, at),
            ))
        }
        CellValue::Count(count) => {
            let number = view_model::rules::Num::new(f64::from(count.n))?;
            Some((
                GroupKey::Number(number),
                title_of(value, number.get(), format, at),
            ))
        }
        CellValue::Bool(value) => {
            let title = if *value { "Yes" } else { "No" };
            Some((GroupKey::Bool(*value), title.to_owned()))
        }
        CellValue::Time(time) => {
            let date = format::date(*time, at.zone);
            let day = date.split(' ').next().unwrap_or("").to_owned();
            match bucket {
                Some(Bucket::Month) => {
                    let month = day.chars().take(7).collect::<String>();
                    Some((GroupKey::Text(month.clone()), month))
                }
                Some(Bucket::Year) => {
                    let year = day.chars().take(4).collect::<String>();
                    Some((GroupKey::Text(year.clone()), year))
                }
                Some(Bucket::FirstLetter) => {
                    *misfit = true;
                    None
                }
                None => Some((GroupKey::Text(day.clone()), day)),
            }
        }
        CellValue::List(items) => {
            let first = items.first()?;
            match bucket {
                Some(Bucket::FirstLetter) => key_and_title(
                    &CellValue::Text(first),
                    Some(Bucket::FirstLetter),
                    format,
                    at,
                    misfit,
                ),
                Some(_) => {
                    *misfit = true;
                    None
                }
                None => Some((GroupKey::Text(first.clone()), first.clone())),
            }
        }
    }
}

fn title_of(
    value: &CellValue<'_>,
    number: f64,
    format: Option<&ColumnFormat>,
    at: FormatTime<'_>,
) -> String {
    if let Some(format) = format {
        match view_model::format::apply(format, value, at) {
            view_model::format::Formatted::Text(text)
            | view_model::format::Formatted::Misfit(text) => return text,
        }
    }
    match value {
        CellValue::Bytes(bytes) => format::size(*bytes),
        CellValue::Count(count) => {
            let text = format::count(u64::from(count.n), "item");
            if count.cut {
                text.replacen(' ', "+ ", 1)
            } else {
                text
            }
        }
        _ => format::number(number, 2).unwrap_or_else(|| number.to_string()),
    }
}
