//! Group resolution for the table, tree and grid templates (`view.md` §6.4, D6).
//!
//! The plugin names group members by session id. Resolution keeps the plugin's group
//! order, keeps the displayed sorted order inside each group, ignores unknown ids, and
//! puts every displayed entry that no group names into the trailing `Other` group, so a
//! plugin bug cannot hide an entry.

use std::collections::HashSet;

use crate::action::SessionId;
use crate::template::Group;

/// The most groups a template shows before the rest join `Other`.
pub const MAX_GROUPS: usize = 200;

/// The key one entry contributes to a host-built grouping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupKey {
    /// A text key, ordered naturally.
    Text(String),
    /// A finite number key.
    Number(crate::rules::Num),
    /// A boolean key.
    Bool(bool),
    /// A time key in epoch milliseconds.
    Time(i64),
}

/// Builds ascending groups from the displayed ids.
///
/// `key_of` returns each entry's key and title; `None` leaves the entry for the
/// trailing `Other` group. Later keys beyond [`MAX_GROUPS`] also join `Other`.
pub fn bucket(
    displayed: &[SessionId],
    mut key_of: impl FnMut(&SessionId) -> Option<(GroupKey, String)>,
) -> (Vec<ResolvedGroup>, bool) {
    let mut buckets: Vec<(GroupKey, String, Vec<SessionId>)> = Vec::new();
    let mut other = Vec::new();
    for id in displayed {
        match key_of(id) {
            Some((key, title)) => {
                if let Some(bucket) = buckets.iter_mut().find(|bucket| bucket.0 == key) {
                    bucket.2.push(id.clone());
                } else {
                    buckets.push((key, title, vec![id.clone()]));
                }
            }
            None => other.push(id.clone()),
        }
    }
    buckets.sort_by(|left, right| compare_keys(&left.0, &right.0).then(left.1.cmp(&right.1)));
    let mut cut = false;
    if buckets.len() > MAX_GROUPS {
        cut = true;
        let extra = buckets.split_off(MAX_GROUPS);
        for (_, _, ids) in extra {
            other.extend(ids);
        }
    }
    let mut resolved: Vec<ResolvedGroup> = buckets
        .into_iter()
        .map(|(_, title, ids)| ResolvedGroup { title, ids })
        .collect();
    if !other.is_empty() {
        resolved.push(ResolvedGroup {
            title: "Other".to_owned(),
            ids: other,
        });
    }
    (resolved, cut)
}

fn compare_keys(left: &GroupKey, right: &GroupKey) -> std::cmp::Ordering {
    match (left, right) {
        (GroupKey::Text(left), GroupKey::Text(right)) => crate::natural::cmp(left, right),
        (GroupKey::Number(left), GroupKey::Number(right)) => left.get().total_cmp(&right.get()),
        (GroupKey::Bool(left), GroupKey::Bool(right)) => left.cmp(right),
        (GroupKey::Time(left), GroupKey::Time(right)) => left.cmp(right),
        _ => std::cmp::Ordering::Equal,
    }
}

/// One group the template shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedGroup {
    /// The group's heading.
    pub title: String,
    /// Its entries, in Display_Order.
    pub ids: Vec<SessionId>,
}

/// Resolves a template's groups against the displayed ids, already sorted.
///
/// Returns the groups to draw, each non-empty and with a trailing `Other` group for
/// unnamed ids, and each id that appeared in more than one place (for one Render_Note
/// per id). An id that names no displayed entry is ignored.
pub fn resolve(displayed: &[SessionId], groups: &[Group]) -> (Vec<ResolvedGroup>, Vec<SessionId>) {
    let mut displayed_seen = HashSet::new();
    let order: Vec<&SessionId> = displayed
        .iter()
        .filter(|id| displayed_seen.insert((*id).clone()))
        .collect();

    let mut placed = HashSet::new();
    let mut duplicate_ids = Vec::new();
    let mut duplicate_seen = HashSet::new();
    let mut resolved = Vec::new();

    for group in groups {
        let mut members = HashSet::new();
        let mut duplicate_members = HashSet::new();
        for id in &group.ids {
            if !members.insert(id) {
                duplicate_members.insert(id);
            }
        }

        let mut ids = Vec::new();
        for id in &order {
            if !members.contains(id) {
                continue;
            }

            if placed.insert((*id).clone()) {
                ids.push((*id).clone());
            } else if duplicate_seen.insert((*id).clone()) {
                duplicate_ids.push((*id).clone());
            }

            if duplicate_members.contains(id) && duplicate_seen.insert((*id).clone()) {
                duplicate_ids.push((*id).clone());
            }
        }

        if !ids.is_empty() {
            resolved.push(ResolvedGroup {
                title: group.title.clone(),
                ids,
            });
        }
    }

    let other: Vec<SessionId> = order
        .into_iter()
        .filter(|id| !placed.contains(*id))
        .cloned()
        .collect();

    if !other.is_empty() {
        resolved.push(ResolvedGroup {
            title: String::from("Other"),
            ids: other,
        });
    }

    (resolved, duplicate_ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    fn id(name: &str) -> SessionId {
        SessionId::new(name)
    }

    fn group(title: &str, ids: &[&str]) -> Group {
        Group {
            id: title.to_owned(),
            title: title.to_owned(),
            ids: ids.iter().map(|name| id(name)).collect(),
        }
    }

    #[test]
    fn keeps_group_order_and_sorted_members() {
        let displayed = vec![id("a"), id("b"), id("c"), id("d")];
        let groups = vec![group("second", &["d", "a"]), group("first", &["c", "b"])];

        let (resolved, duplicates) = resolve(&displayed, &groups);

        assert_eq!(
            resolved,
            vec![
                ResolvedGroup {
                    title: "second".to_owned(),
                    ids: vec![id("a"), id("d")],
                },
                ResolvedGroup {
                    title: "first".to_owned(),
                    ids: vec![id("b"), id("c")],
                },
            ]
        );
        assert!(duplicates.is_empty());
    }

    #[test]
    fn ignores_unknown_ids_and_reports_one_duplicate_per_id() {
        let displayed = vec![id("a"), id("b"), id("c")];
        let groups = vec![
            group("one", &["a", "a", "unknown"]),
            group("two", &["a", "b"]),
            group("three", &["b", "c"]),
        ];

        let (resolved, duplicates) = resolve(&displayed, &groups);

        assert_eq!(resolved[0].ids, vec![id("a")]);
        assert_eq!(resolved[1].ids, vec![id("b")]);
        assert_eq!(resolved[2].ids, vec![id("c")]);
        assert_eq!(duplicates, vec![id("a"), id("b")]);
    }

    #[test]
    fn puts_unnamed_entries_in_other_and_omits_empty_groups() {
        let displayed = vec![id("a"), id("b"), id("c"), id("d")];
        let groups = vec![group("named", &["b"]), group("empty", &[])];

        let (resolved, _) = resolve(&displayed, &groups);

        assert_eq!(
            resolved,
            vec![
                ResolvedGroup {
                    title: "named".to_owned(),
                    ids: vec![id("b")],
                },
                ResolvedGroup {
                    title: "Other".to_owned(),
                    ids: vec![id("a"), id("c"), id("d")],
                },
            ]
        );
    }

    #[test]
    fn an_empty_group_list_puts_everything_in_other() {
        let displayed = vec![id("a"), id("b")];
        let (resolved, duplicates) = resolve(&displayed, &[]);

        assert_eq!(
            resolved,
            vec![ResolvedGroup {
                title: "Other".to_owned(),
                ids: displayed,
            }]
        );
        assert!(duplicates.is_empty());
    }

    // Feature: view-templates, Property 12: Groups place every entry exactly once
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn every_displayed_entry_appears_exactly_once(
            mut displayed in proptest::collection::vec(0u8..8, 0..8),
            groups in proptest::collection::vec(
                proptest::collection::vec(0u8..10, 0..6)
                    .prop_map(|ids| ids.into_iter().map(|id| id.to_string()).collect::<Vec<_>>()),
                0..5,
            ).prop_map(|ids| ids
                  .into_iter()
                  .enumerate()
                  .map(|(index, ids)| Group {
                      id: format!("g{index}"),
                      title: format!("g{index}"),
                      ids: ids.into_iter().map(SessionId::new).collect(),
                  })
                  .collect::<Vec<_>>()),
        ) {
            displayed.sort_unstable();
            displayed.dedup();
            let displayed: Vec<SessionId> = displayed
                .into_iter()
                .map(|id| SessionId::new(id.to_string()))
                .collect();

            let (resolved, duplicates) = resolve(&displayed, &groups);

            let mut placed = Vec::new();
            for group in &resolved {
                prop_assert!(!group.ids.is_empty());
                placed.extend(group.ids.iter().cloned());
            }
            placed.sort();
            placed.dedup();

            let mut expected = displayed.clone();
            expected.sort();
            expected.dedup();
            prop_assert_eq!(placed, expected);

            for group in &resolved {
                let mut positions = Vec::new();
                for id in &group.ids {
                    positions.push(
                        displayed
                            .iter()
                            .position(|candidate| candidate == id)
                            .expect("resolved ids are displayed"),
                    );
                }
                prop_assert!(
                    positions.windows(2).all(|window| window[0] < window[1]),
                    "group members keep Display_Order"
                );
            }

            let named: HashSet<SessionId> =
                groups.iter().flat_map(|group| group.ids.iter().cloned()).collect();
            let expected_other: Vec<SessionId> = displayed
                .iter()
                .filter(|id| !named.contains(*id))
                .cloned()
                .collect();
            match resolved.last() {
                Some(group) if group.title == "Other" => {
                    prop_assert_eq!(&group.ids, &expected_other);
                }
                _ => prop_assert!(expected_other.is_empty()),
            }

            let duplicate_ids: HashSet<SessionId> = duplicates.iter().cloned().collect();
            prop_assert_eq!(duplicate_ids.len(), duplicates.len());
            for id in &duplicates {
                prop_assert!(displayed.contains(id));
                let occurrences = groups
                    .iter()
                    .flat_map(|group| group.ids.iter())
                    .filter(|candidate| *candidate == id)
                    .count();
                prop_assert!(occurrences > 1);
            }
            for id in &displayed {
                let occurrences = groups
                    .iter()
                    .flat_map(|group| group.ids.iter())
                    .filter(|candidate| *candidate == id)
                    .count();
                prop_assert_eq!(occurrences > 1, duplicate_ids.contains(id));
            }
        }

        // Feature: plugin-mode, Property 16: Grouping places every entry in exactly one group, within the cap
        #[test]
        fn host_groups_place_every_entry_once(
            keys in prop::collection::vec(prop::option::of(0u32..300), 0..300),
        ) {
            let displayed: Vec<SessionId> = (0..keys.len())
                .map(|index| SessionId::new(format!("entry-{index}")))
                .collect();
            let (groups, cut) = bucket(&displayed, |id| {
                let index: usize = id.as_str().trim_start_matches("entry-").parse().ok()?;
                let key = keys.get(index).copied().flatten()?;
                Some((GroupKey::Number(crate::rules::Num::new(f64::from(key))?), key.to_string()))
            });
            prop_assert!(groups.len() <= MAX_GROUPS + 1);
            prop_assert_eq!(cut, keys.iter().flatten().count() > 0 && groups.len() == MAX_GROUPS + 1 && keys.iter().flatten().map(|key| *key).collect::<std::collections::BTreeSet<_>>().len() > MAX_GROUPS);
            let mut seen = std::collections::HashSet::new();
            for group in &groups {
                for id in &group.ids {
                    prop_assert!(seen.insert(id.clone()), "an id appears twice");
                }
            }
            for id in &displayed {
                let index: usize = id.as_str().trim_start_matches("entry-").parse().expect("index");
                if keys.get(index).copied().flatten().is_some() {
                    prop_assert!(seen.contains(id), "a keyed entry is missing");
                }
            }
        }
    }
}
