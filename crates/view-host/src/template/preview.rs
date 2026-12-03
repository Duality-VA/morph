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

use crate::template::kind::{self, CellContent};
use crate::template::store::{EntryStore, StoreEntry};
use crate::template::{
    TemplateConfig, TemplateKind, TemplateMetrics, TemplateState, config_from, display,
};
use view_model::format::FormatTime;

/// The most rows a Preview_Summary shows.
pub const PREVIEW_ROWS: usize = 5;

/// Summarizes `node` over `rows`, as the template would draw them.
pub fn summarize(node: &ViewNode, rows: &[StoreEntry], now_ms: i64) -> PreviewData {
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
    let specs = preview_specs(&config);
    let store = {
        let mut store = EntryStore::default();
        store.set_entries(rows.to_vec());
        store
    };
    let metrics = TemplateMetrics::for_config(Density::Comfortable, &config);
    let (mut state, _notes) = TemplateState::create(&config, &store, metrics);
    state.set_now(now_ms, false);
    let order = display::build(&store, &state);
    let zone = FixedOffset::UTC;
    let at = FormatTime {
        zone: &zone,
        now_ms,
    };

    let shown_rows: Vec<Vec<String>> = order
        .entry_ids
        .iter()
        .take(PREVIEW_ROWS)
        .map(|id| {
            let entry = store.get(id);
            specs
                .iter()
                .map(|column| match entry {
                    Some(entry) => preview_cell(entry, column, at),
                    None => String::new(),
                })
                .collect()
        })
        .collect();

    let empty_columns = specs
        .iter()
        .zip(&columns)
        .filter(|(column, _)| {
            order.entry_ids.iter().all(|id| {
                store
                    .get(id)
                    .is_none_or(|entry| kind::cell(entry, column, at).content == CellContent::Empty)
            })
        })
        .map(|(_, column)| column.label.clone())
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
        TemplateKind::Grid => PreviewTemplate::Grid,
        TemplateKind::Cards => PreviewTemplate::Cards,
    }
}

fn preview_cell(
    entry: &StoreEntry,
    column: &view_model::template::ColumnSpec,
    at: FormatTime<'_>,
) -> String {
    let cell = kind::cell(entry, column, at);
    let text = cell_string(cell.content);
    match cell.tone {
        Some(tone) => format!("{text} [{}]", tone.as_str()),
        None => text,
    }
}

fn preview_specs(config: &TemplateConfig<'_>) -> Vec<view_model::template::ColumnSpec> {
    use view_model::template::ColumnSpec;

    let column = |field: FieldRef| {
        ColumnSpec::of(
            field,
            std::num::NonZeroU16::new(1).expect("one"),
            view_model::template::ColumnAlign::Start,
        )
    };
    if let Some(cards) = config.cards {
        let mut specs = vec![column(cards.title.clone())];
        if let Some(field) = &cards.subtitle {
            specs.push(column(field.clone()));
        }
        for field in &cards.fields {
            let mut spec = column(field.field.clone());
            spec.format = field.format.clone();
            spec.rules = field.rules.clone();
            specs.push(spec);
        }
        return specs;
    }
    if let Some(grid) = config.grid {
        let mut specs = vec![column(grid.title.clone())];
        if let Some(field) = &grid.subtitle {
            specs.push(column(field.clone()));
        }
        if let Some(field) = &grid.badges {
            specs.push(column(field.clone()));
        }
        return specs;
    }
    if config.columns.is_empty() {
        return view_model::template::TableSpec::default_columns();
    }
    config
        .columns
        .iter()
        .filter(|column| column.visible)
        .cloned()
        .collect()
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
                format: field.format.as_ref().map(|format| format.as_str()),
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
        .filter(|column| column.visible)
        .map(|column| PreviewColumn {
            label: column
                .label
                .clone()
                .unwrap_or_else(|| column.field.to_string()),
            field: column.field.clone(),
            format: column.format.as_ref().map(|format| format.as_str()),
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
        .or_else(|| config.cards.map(|cards| cards.title.clone()))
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
                    &cell_string(
                        kind::cell(
                            entry,
                            &ColumnSpec::of(
                                width.field.clone(),
                                std::num::NonZeroU16::new(1).expect("one"),
                                ColumnAlign::Start
                            ),
                            FormatTime {
                                zone: &FixedOffset::UTC,
                                now_ms: 0
                            }
                        )
                        .content
                    )
                );
            }
        }
    }

    #[test]
    fn a_rule_tone_is_shown_next_to_the_cell() {
        use view_model::rules::{CellRule, Condition, Num, RuleEffect, RuleTest};

        let mut column = ColumnSpec::of(
            FieldRef::Scraped(view_model::field::FieldName::new("amount").expect("field")),
            std::num::NonZeroU16::new(1).expect("one"),
            ColumnAlign::Start,
        );
        column.format = Some(view_model::template::ColumnFormat::Money { currency: None });
        column.rules = vec![CellRule {
            test: RuleTest {
                field: None,
                condition: Condition::Lt(Num::new(0.0).expect("finite")),
            },
            effect: RuleEffect {
                tone: Some(view_model::tokens::Tone::Danger),
                ..Default::default()
            },
        }];
        let node = ViewNode::Table(TableSpec {
            columns: vec![
                ColumnSpec::of(
                    FieldRef::Name,
                    std::num::NonZeroU16::new(3).expect("three"),
                    ColumnAlign::Start,
                ),
                column,
            ],
            ..TableSpec::default()
        });
        let mut entry = entry("a", None, EntryKind::File);
        entry.fields.insert(
            view_model::field::FieldName::new("amount").expect("field"),
            view_model::value::FieldValue::Number(-12.5),
        );
        let summary = summarize(&node, &[entry], 0);
        assert_eq!(summary.columns[1].format.as_deref(), Some("money"));
        assert_eq!(summary.rows[0][1], "-12.50 [danger]");
    }

    #[test]
    fn a_cards_template_lists_its_title_subtitle_and_fields() {
        use view_model::template::{CardField, CardsSpec};

        let node = ViewNode::Cards(CardsSpec {
            title: FieldRef::Name,
            subtitle: Some(FieldRef::Size),
            fields: vec![CardField {
                field: FieldRef::Ext,
                label: Some("Type".to_owned()),
                format: Some(view_model::template::ColumnFormat::Text),
                rules: Vec::new(),
            }],
            ..CardsSpec::default()
        });
        let summary = summarize(&node, &[entry("a.txt", Some(5), EntryKind::File)], 0);
        assert_eq!(summary.template, PreviewTemplate::Cards);
        assert_eq!(summary.columns.len(), 3);
        assert_eq!(summary.columns[2].label, "Type");
        assert_eq!(summary.rows[0][0], "a.txt");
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
            let groups: Vec<(String, usize)> = order
                .rows
                .iter()
                .filter_map(|row| match row {
                    display::Row::Group { title, count } => Some((title.clone(), *count as usize)),
                    display::Row::Entry { .. } => None,
                })
                .collect();
            prop_assert_eq!(summary.groups, groups);
            for (index, id) in order.entry_ids.iter().take(PREVIEW_ROWS).enumerate() {
                let entry = store.get(id).expect("an entry");
                for (cell, column) in summary.rows[index].iter().zip(summary.columns.iter()) {
                    let spec = ColumnSpec::of(
                        column.field.clone(),
                        std::num::NonZeroU16::new(1).expect("one"),
                        ColumnAlign::Start,
                    );
                    prop_assert_eq!(
                        cell,
                        &cell_string(kind::cell(entry, &spec, FormatTime { zone: &FixedOffset::UTC, now_ms: 0 }).content)
                    );
                }
            }
        }

        // Feature: plugin-mode, Property 10: The Preview_Summary matches the rendered ViewNode
        #[test]
        fn card_summaries_track_the_tile_fields(
            names in prop::collection::vec("[a-z0-9]{1,8}", 0..10),
            sizes in prop::collection::vec(proptest::option::of(0u64..1_000_000), 0..10),
        ) {
            use view_model::template::{CardField, CardsSpec};

            let count = names.len().min(sizes.len());
            let rows: Vec<StoreEntry> = (0..count)
                .map(|index| entry(&names[index], sizes[index], EntryKind::File))
                .collect();
            let node = ViewNode::Cards(CardsSpec {
                title: FieldRef::Name,
                subtitle: Some(FieldRef::Size),
                fields: vec![CardField {
                    field: FieldRef::Ext,
                    label: Some("Type".to_owned()),
                    format: None,
                    rules: Vec::new(),
                }],
                ..CardsSpec::default()
            });
            let summary = summarize(&node, &rows, 0);
            prop_assert_eq!(summary.template, PreviewTemplate::Cards);
            prop_assert_eq!(summary.columns.len(), 3);

            let config = config_from(&node).expect("a template");
            let specs = preview_specs(&config);
            let mut store = EntryStore::default();
            store.set_entries(rows);
            let metrics = TemplateMetrics::new(
                Density::Comfortable,
                Some(view_model::template::TileSize::Md),
            );
            let (state, _) = TemplateState::create(&config, &store, metrics);
            let order = display::build(&store, &state);
            for (index, id) in order.entry_ids.iter().take(PREVIEW_ROWS).enumerate() {
                let entry = store.get(id).expect("an entry");
                for (cell, spec) in summary.rows[index].iter().zip(specs.iter()) {
                    prop_assert_eq!(
                        cell,
                        &cell_string(
                            kind::cell(
                                entry,
                                spec,
                                FormatTime { zone: &FixedOffset::UTC, now_ms: 0 }
                            )
                            .content
                        )
                    );
                }
            }
        }
    }
}
