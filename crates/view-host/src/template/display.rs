//! The Display_Order: sort, group and tree expansion (`view.md` §6.1, §6.2–§6.4).

use std::collections::{BTreeSet, HashSet};

use view_model::action::SessionId;
use view_model::field::FieldRef;
use view_model::group;
use view_model::template::{ColumnAlign, ColumnSpec, TableSpec};

use crate::template::sort::{SortKey, sort};
use crate::template::state::TemplateState;
use crate::template::store::{EntryStore, StoreEntry};
use crate::view_area::analysis::{RenderNote, RenderNoteKind};

/// The deepest tree level a row shows.
pub const MAX_DEPTH: usize = 16;

/// One Display_Order Row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// One entry.
    Entry {
        /// The entry's id.
        id: SessionId,
        /// The tree depth, one for the location's entries.
        depth: u8,
        /// The tree chevron, when any.
        chevron: Chevron,
    },
    /// A group heading.
    Group {
        /// The heading.
        title: String,
        /// The number of entries in the group.
        count: u64,
    },
}

/// A tree row's chevron slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chevron {
    /// No chevron.
    None,
    /// A collapsed folder.
    Collapsed,
    /// An expanded folder.
    Expanded,
}

/// The rows, entry ids, normalised columns and notes of one build.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DisplayOrder {
    /// The rows in Display_Order.
    pub rows: Vec<Row>,
    /// The Entry_Row ids only, in order.
    pub entry_ids: Vec<SessionId>,
    /// The normalised columns, table/tree only.
    pub columns: Vec<ColumnSpec>,
    /// Notes about this build.
    pub notes: Vec<RenderNote>,
}

/// Builds a Display_Order from the store and the cached template state.
pub fn build(store: &EntryStore, state: &TemplateState) -> DisplayOrder {
    let config = &state.config;
    let (columns, mut notes) = if config.kind.is_tiles() {
        (Vec::new(), Vec::new())
    } else {
        normalise_columns(&config.columns)
    };
    let mut order = DisplayOrder {
        rows: Vec::new(),
        entry_ids: Vec::new(),
        columns,
        notes: Vec::new(),
    };
    let key = SortKey {
        spec: &state.sort,
        folders_first: config.folders_first,
        size_as_count: config.columns.iter().any(|column| {
            matches!(column.field, FieldRef::Size)
                && column.folders == view_model::template::FolderCell::Count
        }),
    };
    let mut seen = HashSet::new();

    match config.kind {
        crate::template::TemplateKind::Table
        | crate::template::TemplateKind::Grid
        | crate::template::TemplateKind::Cards => {
            let sorted = sort(store.entries(), key);
            let sorted = dedup_ids(sorted, &mut seen);
            if let Some(groups) = config.groups.as_deref() {
                let (resolved, duplicates) = group::resolve(&sorted, groups);
                for duplicate in duplicates {
                    notes.push(duplicate_note(&duplicate));
                }
                for group in resolved {
                    order.rows.push(Row::Group {
                        title: group.title,
                        count: group.ids.len() as u64,
                    });
                    for id in group.ids {
                        if let Some(entry) = store.get(&id) {
                            push_entry(&mut order, entry, 1, Chevron::None);
                        }
                    }
                }
            } else {
                for id in sorted {
                    if let Some(entry) = store.get(&id) {
                        push_entry(&mut order, entry, 1, Chevron::None);
                    }
                }
            }
        }
        crate::template::TemplateKind::Tree => {
            let sorted = sort(store.entries(), key);
            let sorted = dedup_ids(sorted, &mut HashSet::new());
            if let Some(groups) = config.groups.as_deref() {
                let (resolved, duplicates) = group::resolve(&sorted, groups);
                for duplicate in duplicates {
                    notes.push(duplicate_note(&duplicate));
                }
                for group in resolved {
                    order.rows.push(Row::Group {
                        title: group.title,
                        count: group.ids.len() as u64,
                    });
                    let entries: Vec<StoreEntry> = group
                        .ids
                        .iter()
                        .filter_map(|id| store.get(id).cloned())
                        .collect();
                    walk(
                        store,
                        &mut order,
                        entries,
                        1,
                        key,
                        &mut seen,
                        &state.expanded,
                    );
                }
            } else {
                let entries: Vec<StoreEntry> = sorted
                    .iter()
                    .filter_map(|id| store.get(id).cloned())
                    .collect();
                walk(
                    store,
                    &mut order,
                    entries,
                    1,
                    key,
                    &mut seen,
                    &state.expanded,
                );
            }
        }
    }

    order.notes = notes;
    order
}

fn dedup_ids(ids: Vec<SessionId>, seen: &mut HashSet<SessionId>) -> Vec<SessionId> {
    ids.into_iter()
        .filter(|id| seen.insert(id.clone()))
        .collect()
}

fn push_entry(order: &mut DisplayOrder, entry: &StoreEntry, depth: u8, chevron: Chevron) {
    order.entry_ids.push(entry.id.clone());
    order.rows.push(Row::Entry {
        id: entry.id.clone(),
        depth,
        chevron,
    });
}

fn walk(
    store: &EntryStore,
    order: &mut DisplayOrder,
    entries: Vec<StoreEntry>,
    depth: usize,
    key: SortKey<'_>,
    seen: &mut HashSet<SessionId>,
    expanded: &BTreeSet<SessionId>,
) {
    if depth > MAX_DEPTH {
        return;
    }

    for id in sort(&entries, key) {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(entry) = store.get(&id) else {
            continue;
        };
        let is_dir = entry.kind == engine_core::dto::EntryKind::Directory;
        let chevron = if is_dir && depth < MAX_DEPTH {
            if expanded.contains(&id) {
                Chevron::Expanded
            } else {
                Chevron::Collapsed
            }
        } else {
            Chevron::None
        };

        push_entry(order, entry, depth as u8, chevron);
        if is_dir
            && depth < MAX_DEPTH
            && expanded.contains(&id)
            && let Some(children) = store.children(&id)
        {
            walk(
                store,
                order,
                children.to_vec(),
                depth + 1,
                key,
                seen,
                expanded,
            );
        }
    }
}

fn duplicate_note(id: &SessionId) -> RenderNote {
    RenderNote {
        kind: RenderNoteKind::DuplicateId,
        message: format!(
            "the group id \"{}\" appears more than once; only its first occurrence is shown",
            id.as_str()
        ),
    }
}

fn normalise_columns(columns: &[ColumnSpec]) -> (Vec<ColumnSpec>, Vec<RenderNote>) {
    if columns.is_empty() {
        return (TableSpec::default_columns(), Vec::new());
    }

    let mut result = columns.to_vec();
    let mut notes = Vec::new();
    let name_positions: Vec<usize> = result
        .iter()
        .enumerate()
        .filter(|(_, column)| column.field == FieldRef::Name)
        .map(|(index, _)| index)
        .collect();

    if name_positions.is_empty() {
        result.insert(
            0,
            ColumnSpec {
                field: FieldRef::Name,
                label: None,
                width: std::num::NonZeroU16::new(3).expect("three is non-zero"),
                align: ColumnAlign::Start,
                ..ColumnSpec::default()
            },
        );
        notes.push(RenderNote {
            kind: RenderNoteKind::Substitution,
            message: "the table had no name column; a name column was inserted first".to_owned(),
        });
    } else if name_positions[0] != 0 || name_positions.len() > 1 {
        let first_name = result.remove(name_positions[0]);
        result.retain(|column| column.field != FieldRef::Name);
        result.insert(0, first_name);
        notes.push(RenderNote {
            kind: RenderNoteKind::Substitution,
            message: "the name column was moved first and duplicate name columns were dropped"
                .to_owned(),
        });
    }

    (result, notes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::sort::{SortKey, sort};
    use crate::template::store::FixtureStore;
    use crate::template::{TemplateKind, TemplateMetrics, TemplateSpec};
    use proptest::prelude::*;
    use std::collections::{HashMap, HashSet};
    use view_model::template::Group;
    use view_model::tokens::Density;

    fn state(
        kind: TemplateKind,
        columns: Vec<ColumnSpec>,
        groups: Option<Vec<Group>>,
    ) -> TemplateState {
        let config = TemplateSpec {
            kind,
            columns,
            grid: None,
            cards: None,
            sort: None,
            groups,
            folders_first: true,
            now_ms: 0,
            scraping: false,
        };
        TemplateState::for_test(config, TemplateMetrics::new(Density::Comfortable, None))
    }

    #[test]
    fn table_deduplicates_and_normalises_columns() {
        let store = FixtureStore::store(vec![
            FixtureStore::file("a", "a.txt"),
            FixtureStore::file("a", "a.txt"),
            FixtureStore::dir("b", "b"),
        ]);
        let mut table = state(TemplateKind::Table, Vec::new(), None);
        let order = build(&store, &table);
        assert_eq!(
            order.entry_ids,
            vec![SessionId::new("b"), SessionId::new("a")]
        );
        assert_eq!(order.columns.len(), 4);
        assert_eq!(order.columns[0].field, FieldRef::Name);

        table.config.columns = vec![ColumnSpec {
            field: FieldRef::Size,
            label: None,
            width: std::num::NonZeroU16::new(1).expect("one"),
            align: ColumnAlign::End,
            ..ColumnSpec::default()
        }];
        let order = build(&store, &table);
        assert_eq!(order.columns[0].field, FieldRef::Name);
        assert!(!order.notes.is_empty());
    }

    #[test]
    fn groups_put_unnamed_entries_in_other() {
        let store = FixtureStore::store(vec![
            FixtureStore::file("a", "a"),
            FixtureStore::file("b", "b"),
        ]);
        let groups = Some(vec![view_model::template::Group {
            id: "g".to_owned(),
            title: "g".to_owned(),
            ids: vec![SessionId::new("b")],
        }]);
        let state = state(TemplateKind::Table, Vec::new(), groups);
        let order = build(&store, &state);
        assert!(matches!(&order.rows[0], Row::Group { title, .. } if title == "g"));
        assert!(matches!(&order.rows[2], Row::Group { title, .. } if title == "Other"));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        // Feature: view-templates, Property 13: Every build is finite and duplicate-free
        #[test]
        fn every_build_is_finite_and_duplicate_free(
            entries in prop::collection::vec((0u8..4, 0u8..8), 0..10),
            children in prop::collection::vec(
                (0u8..4, prop::collection::vec(0u8..4, 0..4)),
                0..5,
            ),
            group_ids in prop::collection::vec(
                prop::collection::vec(0u8..4, 0..5),
                0..4,
            ),
            grouped in any::<bool>(),
            kind in prop::sample::select(vec![
                TemplateKind::Table,
                TemplateKind::Tree,
                TemplateKind::Grid,
            ]),
        ) {
            let store_entries: Vec<_> = entries
                .iter()
                .map(|(id, tag)| {
                    FixtureStore::dir(&format!("id{id}"), &format!("name{tag}"))
                })
                .collect();
            let mut store = FixtureStore::store(store_entries);
            for (folder, kids) in &children {
                store.set_children(
                    SessionId::new(format!("id{folder}")),
                    kids.iter()
                        .map(|kid| {
                            FixtureStore::dir(&format!("id{kid}"), &format!("child{kid}"))
                        })
                        .collect(),
                );
            }

            let groups = grouped.then(|| {
                group_ids
                    .iter()
                    .enumerate()
                    .map(|(index, ids)| Group {
                        id: format!("g{index}"),
                        title: format!("g{index}"),
                        ids: ids.iter().map(|id| SessionId::new(format!("id{id}"))).collect(),
                    })
                    .collect::<Vec<_>>()
            });
            let mut state = state(kind, Vec::new(), groups);
            for index in 0..4u8 {
                state.expanded.insert(SessionId::new(format!("id{index}")));
            }

            let order = build(&store, &state);

            let mut seen = HashSet::new();
            for id in &order.entry_ids {
                prop_assert!(seen.insert(id.clone()), "duplicate Entry_Row for {id:?}");
            }

            if matches!(kind, TemplateKind::Table | TemplateKind::Grid) {
                let sorted = sort(
                    store.entries(),
                    SortKey {
                        spec: &state.sort,
                        folders_first: true,
                        size_as_count: false,
                    },
                );
                let mut first_names: HashMap<SessionId, String> = HashMap::new();
                for id in &sorted {
                    let Some(entry) = store.get(id) else { continue };
                    first_names
                        .entry(id.clone())
                        .or_insert_with(|| entry.name.clone());
                }
                for id in &order.entry_ids {
                    let entry = store.get(id).expect("a displayed id resolves");
                    prop_assert_eq!(
                        &entry.name,
                        first_names.get(id).expect("the sorted list holds the id"),
                        "the first sorted occurrence must be the one shown"
                    );
                }
            }

            if kind == TemplateKind::Tree {
                for row in &order.rows {
                    if let Row::Entry { depth, .. } = row {
                        prop_assert!(*depth <= MAX_DEPTH as u8, "depth {} past the limit", depth);
                    }
                }
            }

            if grouped && !order.entry_ids.is_empty() {
                assert!(matches!(order.rows.first(), Some(Row::Group { .. })));
            }
        }
    }
}
