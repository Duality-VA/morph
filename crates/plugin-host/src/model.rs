//! The ordered entry model and the hidden/name filters.
//!
//! Why this file exists: every view must see the same order and the same filters, and requirement 9 needs the apply rule in one testable place.

use std::collections::{BTreeMap, HashMap};

use engine_core::{ChangeEvent, Entry, EntryId, EntryKind};

use crate::session::{IdTable, SessionId};

/// The hidden toggle and the name filter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filters {
    /// Include entries the engine marks hidden.
    pub show_hidden: bool,
    /// Case-insensitive substring of the display name; empty matches all.
    pub name: String,
}

impl Filters {
    /// A [`FilterMatcher`] that keeps the query unchanged for `name_matches`.
    pub(crate) fn matcher(&self) -> FilterMatcher {
        FilterMatcher {
            show_hidden: self.show_hidden,
            query: self.name.clone(),
        }
    }
}

/// [`Filters`] with the name query kept as the Caller sent it.
#[derive(Clone, Debug)]
pub(crate) struct FilterMatcher {
    show_hidden: bool,
    query: String,
}

impl FilterMatcher {
    /// Whether `entry` passes both rules.
    pub(crate) fn matches(&self, entry: &Entry) -> bool {
        if entry.hidden && !self.show_hidden {
            return false;
        }
        view_model::filter::name_matches(&entry.display_name, &self.query)
    }
}

/// Every entry of one Location_Session, hidden entries included.
#[derive(Debug, Default)]
pub(crate) struct EntryModel {
    slots: Vec<Option<(SessionId, Entry)>>,
    index: HashMap<EntryId, usize>,
    by_session: HashMap<SessionId, EntryId>,
    live: usize,
    children: BTreeMap<SessionId, Vec<(SessionId, Entry)>>,
    /// Child Session_Id to its `(dir, position)` in `children`, so lookups do
    /// not scan every expanded folder.
    child_index: HashMap<SessionId, (SessionId, usize)>,
}

impl EntryModel {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Adds or replaces `entry`, keeping an existing slot's position.
    ///
    /// `id` must be the id the Id_Table issued for `entry.id`.
    pub(crate) fn upsert(&mut self, id: SessionId, entry: Entry) {
        if let Some(&slot) = self.index.get(&entry.id) {
            if let Some((old_id, _)) = self.slots[slot].take() {
                self.by_session.remove(&old_id);
            }
            self.by_session.insert(id.clone(), entry.id.clone());
            self.slots[slot] = Some((id, entry));
            return;
        }

        self.index.insert(entry.id.clone(), self.slots.len());
        self.by_session.insert(id.clone(), entry.id.clone());
        self.slots.push(Some((id, entry)));
        self.live += 1;
    }

    /// Removes one entry by engine id, returning its Session_Id.
    pub(crate) fn remove(&mut self, entry: &EntryId) -> Option<SessionId> {
        let slot = self.index.remove(entry)?;
        let removed = self.slots[slot].take()?;
        self.by_session.remove(&removed.0);
        self.live -= 1;
        if self.slots.len() - self.live > self.slots.len() / 2 {
            self.compact();
        }
        Some(removed.0)
    }

    /// Drops every location entry while leaving expanded children alone.
    pub(crate) fn clear(&mut self) {
        self.slots.clear();
        self.index.clear();
        self.by_session.clear();
        self.live = 0;
    }

    /// Applies one watch event using the `engine.md` §4.6 table.
    ///
    /// Returns the Session_Ids that left the model.
    pub(crate) fn apply(&mut self, event: &ChangeEvent, ids: &mut IdTable) -> Vec<SessionId> {
        match event {
            ChangeEvent::Created { entry } | ChangeEvent::Modified { entry } => {
                let id = ids.entry_id(entry, 1);
                self.upsert(id, entry.clone());
                Vec::new()
            }
            ChangeEvent::Removed { id, .. } => self.remove(id).into_iter().collect(),
            ChangeEvent::Renamed {
                old_id, new_entry, ..
            } => {
                let removed = self.remove(old_id).into_iter().collect::<Vec<_>>();
                let id = ids.entry_id(new_entry, 1);
                self.upsert(id, new_entry.clone());
                if new_entry.id == *old_id {
                    Vec::new()
                } else {
                    removed
                }
            }
            ChangeEvent::RescanRequired { .. } => {
                self.clear();
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// The entry behind a Session_Id, if it is still in the model.
    pub(crate) fn entry(&self, id: &SessionId) -> Option<&Entry> {
        let entry = self.by_session.get(id)?;
        let slot = *self.index.get(entry)?;
        self.slots[slot].as_ref().map(|(_, entry)| entry)
    }

    /// The entry behind a Session_Id, from the location or an expanded child.
    pub(crate) fn entry_by_session(&self, id: &SessionId) -> Option<&Entry> {
        self.entry(id).or_else(|| {
            self.child_index
                .get(id)
                .and_then(|(dir, position)| self.children.get(dir)?.get(*position))
                .map(|(_, entry)| entry)
        })
    }

    /// Whether `id` names a location entry or an expanded child.
    pub(crate) fn contains_session(&self, id: &SessionId) -> bool {
        self.by_session.contains_key(id) || self.child_index.contains_key(id)
    }

    /// Visible location entries in model order.
    pub(crate) fn visible(&self, matcher: &FilterMatcher) -> Vec<SessionId> {
        self.slots
            .iter()
            .flatten()
            .filter(|(_, entry)| matcher.matches(entry))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Live entries in model order, hidden entries included.
    #[allow(dead_code)] // Test snapshots iterate the model.
    pub(crate) fn entries(&self) -> impl Iterator<Item = &(SessionId, Entry)> {
        self.slots.iter().flatten()
    }

    /// The number of live location entries.
    #[allow(dead_code)] // Test snapshots report the model size.
    pub(crate) fn len(&self) -> usize {
        self.live
    }

    /// Adds one child page in page order, replacing a re-added entry in place
    /// (the same upsert rule as `upsert`), so a page sent twice never lists a
    /// child twice.
    ///
    /// Children die with their folder: when an id dies — a Removed entry, or
    /// the old id of a Renamed one — everything filed under it is dropped
    /// (`Runtime::apply_event`). A renamed expanded folder stays expanded by
    /// re-listing it from its new path — MOR-25, once on-demand listing exists.
    pub(crate) fn add_children(&mut self, dir: &SessionId, entries: Vec<(SessionId, Entry)>) {
        // Mark the folder expanded even when this page is empty: a folder that
        // contains only hidden entries, or no entries at all, still has an
        // open chevron and must collapse without a warning.
        self.children.entry(dir.clone()).or_default();
        for (id, entry) in entries {
            if let Some((owner, position)) = self.child_index.get(&id) {
                if let Some(slot) = self
                    .children
                    .get_mut(owner)
                    .and_then(|page| page.get_mut(*position))
                {
                    slot.1 = entry;
                }
                continue;
            }
            let position = self.children.get(dir).map_or(0, Vec::len);
            self.children
                .entry(dir.clone())
                .or_default()
                .push((id.clone(), entry));
            self.child_index.insert(id, (dir.clone(), position));
        }
    }

    /// The expanded children of `dir`, in page order.
    pub(crate) fn children(&self, dir: &SessionId) -> Option<&[(SessionId, Entry)]> {
        self.children.get(dir).map(Vec::as_slice)
    }

    /// Every live location entry in model order, hidden entries included.
    pub(crate) fn location_entries(&self) -> impl Iterator<Item = (SessionId, Entry)> + '_ {
        self.slots
            .iter()
            .flatten()
            .map(|(id, entry)| (id.clone(), entry.clone()))
    }

    /// One `(folder, children)` group per expanded folder, children in page order.
    pub(crate) fn child_groups(
        &self,
    ) -> impl Iterator<Item = (SessionId, Vec<(SessionId, Entry)>)> + '_ {
        self.children
            .iter()
            .map(|(dir, entries)| (dir.clone(), entries.clone()))
    }

    /// Every expanded folder, in deterministic order.
    pub(crate) fn expanded(&self) -> impl Iterator<Item = &SessionId> {
        self.children.keys()
    }

    /// Visible children of `dir` in page order.
    pub(crate) fn visible_children(
        &self,
        dir: &SessionId,
        matcher: &FilterMatcher,
    ) -> Vec<SessionId> {
        self.children
            .get(dir)
            .into_iter()
            .flatten()
            .filter(|(_, entry)| matcher.matches(entry))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Removes `dir` and every folder expanded under it.
    pub(crate) fn collapse(&mut self, dir: &SessionId) {
        let mut gone = Vec::new();
        self.collect_descendants(dir, &mut gone);
        gone.push(dir.clone());

        for key in gone {
            if let Some(entries) = self.children.remove(&key) {
                for (id, _) in entries {
                    self.child_index.remove(&id);
                }
            }
        }
    }

    /// The folders currently expanded under `dir`, including `dir` itself.
    pub(crate) fn subtree(&self, dir: &SessionId) -> Vec<SessionId> {
        let mut out = Vec::new();
        self.collect_descendants(dir, &mut out);
        out.push(dir.clone());
        out
    }

    fn collect_descendants(&self, dir: &SessionId, out: &mut Vec<SessionId>) {
        let Some(children) = self.children.get(dir) else {
            return;
        };
        for (id, entry) in children {
            if matches!(entry.kind, EntryKind::Directory) && self.children.contains_key(id) {
                out.push(id.clone());
                self.collect_descendants(id, out);
            }
        }
    }

    fn compact(&mut self) {
        let old = std::mem::take(&mut self.slots);
        self.index.clear();
        for (id, entry) in old.into_iter().flatten() {
            self.index.insert(entry.id.clone(), self.slots.len());
            self.slots.push(Some((id, entry)));
        }
    }
}

/// A test-only entry model that also owns its id allocator. Only with `test-hooks`.
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct TestEntryModel {
    model: EntryModel,
    ids: IdTable,
}

#[cfg(feature = "test-hooks")]
impl TestEntryModel {
    /// An empty model.
    pub fn new() -> Self {
        Self {
            model: EntryModel::new(),
            ids: IdTable::new(),
        }
    }

    /// Adds or replaces an entry under an explicit Session_Id.
    pub fn upsert(&mut self, session: &str, entry: Entry) {
        self.model.upsert(SessionId::new(session), entry);
    }

    /// Applies one watch event.
    pub fn apply(&mut self, event: &ChangeEvent) {
        self.model.apply(event, &mut self.ids);
    }

    /// Live entries in model order as `(Session_Id, Entry)`.
    pub fn entries(&self) -> Vec<(String, Entry)> {
        self.model
            .entries()
            .map(|(id, entry)| (id.as_str().to_owned(), entry.clone()))
            .collect()
    }

    /// The number of live entries.
    pub fn len(&self) -> usize {
        self.model.len()
    }

    /// Whether the model has no live entries.
    pub fn is_empty(&self) -> bool {
        self.model.len() == 0
    }
    /// The visible Session_Ids under `filters`.
    pub fn visible(&self, filters: &Filters) -> Vec<String> {
        self.model
            .visible(&filters.matcher())
            .into_iter()
            .map(|id| id.as_str().to_owned())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use engine_core::{ProviderId, VfsPath};

    fn path(name: &str) -> VfsPath {
        VfsPath::new(
            ProviderId::new("test"),
            std::env::temp_dir().join("morph-model").join(name),
        )
        .expect("absolute")
    }

    fn entry(name: &str, kind: EntryKind) -> Entry {
        Entry {
            id: EntryId::new(name),
            path: path(name),
            display_name: name.to_owned(),
            kind,
            size: None,
            modified_at: None,
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
            details: Default::default(),
        }
    }

    fn hidden(mut entry: Entry) -> Entry {
        entry.hidden = true;
        entry
    }

    fn id(name: &str) -> SessionId {
        SessionId::new(name)
    }

    #[test]
    fn created_appends_and_modified_replaces_in_place() {
        let mut model = EntryModel::new();
        let mut ids = IdTable::new();
        model.upsert(id("e1"), entry("a", EntryKind::File));
        model.upsert(id("e2"), entry("b", EntryKind::File));
        model.upsert(id("e3"), entry("c", EntryKind::File));

        let mut modified = entry("a", EntryKind::File);
        modified.size = Some(10);
        model.apply(&ChangeEvent::Modified { entry: modified }, &mut ids);

        let names: Vec<String> = model
            .entries()
            .map(|(_, entry)| entry.display_name.clone())
            .collect();
        assert_eq!(names, ["a", "b", "c"]);
        assert_eq!(model.len(), 3);
    }

    #[test]
    fn created_appends_a_new_entry() {
        let mut model = EntryModel::new();
        let mut ids = IdTable::new();
        model.upsert(id("e1"), entry("a", EntryKind::File));
        model.apply(
            &ChangeEvent::Created {
                entry: entry("b", EntryKind::File),
            },
            &mut ids,
        );
        let names: Vec<String> = model
            .entries()
            .map(|(_, entry)| entry.display_name.clone())
            .collect();
        assert_eq!(names, ["a", "b"]);
    }

    #[test]
    fn removed_keeps_the_rest_in_order() {
        let mut model = EntryModel::new();
        let mut ids = IdTable::new();
        model.upsert(id("e1"), entry("a", EntryKind::File));
        model.upsert(id("e2"), entry("b", EntryKind::File));
        model.upsert(id("e3"), entry("c", EntryKind::File));

        let removed = model.apply(
            &ChangeEvent::Removed {
                id: EntryId::new("b"),
                path: path("b"),
            },
            &mut ids,
        );
        assert_eq!(removed, vec![id("e2")]);
        let names: Vec<String> = model
            .entries()
            .map(|(_, entry)| entry.display_name.clone())
            .collect();
        assert_eq!(names, ["a", "c"]);
    }

    #[test]
    fn removing_an_absent_entry_is_harmless() {
        let mut model = EntryModel::new();
        let mut ids = IdTable::new();
        let removed = model.apply(
            &ChangeEvent::Removed {
                id: EntryId::new("missing"),
                path: path("missing"),
            },
            &mut ids,
        );
        assert!(removed.is_empty());
    }

    #[test]
    fn renamed_removes_the_old_id_then_appends_the_new_entry() {
        let mut model = EntryModel::new();
        let mut ids = IdTable::new();
        model.upsert(id("e1"), entry("a", EntryKind::File));
        model.upsert(id("e2"), entry("b", EntryKind::File));
        model.upsert(id("e3"), entry("c", EntryKind::File));

        let mut renamed = entry("b2", EntryKind::File);
        renamed.id = EntryId::new("b");
        model.apply(
            &ChangeEvent::Renamed {
                old_id: EntryId::new("b"),
                old_path: path("b"),
                new_entry: renamed,
            },
            &mut ids,
        );
        let names: Vec<String> = model
            .entries()
            .map(|(_, entry)| entry.display_name.clone())
            .collect();
        assert_eq!(names, ["a", "c", "b2"]);
        assert!(
            model
                .entries()
                .any(|(_, entry)| entry.id == EntryId::new("b"))
        );
    }

    #[test]
    fn a_rescan_clears_the_model_but_keeps_children() {
        let mut model = EntryModel::new();
        let mut ids = IdTable::new();
        model.upsert(id("e1"), entry("a", EntryKind::File));
        model.add_children(&id("e1"), vec![(id("e2"), entry("child", EntryKind::File))]);
        model.apply(&ChangeEvent::RescanRequired { path: path("a") }, &mut ids);
        assert_eq!(model.len(), 0);
        assert!(model.children(&id("e1")).is_some());
    }

    #[test]
    fn hidden_entries_follow_the_toggle() {
        let mut model = EntryModel::new();
        model.upsert(id("e1"), entry("visible", EntryKind::File));
        model.upsert(id("e2"), hidden(entry("secret", EntryKind::File)));
        let filters = Filters::default();
        assert_eq!(model.visible(&filters.matcher()), vec![id("e1")]);
        let filters = Filters {
            show_hidden: true,
            ..Filters::default()
        };
        assert_eq!(model.visible(&filters.matcher()), vec![id("e1"), id("e2")]);
    }

    #[test]
    fn the_name_filter_uses_unicode_lowercase_on_both_sides() {
        let mut model = EntryModel::new();
        model.upsert(id("e1"), entry("ÄBC.MD", EntryKind::File));
        model.upsert(id("e2"), entry("notes.txt", EntryKind::File));
        let filters = Filters {
            name: "äbc".to_owned(),
            ..Filters::default()
        };
        assert_eq!(model.visible(&filters.matcher()), vec![id("e1")]);
    }

    #[test]
    fn the_name_filter_trims_the_query() {
        let mut model = EntryModel::new();
        model.upsert(id("e1"), entry("Readme.md", EntryKind::File));
        let filters = Filters {
            name: " read ".to_owned(),
            ..Filters::default()
        };
        assert_eq!(model.visible(&filters.matcher()), vec![id("e1")]);

        let spaces = Filters {
            name: " \t\n".to_owned(),
            ..Filters::default()
        };
        assert_eq!(model.visible(&spaces.matcher()), vec![id("e1")]);
    }

    #[test]
    fn the_name_filter_matches_per_character_lowercase() {
        let mut model = EntryModel::new();
        model.upsert(id("e1"), entry("ΑΣ", EntryKind::File));
        let filters = Filters {
            name: "Σ".to_owned(),
            ..Filters::default()
        };
        assert_eq!(model.visible(&filters.matcher()), vec![id("e1")]);
    }

    #[test]
    fn an_empty_name_filter_matches_everything() {
        let mut model = EntryModel::new();
        model.upsert(id("e1"), entry("a", EntryKind::File));
        assert_eq!(model.visible(&Filters::default().matcher()), vec![id("e1")]);
    }

    #[test]
    fn children_are_filtered_by_the_same_rules() {
        let mut model = EntryModel::new();
        let dir = id("e1");
        model.add_children(
            &dir,
            vec![
                (id("e2"), entry("keep", EntryKind::File)),
                (id("e3"), hidden(entry("secret", EntryKind::File))),
            ],
        );
        assert_eq!(
            model.visible_children(&dir, &Filters::default().matcher()),
            vec![id("e2")]
        );
        let filters = Filters {
            show_hidden: true,
            name: "SEC".to_owned(),
        };
        assert_eq!(
            model.visible_children(&dir, &filters.matcher()),
            vec![id("e3")]
        );
    }

    #[test]
    fn a_readded_child_page_replaces_in_place() {
        let mut model = EntryModel::new();
        let dir = id("e1");
        model.add_children(
            &dir,
            vec![
                (id("e2"), entry("a", EntryKind::File)),
                (id("e3"), entry("b", EntryKind::File)),
            ],
        );
        let mut modified = entry("a", EntryKind::File);
        modified.size = Some(10);
        model.add_children(&dir, vec![(id("e2"), modified)]);

        let children: Vec<String> = model
            .children(&dir)
            .into_iter()
            .flatten()
            .map(|(_, entry)| entry.display_name.clone())
            .collect();
        assert_eq!(children, ["a", "b"], "no duplicate from the re-added page");
        let entry = model.entry_by_session(&id("e2")).expect("indexed child");
        assert_eq!(
            entry.size,
            Some(10),
            "the re-added entry replaced the old one"
        );
        assert_eq!(
            model.visible_children(&dir, &Filters::default().matcher()),
            vec![id("e2"), id("e3")]
        );
    }

    #[test]
    fn entry_by_session_finds_a_child_without_scanning() {
        let mut model = EntryModel::new();
        let dir = id("e1");
        model.add_children(&dir, vec![(id("e2"), entry("a", EntryKind::File))]);
        assert_eq!(
            model
                .entry_by_session(&id("e2"))
                .map(|entry| entry.display_name.clone()),
            Some("a".to_owned())
        );
        assert!(model.contains_session(&id("e2")));
        model.collapse(&dir);
        assert!(model.entry_by_session(&id("e2")).is_none());
        assert!(!model.contains_session(&id("e2")));
    }

    #[test]
    fn collapse_removes_nested_folders() {
        let mut model = EntryModel::new();
        let top = id("e1");
        let nested = id("e2");
        model.add_children(
            &top,
            vec![(nested.clone(), entry("nested", EntryKind::Directory))],
        );
        model.add_children(&nested, vec![(id("e3"), entry("file", EntryKind::File))]);
        assert_eq!(model.subtree(&top), vec![nested.clone(), top.clone()]);
        model.collapse(&top);
        assert!(model.children(&top).is_none());
        assert!(model.children(&nested).is_none());
        assert!(!model.contains_session(&id("e3")));
    }

    #[test]
    fn tombstones_are_compacted_without_reordering() {
        let mut model = EntryModel::new();
        for index in 0..10 {
            model.upsert(
                id(&format!("e{index}")),
                entry(&format!("n{index}"), EntryKind::File),
            );
        }
        for index in (0..10).step_by(2) {
            model.remove(&EntryId::new(format!("n{index}")));
        }
        assert_eq!(model.len(), 5);
        let names: Vec<String> = model
            .entries()
            .map(|(_, entry)| entry.display_name.clone())
            .collect();
        assert_eq!(names, ["n1", "n3", "n5", "n7", "n9"]);
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 100, ..ProptestConfig::default() })]

        // Feature: plugin-data-bridge, Property 1: Projection is total and follows the ext rule
        #[test]
        fn projection_is_total_for_arbitrary_names_and_kinds(
            name in ".*",
            kind in prop_oneof![
                Just(EntryKind::File),
                Just(EntryKind::Directory),
                Just(EntryKind::Symlink),
                Just(EntryKind::Other),
            ],
        ) {
            let mut entry = entry("ignored", kind);
            entry.display_name = name.clone();
            let record = crate::projection::project(&id("e1"), &entry);
            let expected = if matches!(kind, EntryKind::File | EntryKind::Symlink) {
                match name.rfind('.') {
                    Some(index) if index > 0 && index + 1 < name.len() => {
                        name[index + 1..].to_lowercase()
                    }
                    _ => String::new(),
                }
            } else {
                String::new()
            };
            prop_assert_eq!(record.ext, expected);
        }
    }
}
