//! The Visible_Entries the Entry_Store receives (Requirement 9.6).
//!
//! The Shell_Entry_List keeps every live entry, hidden ones included; the
//! store gets only the entries that pass the hidden rule and the name filter,
//! which are exactly the rules the Plugin_Host applies to the plugin's
//! `data.entries` (`view.md` §6.1, decision R1).

use std::collections::HashMap;

use engine_core::Entry;
use plugin_host::{Filters, LocationEntries, SessionId as HostSessionId};
use view_host::template::StoreEntry;
use view_model::action::SessionId;
use view_model::filter::name_matches;
use view_model::value::{FieldSet, FieldValue};

use crate::state::{AppState, FieldValues};

/// The display names of the entries the scraped `file` values name.
///
/// A found file can sit outside the Location listing, so the name comes from
/// the runtime's id records, not from the Entry_Store.
#[must_use]
pub fn resolve_file_names(state: &AppState) -> HashMap<SessionId, String> {
    let Some(runtime) = state.plugin.as_ref() else {
        return HashMap::new();
    };
    let mut names = HashMap::new();
    for fields in state.fields.values() {
        for value in fields.values() {
            let FieldValue::File(id) = value else {
                continue;
            };
            let host: HostSessionId = id.clone().into();
            if let Some(resolved) = runtime.resolve_id(&host) {
                names.insert(id.clone(), resolved.name);
            }
        }
    }
    names
}

/// The Visible subset of the Shell_Entry_List.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Visible {
    /// The visible location entries, in model order.
    pub location: Vec<StoreEntry>,
    /// Each expanded folder's visible children, in page order.
    pub children: Vec<(SessionId, Vec<StoreEntry>)>,
    /// How many location entries are visible (Requirement 9.5).
    pub item_count: u64,
    /// The status bar's breakdown of the visible location entries.
    pub summary: view_host::frame::state::ListingSummary,
}

/// Applies the hidden rule and the name filter to every group.
///
/// The conversion is the only place a `plugin_host::SessionId` becomes a
/// `view_model::action::SessionId`, and the only place scraped values of
/// [`FieldValues`] reach a `StoreEntry` (Requirement 21.1).
#[must_use]
pub fn visible(
    entries: &LocationEntries,
    filters: &Filters,
    fields: &FieldValues,
    counts: &crate::child_count::ChildCounts,
    sizes: &crate::folder_size::FolderSizes,
    file_names: &HashMap<SessionId, String>,
) -> Visible {
    let location: Vec<StoreEntry> = entries
        .location
        .iter()
        .filter(|(_, entry)| passes(entry, filters))
        .map(|(id, entry)| store_entry(id, entry, fields, counts, sizes, file_names))
        .collect();

    let children = entries
        .children
        .iter()
        .map(|(folder, group)| {
            let visible: Vec<StoreEntry> = group
                .iter()
                .filter(|(_, entry)| passes(entry, filters))
                .map(|(id, entry)| store_entry(id, entry, fields, counts, sizes, file_names))
                .collect();
            (SessionId::from(folder.clone()), visible)
        })
        .collect();

    let mut summary = view_host::frame::state::ListingSummary {
        item_count: location.len() as u64,
        total: entries.location.len() as u64,
        ..Default::default()
    };
    for (_, entry) in &entries.location {
        if entry.hidden && !filters.show_hidden {
            summary.hidden += 1;
        }
    }
    Visible {
        item_count: location.len() as u64,
        summary,
        location,
        children,
    }
}

/// Whether one entry is visible under `filters` (Requirements 9.2, 9.3).
#[must_use]
pub fn passes(entry: &Entry, filters: &Filters) -> bool {
    if entry.hidden && !filters.show_hidden {
        return false;
    }
    name_matches(&entry.display_name, &filters.name)
}

/// Converts one engine entry into the plain value a template reads.
fn store_entry(
    id: &HostSessionId,
    entry: &Entry,
    fields: &FieldValues,
    counts: &crate::child_count::ChildCounts,
    sizes: &crate::folder_size::FolderSizes,
    file_names: &HashMap<SessionId, String>,
) -> StoreEntry {
    let entry_fields = fields.get(id).cloned().unwrap_or_else(FieldSet::new);
    let resolved = entry_fields
        .values()
        .filter_map(|value| match value {
            FieldValue::File(file) => file_names
                .get(file)
                .map(|name| (file.clone(), name.clone())),
            _ => None,
        })
        .collect();
    StoreEntry {
        id: SessionId::from(id.clone()),
        name: entry.display_name.clone(),
        kind: entry.kind,
        ext: extension(&entry.display_name),
        size: entry.size,
        modified: entry.modified_at.map(engine_core::Timestamp::as_millis),
        created: entry.created_at.map(engine_core::Timestamp::as_millis),
        accessed: entry.accessed_at.map(engine_core::Timestamp::as_millis),
        mode: entry.details.mode_symbolic(),
        owner: entry.details.owner.clone(),
        group: entry.details.group.clone(),
        attributes: attributes_text(entry),
        fields: entry_fields,
        child_count: counts.get(id, entry.modified_at.map(engine_core::Timestamp::as_millis)),
        folder_size: sizes.get(id, entry.modified_at.map(engine_core::Timestamp::as_millis)),
        file_names: resolved,
        icon: None,
    }
}

/// The Windows attributes as `RHSA` with `-` for each one that is off, or
/// `None` on a platform that has no system or archive attribute.
fn attributes_text(entry: &Entry) -> Option<String> {
    let (system, archive) = (entry.details.system?, entry.details.archive?);
    let letter = |on: bool, character: char| if on { character } else { '-' };
    Some(
        [
            letter(entry.readonly, 'R'),
            letter(entry.hidden, 'H'),
            letter(system, 'S'),
            letter(archive, 'A'),
        ]
        .into_iter()
        .collect(),
    )
}

/// The lowercased last extension of `name`, or an empty string.
fn extension(name: &str) -> String {
    std::path::Path::new(name)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .map(str::to_lowercase)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::{EntryId, EntryKind, ProviderId, VfsPath};
    use plugin_host::SessionId as HostId;
    use proptest::prelude::*;

    fn entry(index: usize, name: &str, hidden: bool, kind: EntryKind) -> (HostId, Entry) {
        let path = std::env::temp_dir().join(name);
        let path = VfsPath::new(ProviderId::new("test"), path).expect("absolute");
        let entry = Entry {
            id: EntryId::new(format!("entry-{index}")),
            path,
            display_name: name.to_owned(),
            kind,
            size: Some(index as u64),
            modified_at: None,
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden,
            symlink_target: None,
            details: Default::default(),
        };
        (HostId::new(format!("id-{index}")), entry)
    }

    /// One generated entry: a name, the hidden flag and a kind.
    fn any_entry() -> impl Strategy<Value = (String, bool, bool)> {
        ("[a-zA-Z0-9_.-]{1,8}", any::<bool>(), any::<bool>())
            .prop_map(|(name, hidden, directory)| (name, hidden, directory))
    }

    fn build(entries: &[(String, bool, bool)]) -> LocationEntries {
        LocationEntries {
            location: entries
                .iter()
                .enumerate()
                .map(|(index, (name, hidden, directory))| {
                    let kind = if *directory {
                        EntryKind::Directory
                    } else {
                        EntryKind::File
                    };
                    entry(index, name, *hidden, kind)
                })
                .collect(),
            children: Vec::new(),
        }
    }

    // Feature: app-shell, Property 5: Visible set from hidden flag and filter
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn visible_entries_are_exactly_the_rule_holders(
            entries in prop::collection::vec(any_entry(), 0..12),
            show_hidden in any::<bool>(),
            query in "[a-zA-Z0-9_.]{0,4}",
        ) {
            let shell = build(&entries);
            let filters = Filters {
                show_hidden,
                name: query.clone(),
            };
            let computed = visible(
                &shell,
                &filters,
                &FieldValues::default(),
                &crate::child_count::ChildCounts::default(),
                &crate::folder_size::FolderSizes::default(),
                &HashMap::new(),
            );

            let expected: Vec<SessionId> = entries
                .iter()
                .enumerate()
                .filter(|(_, (name, hidden, _))| {
                    (show_hidden || !hidden) && name_matches(name, &query)
                })
                .map(|(index, _)| SessionId::new(format!("id-{index}")))
                .collect();

            let actual: Vec<SessionId> = computed
                .location
                .iter()
                .map(|entry| entry.id.clone())
                .collect();

            prop_assert_eq!(actual, expected);
            prop_assert_eq!(computed.item_count, computed.location.len() as u64);
            prop_assert_eq!(
                computed.clone(),
                super::visible(
                    &shell,
                    &filters,
                    &FieldValues::default(),
                    &crate::child_count::ChildCounts::default(),
                    &crate::folder_size::FolderSizes::default(),
                    &HashMap::new(),
                )
            );
        }
    }
}
