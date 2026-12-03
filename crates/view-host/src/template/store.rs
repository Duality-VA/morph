//! The plain entry data a template reads (`view.md` §6.1, plugin.md §7.1).

use std::collections::{HashMap, HashSet};

use engine_core::dto::EntryKind;
use view_model::action::SessionId;
use view_model::icon::ViewIcon;
use view_model::value::FieldSet;

/// One entry as a template sees it. No path, native path or platform handle.
#[derive(Debug, Clone, PartialEq)]
pub struct StoreEntry {
    /// The host-issued entry id.
    pub id: SessionId,
    /// The display name.
    pub name: String,
    /// What kind of entry this is.
    pub kind: EntryKind,
    /// The lowercased last extension, or an empty string.
    pub ext: String,
    /// The size in bytes, for files.
    pub size: Option<u64>,
    /// The modified time in Unix epoch milliseconds.
    pub modified: Option<i64>,
    /// The created time in Unix epoch milliseconds.
    pub created: Option<i64>,
    /// The last-access time in Unix epoch milliseconds.
    pub accessed: Option<i64>,
    /// The permission bits as `rwxr-xr-x`, where the platform has them.
    pub mode: Option<String>,
    /// The owner's name, where the platform reports one.
    pub owner: Option<String>,
    /// The owning group's name, where the platform reports one.
    pub group: Option<String>,
    /// The Windows attributes as `RHSA` with `-` for each one that is off.
    pub attributes: Option<String>,
    /// The entry's scraped field values.
    pub fields: FieldSet,
    /// The folder's item count, when the Shell knows it.
    pub child_count: Option<view_model::value::ChildCount>,
    /// The folder's recursive size, when the Shell knows it.
    pub folder_size: Option<view_model::value::FolderSize>,
    /// The display names of the entries this entry's `file` fields name.
    ///
    /// The Shell resolves them from the runtime's id records, because a
    /// found file can sit outside the Location listing.
    pub file_names: HashMap<SessionId, String>,
    /// A plugin-provided icon, when the view asked for one.
    pub icon: Option<ViewIcon>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Location(usize),
    Child { folder: usize, at: usize },
}

/// The data the Application fills and the template reads.
#[derive(Debug, Clone, Default)]
pub struct EntryStore {
    entries: Vec<StoreEntry>,
    children: HashMap<SessionId, Vec<StoreEntry>>,
    cut: HashSet<SessionId>,
    index: HashMap<SessionId, Slot>,
    child_folders: Vec<SessionId>,
    revision: u64,
}

impl EntryStore {
    /// The location's entries, in listing order.
    pub fn entries(&self) -> &[StoreEntry] {
        &self.entries
    }

    /// The stored children of an expanded folder, when they have arrived.
    pub fn children(&self, folder: &SessionId) -> Option<&[StoreEntry]> {
        self.children.get(folder).map(Vec::as_slice)
    }

    /// The entry with this id, whether a location entry or a stored child.
    pub fn get(&self, id: &SessionId) -> Option<&StoreEntry> {
        match self.index.get(id)? {
            Slot::Location(at) => self.entries.get(*at),
            Slot::Child { folder, at } => {
                let folder = self.child_folders.get(*folder)?;
                self.children.get(folder)?.get(*at)
            }
        }
    }

    /// Whether the store holds this id.
    pub fn contains(&self, id: &SessionId) -> bool {
        self.index.contains_key(id)
    }

    /// Whether the Application marked this entry as cut.
    pub fn is_cut(&self, id: &SessionId) -> bool {
        self.cut.contains(id)
    }

    /// The store revision, bumped by every setter.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Replaces the location's entries.
    pub fn set_entries(&mut self, entries: Vec<StoreEntry>) {
        self.entries = entries;
        self.revisions();
    }

    /// Applies the view's per-entry icons, clearing any the previous view set.
    pub fn set_icons(&mut self, icons: &[(SessionId, ViewIcon)]) {
        let icon_of = |id: &SessionId| {
            icons
                .iter()
                .find(|(icon_id, _)| icon_id == id)
                .map(|(_, icon)| icon.clone())
        };
        for entry in &mut self.entries {
            entry.icon = icon_of(&entry.id);
        }
        for children in self.children.values_mut() {
            for entry in children {
                entry.icon = icon_of(&entry.id);
            }
        }
    }

    /// Replaces one folder's stored children.
    pub fn set_children(&mut self, folder: SessionId, children: Vec<StoreEntry>) {
        self.children.insert(folder, children);
        self.revisions();
    }

    /// Drops one folder's stored children.
    pub fn drop_children(&mut self, folder: &SessionId) {
        self.children.remove(folder);
        self.revisions();
    }

    /// Replaces the set of cut ids.
    pub fn set_cut(&mut self, cut: HashSet<SessionId>) {
        self.cut = cut;
        self.revisions();
    }

    fn revisions(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.rebuild_index();
    }

    fn rebuild_index(&mut self) {
        self.index.clear();
        self.child_folders = self.children.keys().cloned().collect();
        self.child_folders.sort();

        for (at, entry) in self.entries.iter().enumerate() {
            self.index
                .entry(entry.id.clone())
                .or_insert(Slot::Location(at));
        }

        for (folder, folder_id) in self.child_folders.iter().enumerate() {
            if let Some(children) = self.children.get(folder_id) {
                for (at, entry) in children.iter().enumerate() {
                    self.index
                        .entry(entry.id.clone())
                        .or_insert(Slot::Child { folder, at });
                }
            }
        }
    }
}

/// Helpers for building a store with plain values in tests and the Example.
pub struct FixtureStore;

impl FixtureStore {
    /// Builds a file entry with no size or times.
    pub fn file(id: &str, name: &str) -> StoreEntry {
        Self::entry(id, name, EntryKind::File, "")
    }

    /// Builds a directory entry.
    pub fn dir(id: &str, name: &str) -> StoreEntry {
        Self::entry(id, name, EntryKind::Directory, "")
    }

    /// Builds a link entry.
    pub fn link(id: &str, name: &str) -> StoreEntry {
        Self::entry(id, name, EntryKind::Symlink, "")
    }

    /// Builds a file entry with an extension.
    pub fn file_with_ext(id: &str, name: &str, ext: &str) -> StoreEntry {
        Self::entry(id, name, EntryKind::File, ext)
    }

    /// Builds an entry of the given kind.
    pub fn entry(id: &str, name: &str, kind: EntryKind, ext: &str) -> StoreEntry {
        StoreEntry {
            id: SessionId::new(id),
            name: name.to_owned(),
            kind,
            ext: ext.to_owned(),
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

    /// Builds an [`EntryStore`] from location entries.
    pub fn store(entries: Vec<StoreEntry>) -> EntryStore {
        let mut store = EntryStore::default();
        store.set_entries(entries);
        store
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::BTreeMap;

    fn id(name: &str) -> SessionId {
        SessionId::new(name)
    }

    #[test]
    fn get_finds_location_entries_and_expanded_children() {
        let mut store = FixtureStore::store(vec![FixtureStore::file("a", "alpha")]);
        store.set_children(id("d"), vec![FixtureStore::file("c", "child")]);

        assert_eq!(
            store.get(&id("a")).map(|entry| entry.name.as_str()),
            Some("alpha")
        );
        assert_eq!(
            store.get(&id("c")).map(|entry| entry.name.as_str()),
            Some("child")
        );
        assert!(store.get(&id("missing")).is_none());

        store.drop_children(&id("d"));
        assert!(store.get(&id("c")).is_none());
        assert!(!store.contains(&id("c")));
    }

    #[test]
    fn a_duplicate_resolves_to_the_location_entry_then_the_smallest_folder() {
        let location = FixtureStore::file("x", "from-location");
        let mut store = FixtureStore::store(vec![location.clone()]);
        store.set_children(id("b"), vec![FixtureStore::file("x", "from-b")]);
        store.set_children(id("a"), vec![FixtureStore::file("x", "from-a")]);

        assert_eq!(
            store.get(&id("x")).map(|entry| entry.name.as_str()),
            Some("from-location")
        );

        store.set_entries(Vec::new());
        assert_eq!(
            store.get(&id("x")).map(|entry| entry.name.as_str()),
            Some("from-a"),
            "the smallest folder Session_Id wins"
        );

        // Inserting the folders in the other order must not change the answer.
        let mut store = FixtureStore::store(Vec::new());
        store.set_children(id("a"), vec![FixtureStore::file("x", "from-a")]);
        store.set_children(id("b"), vec![FixtureStore::file("x", "from-b")]);
        assert_eq!(
            store.get(&id("x")).map(|entry| entry.name.as_str()),
            Some("from-a")
        );

        // A location entry added later wins again.
        store.set_entries(vec![location]);
        assert_eq!(
            store.get(&id("x")).map(|entry| entry.name.as_str()),
            Some("from-location")
        );
    }

    #[test]
    fn revision_changes_on_every_setter() {
        let mut store = FixtureStore::store(Vec::new());
        let mut revision = store.revision();

        let setters: [fn(&mut EntryStore); 4] = [
            |store| store.set_entries(vec![FixtureStore::file("a", "a")]),
            |store| store.set_children(id("d"), vec![FixtureStore::file("c", "c")]),
            |store| store.drop_children(&id("d")),
            |store| store.set_cut(HashSet::from([id("a")])),
        ];

        for setter in setters {
            setter(&mut store);
            assert_ne!(store.revision(), revision);
            revision = store.revision();
        }
    }

    fn model_get(
        entries: &[StoreEntry],
        children: &BTreeMap<SessionId, Vec<StoreEntry>>,
        wanted: &SessionId,
    ) -> Option<StoreEntry> {
        entries
            .iter()
            .find(|entry| &entry.id == wanted)
            .cloned()
            .or_else(|| {
                children
                    .values()
                    .find_map(|list| list.iter().find(|entry| &entry.id == wanted).cloned())
            })
    }

    fn pair() -> impl Strategy<Value = (u8, u8)> {
        (0u8..4, 0u8..8)
    }

    fn entry_of((id, tag): (u8, u8)) -> StoreEntry {
        FixtureStore::file(&format!("id{id}"), &format!("name{tag}"))
    }

    #[derive(Debug, Clone)]
    enum Op {
        Entries(Vec<(u8, u8)>),
        Children(u8, Vec<(u8, u8)>),
        Drop(u8),
    }

    fn operation() -> impl Strategy<Value = Op> {
        prop_oneof![
            prop::collection::vec(pair(), 0..6).prop_map(Op::Entries),
            (0u8..4, prop::collection::vec(pair(), 0..6))
                .prop_map(|(folder, children)| Op::Children(folder, children)),
            (0u8..4).prop_map(Op::Drop),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        // Feature: view-templates, Property 14: Store lookup finds exactly the held entries
        #[test]
        fn store_lookup_finds_exactly_the_held_entries(
            operations in prop::collection::vec(operation(), 0..40),
        ) {
            let mut store = EntryStore::default();
            let mut entries: Vec<StoreEntry> = Vec::new();
            let mut children: BTreeMap<SessionId, Vec<StoreEntry>> = BTreeMap::new();

            for operation in operations {
                match operation {
                    Op::Entries(pairs) => {
                        entries = pairs.into_iter().map(entry_of).collect();
                        store.set_entries(entries.clone());
                    }
                    Op::Children(folder, pairs) => {
                        let folder = SessionId::new(format!("id{folder}"));
                        let list: Vec<StoreEntry> = pairs.into_iter().map(entry_of).collect();
                        children.insert(folder.clone(), list.clone());
                        store.set_children(folder, list);
                    }
                    Op::Drop(folder) => {
                        let folder = SessionId::new(format!("id{folder}"));
                        children.remove(&folder);
                        store.drop_children(&folder);
                    }
                }
            }

            for index in 0..4u8 {
                let wanted = SessionId::new(format!("id{index}"));
                prop_assert_eq!(
                    store.get(&wanted).cloned(),
                    model_get(&entries, &children, &wanted),
                    "lookup for {:?}",
                    wanted
                );
                prop_assert_eq!(
                    store.contains(&wanted),
                    model_get(&entries, &children, &wanted).is_some()
                );
            }
        }
    }
}
