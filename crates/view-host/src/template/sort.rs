//! The entry comparator and sort for the templates (`view.md` §6.1, D11).

use std::cmp::Ordering;
use std::collections::HashMap;

use engine_core::dto::EntryKind;
use view_model::action::SessionId;
use view_model::field::FieldRef;
use view_model::natural;
use view_model::template::{SortDir, SortSpec};
use view_model::value::FieldValue;

use crate::template::kind::KindLabel;
use crate::template::store::StoreEntry;

/// One sort specification and the folder-first setting.
#[derive(Debug, Clone, Copy)]
pub struct SortKey<'a> {
    /// The active sort.
    pub spec: &'a SortSpec,
    /// Whether directories sort before other entries.
    pub folders_first: bool,
    /// Whether the size column shows folder item counts.
    pub size_as_count: bool,
}

/// Sorts entries into ascending Display_Order within one level.
pub fn sort(entries: &[StoreEntry], key: SortKey<'_>) -> Vec<SessionId> {
    let mut entries: Vec<&StoreEntry> = entries.iter().collect();
    entries.sort_unstable_by(|left, right| compare(left, right, key));
    entries.into_iter().map(|entry| entry.id.clone()).collect()
}

/// Sorts by a computed column: `(rule index, from value)` (Requirement 21.5).
pub fn sort_computed(
    entries: &[StoreEntry],
    key: SortKey<'_>,
    from: &FieldRef,
    rule_indices: &HashMap<SessionId, usize>,
) -> Vec<SessionId> {
    let mut entries: Vec<&StoreEntry> = entries.iter().collect();
    entries.sort_unstable_by(|left, right| {
        let left_partition = partition_for(left, from, key.folders_first, false);
        let right_partition = partition_for(right, from, key.folders_first, false);
        if left_partition != right_partition {
            return left_partition.cmp(&right_partition);
        }
        let left_index = rule_indices.get(&left.id).copied().unwrap_or(usize::MAX);
        let right_index = rule_indices.get(&right.id).copied().unwrap_or(usize::MAX);
        let order = left_index
            .cmp(&right_index)
            .then_with(|| value_cmp(left, right, from, false))
            .then_with(|| natural::cmp(&left.name, &right.name))
            .then_with(|| left.name.as_bytes().cmp(right.name.as_bytes()))
            .then_with(|| left.id.cmp(&right.id));
        if key.spec.dir == SortDir::Asc {
            order
        } else {
            order.reverse()
        }
    });
    entries.into_iter().map(|entry| entry.id.clone()).collect()
}

/// The total order on two entries for one sort specification.
pub fn compare(left: &StoreEntry, right: &StoreEntry, key: SortKey<'_>) -> Ordering {
    let left_partition = partition(left, key);
    let right_partition = partition(right, key);
    if left_partition != right_partition {
        return left_partition.cmp(&right_partition);
    }

    let order = value_cmp(left, right, &key.spec.by, key.size_as_count)
        .then_with(|| natural::cmp(&left.name, &right.name))
        .then_with(|| left.name.as_bytes().cmp(right.name.as_bytes()))
        .then_with(|| left.id.cmp(&right.id));

    if key.spec.dir == SortDir::Asc {
        order
    } else {
        order.reverse()
    }
}

fn partition(entry: &StoreEntry, key: SortKey<'_>) -> u8 {
    partition_for(entry, &key.spec.by, key.folders_first, key.size_as_count)
}

fn partition_for(
    entry: &StoreEntry,
    field: &FieldRef,
    folders_first: bool,
    size_as_count: bool,
) -> u8 {
    if size_as_count && matches!(field, FieldRef::Size) {
        return if entry.kind == EntryKind::Directory {
            0
        } else {
            1
        };
    }
    let has_value = has_value(entry, field);
    if folders_first {
        match (entry.kind == EntryKind::Directory, has_value) {
            (true, true) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (false, false) => 3,
        }
    } else if has_value {
        0
    } else {
        1
    }
}

fn has_value(entry: &StoreEntry, field: &FieldRef) -> bool {
    match field {
        FieldRef::Name | FieldRef::Kind | FieldRef::Ext => true,
        FieldRef::Size => entry.size.is_some(),
        FieldRef::Modified => entry.modified.is_some(),
        FieldRef::Created => entry.created.is_some(),
        FieldRef::Accessed => entry.accessed.is_some(),
        FieldRef::Mode => entry.mode.is_some(),
        FieldRef::Owner => entry.owner.is_some(),
        FieldRef::Group => entry.group.is_some(),
        FieldRef::Attributes => entry.attributes.is_some(),
        FieldRef::ChildCount => entry.child_count.is_some(),
        FieldRef::Computed(_) => false,
        FieldRef::Scraped(name) => entry.fields.contains_key(name),
    }
}

fn value_cmp(
    left: &StoreEntry,
    right: &StoreEntry,
    field: &FieldRef,
    size_as_count: bool,
) -> Ordering {
    match field {
        FieldRef::Name => natural::cmp(&left.name, &right.name),
        FieldRef::Size if size_as_count => match (left.kind, right.kind) {
            (EntryKind::Directory, EntryKind::Directory) => left
                .child_count
                .map(|count| count.n)
                .cmp(&right.child_count.map(|count| count.n)),
            (EntryKind::Directory, _) => Ordering::Less,
            (_, EntryKind::Directory) => Ordering::Greater,
            _ => left.size.cmp(&right.size),
        },
        FieldRef::Size => left.size.cmp(&right.size),
        FieldRef::Modified => left.modified.cmp(&right.modified),
        FieldRef::Created => left.created.cmp(&right.created),
        FieldRef::Accessed => left.accessed.cmp(&right.accessed),
        FieldRef::Mode => left.mode.cmp(&right.mode),
        FieldRef::Owner => natural::cmp(
            left.owner.as_deref().unwrap_or_default(),
            right.owner.as_deref().unwrap_or_default(),
        ),
        FieldRef::Group => natural::cmp(
            left.group.as_deref().unwrap_or_default(),
            right.group.as_deref().unwrap_or_default(),
        ),
        FieldRef::Attributes => left.attributes.cmp(&right.attributes),
        FieldRef::Kind => {
            natural::cmp_chars(KindLabel::of(left).chars(), KindLabel::of(right).chars())
        }
        FieldRef::Ext => natural::cmp(&left.ext, &right.ext),
        FieldRef::ChildCount => match (left.child_count, right.child_count) {
            (Some(left), Some(right)) => left.n.cmp(&right.n).then(left.cut.cmp(&right.cut)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        },
        FieldRef::Computed(_) => Ordering::Equal,
        FieldRef::Scraped(name) => match (left.fields.get(name), right.fields.get(name)) {
            (Some(left), Some(right)) => field_value_cmp(left, right),
            _ => Ordering::Equal,
        },
    }
}

fn field_value_cmp(left: &FieldValue, right: &FieldValue) -> Ordering {
    let left_rank = field_value_rank(left);
    let right_rank = field_value_rank(right);
    if left_rank != right_rank {
        return left_rank.cmp(&right_rank);
    }

    match (left, right) {
        (FieldValue::Text(left), FieldValue::Text(right)) => natural::cmp(left, right),
        (FieldValue::Number(left), FieldValue::Number(right)) => left.total_cmp(right),
        (FieldValue::Bool(left), FieldValue::Bool(right)) => left.cmp(right),
        (FieldValue::Time(left), FieldValue::Time(right)) => left.cmp(right),
        (FieldValue::List(left), FieldValue::List(right)) => {
            for (left, right) in left.iter().zip(right.iter()) {
                let order = natural::cmp(left, right);
                if order != Ordering::Equal {
                    return order;
                }
            }
            left.len().cmp(&right.len())
        }
        (FieldValue::File(left), FieldValue::File(right)) => {
            natural::cmp(left.as_str(), right.as_str())
        }
        _ => Ordering::Equal,
    }
}

fn field_value_rank(value: &FieldValue) -> u8 {
    match value {
        FieldValue::Text(_) => 0,
        FieldValue::Number(_) => 1,
        FieldValue::Bool(_) => 2,
        FieldValue::Time(_) => 3,
        FieldValue::List(_) => 4,
        FieldValue::File(_) => 5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::{BTreeMap, HashMap};
    use view_model::field::FieldName;
    use view_model::value::FieldSet;

    fn spec(by: FieldRef, dir: SortDir) -> SortSpec {
        SortSpec { by, dir }
    }

    fn file(id: &str, name: &str) -> StoreEntry {
        StoreEntry {
            id: SessionId::new(id),
            name: name.to_owned(),
            kind: EntryKind::File,
            ext: String::new(),
            size: None,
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
            file_names: HashMap::new(),
            icon: None,
        }
    }

    fn dir(id: &str, name: &str) -> StoreEntry {
        StoreEntry {
            kind: EntryKind::Directory,
            ..file(id, name)
        }
    }

    #[test]
    fn folders_first_and_missing_values_last() {
        let mut missing = file("e3", "z");
        let mut sized = file("e2", "b");
        sized.size = Some(10);
        missing.size = None;
        let directory = dir("e1", "a");
        let entries = vec![missing, sized, directory];
        let key = SortKey {
            spec: &spec(FieldRef::Size, SortDir::Asc),
            folders_first: true,
            size_as_count: false,
        };

        let order = sort(&entries, key);
        assert_eq!(
            order,
            vec![
                SessionId::new("e1"),
                SessionId::new("e2"),
                SessionId::new("e3")
            ]
        );

        let key = SortKey {
            spec: &spec(FieldRef::Size, SortDir::Desc),
            folders_first: true,
            size_as_count: false,
        };
        let order = sort(&entries, key);
        assert_eq!(
            order,
            vec![
                SessionId::new("e1"),
                SessionId::new("e2"),
                SessionId::new("e3")
            ]
        );
    }

    #[test]
    fn kind_labels_and_lists_compare_by_their_rules() {
        let mut pdf = file("e1", "a");
        pdf.ext = "pdf".to_owned();
        let mut zip = file("e2", "b");
        zip.ext = "zip".to_owned();
        let key = SortKey {
            spec: &spec(FieldRef::Ext, SortDir::Asc),
            folders_first: false,
            size_as_count: false,
        };
        assert_eq!(
            sort(&[zip.clone(), pdf.clone()], key),
            vec![SessionId::new("e1"), SessionId::new("e2")]
        );

        let field = FieldName::new("tags").expect("valid field");
        let mut a = file("e1", "a");
        a.fields
            .insert(field.clone(), FieldValue::List(vec!["a".to_owned()]));
        let mut b = file("e2", "b");
        b.fields.insert(
            field.clone(),
            FieldValue::List(vec!["a".to_owned(), "b".to_owned()]),
        );
        let key = SortKey {
            spec: &spec(FieldRef::Scraped(field), SortDir::Asc),
            folders_first: false,
            size_as_count: false,
        };
        assert_eq!(
            sort(&[b, a], key),
            vec![SessionId::new("e1"), SessionId::new("e2")]
        );
    }

    #[test]
    fn descending_reverses_each_partition_examples() {
        let mut entries = vec![
            dir("d1", "dir"),
            file("f2", "b"),
            file("f1", "a"),
            file("f3", "c"),
        ];
        entries[1].size = Some(2);
        entries[2].size = Some(1);
        entries[3].size = None;
        let asc = SortKey {
            spec: &spec(FieldRef::Size, SortDir::Asc),
            folders_first: true,
            size_as_count: false,
        };
        let desc = SortKey {
            spec: &spec(FieldRef::Size, SortDir::Desc),
            folders_first: true,
            size_as_count: false,
        };

        let ascending = sort(&entries, asc);
        let descending = sort(&entries, desc);
        assert_eq!(
            descending,
            vec![
                SessionId::new("d1"),
                SessionId::new("f2"),
                SessionId::new("f1"),
                SessionId::new("f3"),
            ]
        );
        assert_eq!(
            ascending,
            vec![
                SessionId::new("d1"),
                SessionId::new("f1"),
                SessionId::new("f2"),
                SessionId::new("f3"),
            ]
        );
    }

    fn field_ref_strategy() -> impl Strategy<Value = FieldRef> {
        prop_oneof![
            Just(FieldRef::Name),
            Just(FieldRef::Size),
            Just(FieldRef::Modified),
            Just(FieldRef::Created),
            Just(FieldRef::Kind),
            Just(FieldRef::Ext),
            Just(FieldRef::Scraped(FieldName::new("f").expect("valid field"))),
        ]
    }

    fn field_value_strategy() -> impl Strategy<Value = FieldValue> {
        prop_oneof![
            "[a-zA-Z0-9 ._-]{0,12}".prop_map(FieldValue::Text),
            any::<f64>().prop_map(FieldValue::Number),
            any::<bool>().prop_map(FieldValue::Bool),
            any::<i64>().prop_map(FieldValue::Time),
            proptest::collection::vec("[a-zA-Z0-9]{0,8}", 0..4).prop_map(FieldValue::List),
        ]
    }

    fn entry_strategy() -> impl Strategy<Value = StoreEntry> {
        (
            0u8..30,
            "[a-zA-Z0-9 ._-]{0,16}",
            prop_oneof![
                Just(EntryKind::File),
                Just(EntryKind::Directory),
                Just(EntryKind::Symlink),
                Just(EntryKind::Other),
            ],
            "[a-z]{0,4}",
            proptest::option::of(any::<u64>()),
            proptest::option::of(any::<i64>()),
            proptest::option::of(any::<i64>()),
            proptest::option::of(field_value_strategy()),
        )
            .prop_map(|(id, name, kind, ext, size, modified, created, field)| {
                let mut fields = BTreeMap::new();
                if let Some(value) = field {
                    fields.insert(FieldName::new("f").expect("valid field"), value);
                }
                StoreEntry {
                    id: SessionId::new(id.to_string()),
                    name,
                    kind,
                    ext,
                    size,
                    modified,
                    created,
                    accessed: None,
                    mode: None,
                    owner: None,
                    group: None,
                    attributes: None,
                    fields,
                    child_count: None,
                    folder_size: None,
                    file_names: HashMap::new(),
                    icon: None,
                }
            })
    }

    // Feature: view-templates, Property 1: Entry order is a total order
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn entry_order_is_a_total_order(
            entries in proptest::collection::vec(entry_strategy(), 0..8),
            by in field_ref_strategy(),
            dir in prop_oneof![Just(SortDir::Asc), Just(SortDir::Desc)],
            folders_first in any::<bool>(),
        ) {
            let key = SortKey {
                spec: &spec(by, dir),
                folders_first,
                size_as_count: false,
            };
            for left in &entries {
                for right in &entries {
                    let forward = compare(left, right, key);
                    let backward = compare(right, left, key);
                    prop_assert_eq!(forward.reverse(), backward);
                    if forward == Ordering::Equal {
                        prop_assert_eq!(&left.id, &right.id);
                    }
                }
            }
            for left in &entries {
                for middle in &entries {
                    for right in &entries {
                        if compare(left, middle, key) != Ordering::Greater
                            && compare(middle, right, key) != Ordering::Greater
                        {
                            prop_assert_ne!(compare(left, right, key), Ordering::Greater);
                        }
                    }
                }
            }
        }
    }

    // Feature: view-templates, Property 2: Sorting does not depend on input order
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn sorting_is_independent_of_input_order(
            entries in proptest::collection::vec(entry_strategy(), 0..8),
            keys in proptest::collection::vec(any::<u64>(), 0..8),
            by in field_ref_strategy(),
            dir in prop_oneof![Just(SortDir::Asc), Just(SortDir::Desc)],
            folders_first in any::<bool>(),
        ) {
            prop_assume!(entries.len() == keys.len());
            let key = SortKey {
                spec: &spec(by, dir),
                folders_first,
                size_as_count: false,
            };
            let mut permuted: Vec<(u64, StoreEntry)> = keys.into_iter().zip(entries.iter().cloned()).collect();
            permuted.sort_unstable_by_key(|(key, _)| *key);
            let permuted: Vec<StoreEntry> = permuted.into_iter().map(|(_, entry)| entry).collect();

            prop_assert_eq!(sort(&entries, key), sort(&permuted, key));
        }
    }

    // Feature: view-templates, Property 4: Partitions keep their place and descending reverses each one
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn descending_reverses_each_partition(
            entries in proptest::collection::vec(entry_strategy(), 0..8),
            by in field_ref_strategy(),
            folders_first in any::<bool>(),
        ) {
            prop_assume!(
                entries
                    .iter()
                    .map(|entry| entry.id.clone())
                    .collect::<std::collections::HashSet<_>>()
                    .len()
                    == entries.len()
            );
            let asc = SortKey {
                spec: &spec(by.clone(), SortDir::Asc),
                folders_first,
                size_as_count: false,
            };
            let desc = SortKey {
                spec: &spec(by, SortDir::Desc),
                folders_first,
                size_as_count: false,
            };
            let ascending = sort(&entries, asc);
            let descending = sort(&entries, desc);

            let by_id = |id: &SessionId| entries.iter().find(|entry| &entry.id == id).expect("sort returns input ids");
            let mut expected = Vec::new();
            let mut start = 0;
            while start < ascending.len() {
                let rank = partition(by_id(&ascending[start]), asc);
                let mut end = start;
                while end < ascending.len() && partition(by_id(&ascending[end]), asc) == rank {
                    end += 1;
                }
                expected.extend(ascending[start..end].iter().rev().cloned());
                start = end;
            }
            prop_assert_eq!(descending, expected);
        }
    }
}
