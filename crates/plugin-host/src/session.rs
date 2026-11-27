//! Location sessions, session ids, cursor tokens, and the id table.
//!
//! Why this file exists: plugins name everything through host-issued ids, so exactly one place must decide which id exists, what it points at, and when it stops existing.

use std::collections::{HashMap, VecDeque};

use engine_core::{EntryId, EntryKind, VfsPath};

/// The most cursor tokens kept for one Location_Session (M3).
const MAX_CURSORS: usize = 1_024;

/// One open Location_Session. Never reused within a Runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocationSessionId(u64);

impl LocationSessionId {
    pub(crate) fn new(value: u64) -> Self {
        Self(value)
    }

    /// The underlying counter value.
    pub fn get(self) -> u64 {
        self.0
    }
}

/// A host-issued id as seen by plugins and templates.
///
/// Wrapping a string does not make it valid: the Runtime checks every id it
/// receives against the open Location_Session's [`IdTable`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(String);

impl SessionId {
    /// Wraps `text` as a Session_Id.
    ///
    /// This performs no validation. Use it only for a value the Runtime issued
    /// or for a test fixture.
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The id as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for SessionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<SessionId> for view_model::action::SessionId {
    fn from(id: SessionId) -> Self {
        Self::new(id.0)
    }
}

impl From<view_model::action::SessionId> for SessionId {
    fn from(id: view_model::action::SessionId) -> Self {
        Self::new(id.as_str().to_owned())
    }
}

/// What an id names inside one Location_Session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IdKind {
    /// The Location the Caller opened.
    Location,
    /// An entry with the engine's kind.
    Entry(EntryKind),
}

/// What one Session_Id names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IdRecord {
    pub(crate) path: VfsPath,
    pub(crate) kind: IdKind,
    /// Zero for the Location itself, one for its entries, and so on.
    pub(crate) depth: u8,
    /// The engine entry this id names; `None` for the Location itself.
    pub(crate) entry: Option<EntryId>,
}

impl IdRecord {
    /// Whether the id names a directory the Fs_Api may list.
    pub(crate) fn is_directory(&self) -> bool {
        matches!(
            self.kind,
            IdKind::Location | IdKind::Entry(EntryKind::Directory)
        )
    }

    /// Whether the id names a symlink, which the Fs_Api refuses.
    pub(crate) fn is_symlink(&self) -> bool {
        matches!(self.kind, IdKind::Entry(EntryKind::Symlink))
    }
}

#[derive(Clone, Debug)]
struct CursorRecord {
    dir: SessionId,
    engine: String,
}

/// The Runtime-held map from Session_Id to engine values for one session.
///
/// The counter is never reset, so an id from an ended session cannot name an
/// entry of a later one. Replacing the table on a new session drops every id.
#[derive(Debug, Default)]
pub(crate) struct IdTable {
    next: u64,
    session: Option<LocationSessionId>,
    by_id: HashMap<SessionId, IdRecord>,
    by_entry: HashMap<EntryId, SessionId>,
    cursors: HashMap<String, CursorRecord>,
    cursor_order: VecDeque<String>,
    show_hidden: bool,
}

impl IdTable {
    pub(crate) fn new() -> Self {
        Self {
            next: 1,
            ..Self::default()
        }
    }

    /// Ends the previous session, if any, and starts one for `location`.
    ///
    /// Returns the new Location_Session and the Session_Id that names the
    /// Location itself.
    pub(crate) fn open(&mut self, location: VfsPath) -> (LocationSessionId, SessionId) {
        self.by_id.clear();
        self.by_entry.clear();
        self.cursors.clear();
        self.cursor_order.clear();

        let session = self.next_location();
        self.session = Some(session);

        let id = self.next_entry();
        self.by_id.insert(
            id.clone(),
            IdRecord {
                path: location,
                kind: IdKind::Location,
                depth: 0,
                entry: None,
            },
        );
        (session, id)
    }

    /// Drops every id and cursor of the open session.
    pub(crate) fn close(&mut self) {
        self.session = None;
        self.by_id.clear();
        self.by_entry.clear();
        self.cursors.clear();
        self.cursor_order.clear();
    }

    /// The open session, if any.
    pub(crate) fn session(&self) -> Option<LocationSessionId> {
        self.session
    }

    /// The show-hidden setting that `fs.list` must use.
    pub(crate) fn show_hidden(&self) -> bool {
        self.show_hidden
    }

    pub(crate) fn set_show_hidden(&mut self, show_hidden: bool) {
        self.show_hidden = show_hidden;
    }

    /// Issues or reuses a Session_Id for one engine entry.
    pub(crate) fn entry_id(
        &mut self,
        entry: &EntryId,
        path: VfsPath,
        kind: EntryKind,
        depth: u8,
    ) -> SessionId {
        if let Some(id) = self.by_entry.get(entry) {
            return id.clone();
        }
        let id = self.next_entry();
        self.by_id.insert(
            id.clone(),
            IdRecord {
                path,
                kind: IdKind::Entry(kind),
                depth,
                entry: Some(entry.clone()),
            },
        );
        self.by_entry.insert(entry.clone(), id.clone());
        id
    }

    /// Looks up what `id` names in the open session.
    pub(crate) fn lookup(&self, id: &SessionId) -> Option<&IdRecord> {
        self.by_id.get(id)
    }

    /// The engine entry id behind one Session_Id.
    pub(crate) fn engine_id(&self, id: &SessionId) -> Option<&EntryId> {
        self.by_id.get(id).and_then(|record| record.entry.as_ref())
    }

    /// Issues a host cursor token bound to `dir`.
    pub(crate) fn issue_cursor(&mut self, dir: &SessionId, engine: String) -> String {
        if self.cursors.len() == MAX_CURSORS
            && let Some(oldest) = self.cursor_order.pop_front()
        {
            self.cursors.remove(&oldest);
        }
        let token = self.next_cursor();
        self.cursors.insert(
            token.clone(),
            CursorRecord {
                dir: dir.clone(),
                engine,
            },
        );
        self.cursor_order.push_back(token.clone());
        token
    }

    /// Returns the engine cursor behind `token` when `dir` issued it.
    pub(crate) fn cursor(&self, token: &str, dir: &str) -> Option<String> {
        let record = self.cursors.get(token)?;
        (record.dir.as_str() == dir).then(|| record.engine.clone())
    }

    fn next_entry(&mut self) -> SessionId {
        let value = self.take_next();
        SessionId(format!("e{value:x}"))
    }

    fn next_cursor(&mut self) -> String {
        let value = self.take_next();
        format!("c{value:x}")
    }

    fn next_location(&mut self) -> LocationSessionId {
        LocationSessionId(self.take_next())
    }

    fn take_next(&mut self) -> u64 {
        let value = self.next;
        self.next = self.next.wrapping_add(1).max(1);
        value
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::manifest::PluginId;
    use crate::view::ViewAddress;

    #[test]
    fn ids_have_the_documented_prefix_and_charset() {
        let mut table = IdTable::new();
        for _ in 0..10_000 {
            let id = table.next_entry();
            assert!(id.as_str().starts_with('e'), "{id}");
            assert!(id.as_str().len() <= 24, "{id}");
            assert!(id.as_str().bytes().all(|byte| byte.is_ascii_alphanumeric()));
        }
        let cursor = table.next_cursor();
        assert!(cursor.starts_with('c'));
        assert!(cursor.len() <= 24);
    }

    #[test]
    fn ids_are_unique_over_ten_thousand_allocations() {
        let mut table = IdTable::new();
        let mut seen = HashSet::new();
        for _ in 0..10_000 {
            assert!(seen.insert(table.next_entry()));
            assert!(seen.insert(SessionId::new(table.next_cursor())));
        }
    }

    #[test]
    fn opening_a_new_session_drops_the_previous_ids() {
        let mut table = IdTable::new();
        let provider = engine_core::ProviderId::new("test");
        let base = std::env::temp_dir().join("morph-session");
        let first_path = VfsPath::new(provider.clone(), base.join("first")).expect("absolute");
        let second_path = VfsPath::new(provider, base.join("second")).expect("absolute");
        let (_, first) = table.open(first_path);
        let entry = EntryId::new("one");
        let entry_path = VfsPath::new(
            engine_core::ProviderId::new("test"),
            std::env::temp_dir().join("morph-session/first/one.txt"),
        )
        .expect("absolute");
        let entry_id = table.entry_id(&entry, entry_path, EntryKind::File, 1);
        assert!(table.lookup(&first).is_some());
        assert!(table.lookup(&entry_id).is_some());

        let (_, second) = table.open(second_path);
        assert!(table.lookup(&first).is_none());
        assert!(table.lookup(&entry_id).is_none());
        assert!(table.lookup(&second).is_some());
    }

    #[test]
    fn the_same_entry_keeps_its_id_within_a_session() {
        let mut table = IdTable::new();
        let provider = engine_core::ProviderId::new("test");
        let path = VfsPath::new(provider, std::env::temp_dir().join("morph-session/dir"))
            .expect("absolute");
        table.open(path.clone());
        let entry = EntryId::new("same");
        let first = table.entry_id(&entry, path.clone(), EntryKind::File, 1);
        let second = table.entry_id(&entry, path, EntryKind::File, 1);
        assert_eq!(first, second);
    }

    #[test]
    fn cursors_are_bound_to_one_directory() {
        let mut table = IdTable::new();
        let provider = engine_core::ProviderId::new("test");
        let path = VfsPath::new(provider, std::env::temp_dir().join("morph-session/dir"))
            .expect("absolute");
        let (_, dir) = table.open(path);
        let token = table.issue_cursor(&dir, "engine-cursor".to_owned());
        assert_eq!(
            table.cursor(&token, dir.as_str()).as_deref(),
            Some("engine-cursor")
        );
        assert!(table.cursor(&token, "e999").is_none());
        assert!(table.cursor("forged", dir.as_str()).is_none());
    }

    #[test]
    fn cursor_tokens_are_capped_and_the_oldest_is_evicted() {
        let mut table = IdTable::new();
        let provider = engine_core::ProviderId::new("test");
        let path = VfsPath::new(provider, std::env::temp_dir().join("morph-session/dir"))
            .expect("absolute");
        let (_, dir) = table.open(path);
        let first = table.issue_cursor(&dir, "first".to_owned());
        for index in 0..MAX_CURSORS {
            table.issue_cursor(&dir, format!("cursor-{index}"));
        }
        assert_eq!(table.cursors.len(), MAX_CURSORS);
        assert!(table.cursor(&first, dir.as_str()).is_none());
    }

    #[test]
    fn location_ids_share_the_counter_and_are_never_reused() {
        let mut table = IdTable::new();
        let provider = engine_core::ProviderId::new("test");
        let base = std::env::temp_dir().join("morph-session");
        let first = table.open(VfsPath::new(provider.clone(), base.join("a")).expect("absolute"));
        let second = table.open(VfsPath::new(provider, base.join("b")).expect("absolute"));
        assert_ne!(first.0, second.0);
        assert!(first.1.as_str() != second.1.as_str());
        assert!(first.0.get() < second.0.get());
    }

    #[test]
    fn view_addresses_sort_by_their_text() {
        let plugin = PluginId::from_validated("notes".to_owned());
        let other = PluginId::from_validated("alpha".to_owned());
        let view = crate::view::ViewId::parse("cards").expect("valid");
        let a = ViewAddress::new(plugin.clone(), view.clone());
        let b = ViewAddress::new(other, view);
        assert!(b < a);
    }
}
