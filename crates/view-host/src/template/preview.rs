//! Builds the Preview_Summary from a rendered `ViewNode`.
//!
//! The summary uses the same Display_Order and `cell_text` the widgets use, so
//! a cell reads exactly as the host would draw it. The result is plain data;
//! `ai-host` turns it into the text the model reads.

use view_model::field::FieldRef;
use view_model::format::FixedOffset;
use view_model::node::ViewNode;
use view_model::preview::{PreviewColumn, PreviewData, PreviewTemplate};
use view_model::tokens::Density;

use crate::template::kind::{CellContent, cell_text};
use crate::template::store::{EntryStore, StoreEntry};
use crate::template::{
    TemplateConfig, TemplateKind, TemplateMetrics, TemplateState, config_from, display,
};

/// The most rows a Preview_Summary shows.
pub const PREVIEW_ROWS: usize = 5;

/// Summarizes `node` over `rows`, as the template would draw them.
pub fn summarize(node: &ViewNode, rows: &[StoreEntry], _now_ms: i64) -> PreviewData {
    let Some(config) = config_from(node) else {
        return PreviewData {
            template: PreviewTemplate::Table,
            score: 0.0,
            columns: Vec::new(),
            shown: 0,
            groups: Vec::new(),
            rows: Vec::new(),
            empty_columns: Vec::new(),
            cut_note: None,
            scraped_note: None,
        };
    };
    let template = preview_template(config.kind);
    let columns = preview_columns(&config);
    let store = {
        let mut store = EntryStore::default();
        store.set_entries(rows.to_vec());
        store
    };
    let metrics = TemplateMetrics::new(Density::Comfortable, config.grid.map(|grid| grid.tile));
    let (state, _notes) = TemplateState::create(&config, &store, metrics);
    let order = display::build(&store, &state);
    let zone = FixedOffset::UTC;

    let shown_rows: Vec<Vec<String>> = order
        .entry_ids
        .iter()
        .take(PREVIEW_ROWS)
        .map(|id| {
            let entry = store.get(id);
            columns
                .iter()
                .map(|column| match entry {
                    Some(entry) => cell_string(cell_text(entry, &column.field, &zone)),
                    None => String::new(),
                })
                .collect()
        })
        .collect();

    let empty_columns = columns
        .iter()
        .filter(|column| {
            order.entry_ids.iter().all(|id| {
                store.get(id).is_none_or(|entry| {
                    cell_text(entry, &column.field, &zone) == CellContent::Empty
                })
            })
        })
        .map(|column| column.label.clone())
        .collect();

    let groups = order
        .rows
        .iter()
        .filter_map(|row| match row {
            display::Row::Group { title, count } => Some((title.clone(), *count as usize)),
            display::Row::Entry { .. } => None,
        })
        .collect();

    PreviewData {
        template,
        score: 0.0,
        columns,
        shown: order.entry_ids.len(),
        groups,
        rows: shown_rows,
        empty_columns,
        cut_note: None,
        scraped_note: None,
    }
}

fn preview_template(kind: TemplateKind) -> PreviewTemplate {
    match kind {
        TemplateKind::Table => PreviewTemplate::Table,
        TemplateKind::Tree => PreviewTemplate::Tree,
        // UI: task 3.27 draws cards as their own tile shape.
        TemplateKind::Grid | TemplateKind::Cards => PreviewTemplate::Grid,
    }
}

fn preview_columns(config: &TemplateConfig<'_>) -> Vec<PreviewColumn> {
    if let Some(cards) = config.cards {
        let mut columns = vec![PreviewColumn {
            label: "title".to_owned(),
            field: cards.title.clone(),
            format: None,
        }];
        if let Some(field) = &cards.subtitle {
            columns.push(PreviewColumn {
                label: "subtitle".to_owned(),
                field: field.clone(),
                format: None,
            });
        }
        for field in &cards.fields {
            columns.push(PreviewColumn {
                label: field
                    .label
                    .clone()
                    .unwrap_or_else(|| field.field.to_string()),
                field: field.field.clone(),
                format: None,
            });
        }
        return columns;
    }
    if let Some(grid) = config.grid {
        let mut columns = vec![PreviewColumn {
            label: "title".to_owned(),
            field: grid.title.clone(),
            format: None,
        }];
        if let Some(field) = &grid.subtitle {
            columns.push(PreviewColumn {
                label: "subtitle".to_owned(),
                field: field.clone(),
                format: None,
            });
        }
        if let Some(field) = &grid.badges {
            columns.push(PreviewColumn {
                label: "badges".to_owned(),
                field: field.clone(),
                format: None,
            });
        }
        return columns;
    }
    config
        .columns
        .iter()
        .map(|column| PreviewColumn {
            label: column
                .label
                .clone()
                .unwrap_or_else(|| column.field.to_string()),
            field: column.field.clone(),
            format: None,
        })
        .collect()
}

fn cell_string(cell: CellContent) -> String {
    match cell {
        CellContent::Empty => String::new(),
        CellContent::Text(text) => text,
        CellContent::Check => "✓".to_owned(),
        CellContent::Badges(items) => items.join(", "),
    }
}

/// The first field of a template, for callers that need one.
pub fn primary_field(node: &ViewNode) -> Option<FieldRef> {
    let config = config_from(node)?;
    config
        .columns
        .first()
        .map(|column| column.field.clone())
        .or_else(|| config.grid.map(|grid| grid.title.clone()))
}

#[cfg(test)]
mod tests {
    use engine_core::dto::EntryKind;
    use proptest::prelude::*;
    use view_model::template::{ColumnAlign, ColumnSpec, TableSpec};
    use view_model::value::FieldSet;

    use super::*;

    fn column(field: FieldRef, label: &str) -> ColumnSpec {
        ColumnSpec {
            field,
            label: Some(label.to_owned()),
            width: std::num::NonZeroU16::new(1).expect("non-zero"),
            align: ColumnAlign::Start,
            ..ColumnSpec::default()
        }
    }

    fn table() -> ViewNode {
        ViewNode::Table(TableSpec {
            columns: vec![
                column(FieldRef::Name, "Name"),
                column(FieldRef::Size, "Size"),
                column(FieldRef::Kind, "Kind"),
            ],
            sort: None,
            groups: None,
            folders_first: false,
            ..TableSpec::default()
        })
    }

    fn entry(name: &str, size: Option<u64>, kind: EntryKind) -> StoreEntry {
        StoreEntry {
            id: view_model::action::SessionId::new(name),
            name: name.to_owned(),
            kind,
            ext: if kind == EntryKind::File {
                "txt".to_owned()
            } else {
                String::new()
            },
            size,
            modified: None,
            created: None,
            fields: FieldSet::new(),
            child_count: None,
        }
    }

    #[test]
    fn the_summary_matches_the_display_order_and_cell_function() {
        let rows = vec![
            entry("docs", None, EntryKind::Directory),
            entry("b.txt", Some(12), EntryKind::File),
            entry("a.txt", Some(5), EntryKind::File),
        ];
        let node = table();
        let summary = summarize(&node, &rows, 0);
        assert_eq!(summary.shown, 3);
        assert_eq!(summary.columns.len(), 3);
        assert_eq!(summary.rows[0][0], "a.txt");
        assert_eq!(summary.rows[1][0], "b.txt");
        assert_eq!(summary.rows[2][0], "docs");
        assert!(summary.empty_columns.is_empty());

        // The independent oracle: display order, then the cell function.
        let config = config_from(&node).expect("a template");
        let mut store = EntryStore::default();
        store.set_entries(rows.clone());
        let metrics = TemplateMetrics::new(Density::Comfortable, None);
        let (state, _) = TemplateState::create(&config, &store, metrics);
        let order = display::build(&store, &state);
        assert_eq!(summary.shown, order.entry_ids.len());
        for (index, id) in order.entry_ids.iter().take(PREVIEW_ROWS).enumerate() {
            let entry = store.get(id).expect("an entry");
            for (column, width) in summary.rows[index].iter().zip(summary.columns.iter()) {
                assert_eq!(
                    column,
                    &cell_string(cell_text(entry, &width.field, &FixedOffset::UTC))
                );
            }
        }
    }

    #[test]
    fn an_empty_column_is_named_in_the_summary() {
        let rows = vec![
            entry("b.txt", Some(12), EntryKind::File),
            entry("a.txt", Some(5), EntryKind::File),
        ];
        let node = ViewNode::Table(TableSpec {
            columns: vec![
                column(FieldRef::Name, "Name"),
                column(FieldRef::Created, "Created"),
            ],
            sort: None,
            groups: None,
            folders_first: false,
            ..TableSpec::default()
        });
        let summary = summarize(&node, &rows, 0);
        assert_eq!(summary.empty_columns, vec!["Created".to_owned()]);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        // Feature: plugin-mode, Property 10: The Preview_Summary matches the rendered ViewNode
        #[test]
        fn summaries_track_the_display_order(
            names in prop::collection::vec("[a-z0-9]{1,8}", 0..20),
            sizes in prop::collection::vec(prop::option::of(0u64..1_000_000), 0..20),
        ) {
            let count = names.len().min(sizes.len());
            let rows: Vec<StoreEntry> = (0..count)
                .map(|index| entry(&names[index], sizes[index], EntryKind::File))
                .collect();
            let node = table();
            let summary = summarize(&node, &rows, 0);

            let config = config_from(&node).expect("a template");
            let mut store = EntryStore::default();
            store.set_entries(rows);
            let metrics = TemplateMetrics::new(Density::Comfortable, None);
            let (state, _) = TemplateState::create(&config, &store, metrics);
            let order = display::build(&store, &state);

            prop_assert_eq!(summary.shown, order.entry_ids.len());
            prop_assert!(summary.rows.len() <= PREVIEW_ROWS);
            prop_assert_eq!(summary.rows.len(), order.entry_ids.len().min(PREVIEW_ROWS));
            for (index, id) in order.entry_ids.iter().take(PREVIEW_ROWS).enumerate() {
                let entry = store.get(id).expect("an entry");
                for (cell, column) in summary.rows[index].iter().zip(summary.columns.iter()) {
                    prop_assert_eq!(cell, &cell_string(cell_text(entry, &column.field, &FixedOffset::UTC)));
                }
            }
        }
    }
}
