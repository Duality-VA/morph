//! The Caller-facing location API and the incremental Data deltas.
//!
//! Why this file exists: the shell drives one open folder, and this module is the only place that turns pages and watch events into Entry_Model and Data changes.
//!
//! Which calls take what:
//!
//! - Engine values: [`Runtime::open_location`] takes a `VfsPath`, and
//!   [`Runtime::add_page`] / [`Runtime::apply_event`] take the engine's
//!   `DirectoryPage` and `ChangeEvent`.
//! - Session_Ids: [`Runtime::add_child_page`], [`Runtime::collapse`],
//!   [`Runtime::set_selection`], and [`Runtime::resolve`].
//! - Host settings: [`Runtime::set_filters`] takes [`Filters`].
//!
//! The Caller lists the Location with `include_hidden = true` (B-9); the
//! Runtime keeps hidden entries and applies the hidden rule itself.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use engine_core::{ChangeEvent, DirectoryPage, Entry, VfsPath};

use crate::bridge::{DataSnapshot, DataUpdate, LocationSnapshot};
use crate::choice::{ScoreBoard, choose};
use crate::diagnostics::Severity;
use crate::error::RuntimeError;
use crate::manifest::PluginId;
use crate::model::{EntryModel, Filters};
use crate::projection::{EntryRecord, project};
use crate::protocol::{MatchesRequest, Message, Reply, Request, Response, Seq};
use crate::runtime::{LoadStatus, Runtime, record};
use crate::session::{LocationSessionId, SessionId};
use crate::view::{OfferedView, ViewAddress};

/// What a Caller call reported about the open Location_Session.
#[non_exhaustive]
#[derive(Debug)]
pub enum LocationEvent {
    /// Every registered view has a score; the choice below is current.
    ViewChosen(crate::view::ViewChoice),
}

/// Runtime-held location state: the open session, filters, selection and view memory.
#[derive(Debug, Default)]
pub(crate) struct LocationState {
    session: Option<Session>,
    filters: Filters,
    selection: Vec<SessionId>,
    memory: HashMap<VfsPath, ViewAddress>,
    active: Option<ViewAddress>,
    active_plugin: Option<PluginId>,
    sample_ready: bool,
    board: Option<ScoreBoard>,
    matches: BTreeMap<PluginId, Seq>,
}

#[derive(Debug)]
struct Session {
    id: LocationSessionId,
    location_id: SessionId,
    path: VfsPath,
    model: EntryModel,
    displayed: Vec<SessionId>,
    displayed_records: HashMap<SessionId, EntryRecord>,
    displayed_children: BTreeMap<SessionId, Vec<EntryRecord>>,
    loading: bool,
    sample: Vec<EntryRecord>,
    /// Whether the visible entries exceed the Data cap, so Data is withheld.
    data_capped: bool,
}

impl Session {
    fn new(id: LocationSessionId, location_id: SessionId, path: VfsPath) -> Self {
        Self {
            id,
            location_id,
            path,
            model: EntryModel::new(),
            displayed: Vec::new(),
            displayed_records: HashMap::new(),
            displayed_children: BTreeMap::new(),
            loading: true,
            sample: Vec::new(),
            data_capped: false,
        }
    }

    fn records(&self, ids: &[SessionId]) -> Vec<EntryRecord> {
        ids.iter()
            .filter_map(|id| self.model.entry(id).map(|entry| project(id, entry)))
            .collect()
    }

    fn visible_records(&self, filters: &Filters) -> Vec<(SessionId, EntryRecord)> {
        let matcher = filters.matcher();
        self.model
            .visible(&matcher)
            .into_iter()
            .filter_map(|id| {
                self.model
                    .entry(&id)
                    .map(|entry| (id.clone(), project(&id, entry)))
            })
            .collect()
    }

    fn child_records(&self, dir: &SessionId, filters: &Filters) -> Vec<(SessionId, EntryRecord)> {
        let matcher = filters.matcher();
        self.model
            .visible_children(dir, &matcher)
            .into_iter()
            .filter_map(|id| {
                self.model
                    .entry_by_session(&id)
                    .map(|entry| (id.clone(), project(&id, entry)))
            })
            .collect()
    }

    fn display_path(&self) -> String {
        self.path.display()
    }

    fn location(&self) -> LocationSnapshot {
        LocationSnapshot {
            id: self.location_id.clone(),
            name: self
                .path
                .display_name()
                .unwrap_or_else(|| self.path.display()),
            display_path: self.display_path(),
        }
    }

    fn referenced_ids(&self, filters: &Filters) -> HashSet<SessionId> {
        let matcher = filters.matcher();
        let mut ids: HashSet<SessionId> = self.model.visible(&matcher).into_iter().collect();
        for dir in self.model.expanded() {
            ids.extend(self.model.visible_children(dir, &matcher));
        }
        ids
    }

    fn snapshot(&self, filters: &Filters, selection: &[SessionId]) -> DataSnapshot {
        let entries: Vec<EntryRecord> = self
            .visible_records(filters)
            .into_iter()
            .map(|(_, record)| record)
            .collect();
        let children = self
            .model
            .expanded()
            .map(|dir| {
                (
                    dir.clone(),
                    self.child_records(dir, filters)
                        .into_iter()
                        .map(|(_, record)| record)
                        .collect(),
                )
            })
            .collect();
        DataSnapshot {
            location: self.location(),
            entries,
            children,
            selection: selection.to_vec(),
            loading: self.loading,
            now: now_ms(),
        }
    }
}

/// Appends the incremental Data updates for one uncapped refresh to `updates`.
fn visible_delta(
    session: &mut Session,
    filters: &Filters,
    new_records: &[(SessionId, EntryRecord)],
    new_ids: Vec<SessionId>,
    updates: &mut Vec<DataUpdate>,
) {
    let appended = new_ids.starts_with(&session.displayed);
    let old_ids: HashSet<SessionId> = session.displayed.iter().cloned().collect();
    let new_set: HashSet<SessionId> = new_ids.iter().cloned().collect();

    let upserts: Vec<EntryRecord> = new_records
        .iter()
        .filter(|(id, record)| session.displayed_records.get(id) != Some(record))
        .map(|(_, record)| record.clone())
        .collect();

    if appended {
        if !upserts.is_empty() {
            updates.push(DataUpdate::Upsert(upserts));
        }
        let added: Vec<SessionId> = new_ids
            .iter()
            .filter(|id| !old_ids.contains(*id))
            .cloned()
            .collect();
        if !added.is_empty() {
            updates.push(DataUpdate::AppendVisible(added));
        }
    } else {
        if !upserts.is_empty() {
            updates.push(DataUpdate::Upsert(upserts));
        }
        let referenced = session.referenced_ids(filters);
        let drops: Vec<SessionId> = session
            .displayed
            .iter()
            .filter(|id| !new_set.contains(*id) && !referenced.contains(*id))
            .cloned()
            .collect();
        if !drops.is_empty() {
            updates.push(DataUpdate::Drop(drops));
        }
        updates.push(DataUpdate::ResetVisible(new_ids));
    }
}

impl Runtime {
    /// Ends any open session and opens `location`.
    ///
    /// The name filter is cleared; the show-hidden setting is kept.
    pub fn open_location(&mut self, location: VfsPath) -> LocationSessionId {
        self.release_active();
        self.location.active = None;
        self.location.sample_ready = false;
        self.location.selection.clear();
        self.location.filters.name.clear();
        self.location.board = None;
        self.location.matches.clear();

        let (id, location_id) = {
            let mut ids = self
                .shared
                .ids
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            ids.set_show_hidden(self.location.filters.show_hidden);
            ids.open(location.clone())
        };
        self.location.session = Some(Session::new(id, location_id, location));
        id
    }

    /// Ends the open session, releasing Data from the active plugin.
    pub fn close_location(&mut self) {
        self.release_active();
        self.location.active = None;
        self.location.sample_ready = false;
        self.location.selection.clear();
        self.location.board = None;
        self.location.matches.clear();
        self.location.session = None;
        self.shared
            .ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .close();
    }

    /// Adds one page for the open Location.
    ///
    /// A page for another folder is a protocol error and changes nothing.
    pub fn add_page(&mut self, page: DirectoryPage) -> Result<Vec<LocationEvent>, RuntimeError> {
        let loading = {
            let session = self
                .location
                .session
                .as_mut()
                .ok_or_else(|| location_error("no Location_Session is open"))?;
            if page.path != session.path {
                return Err(location_error("the page is for another folder"));
            }

            {
                let mut ids = self
                    .shared
                    .ids
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                for entry in page.entries {
                    let id = ids.entry_id(&entry.id, entry.path.clone(), entry.kind, 1);
                    session.model.upsert(id, entry);
                }
            }
            if page.next_cursor.is_none() {
                session.loading = false;
            }
            session.loading
        };

        let events = self.refresh_visible();
        if !loading {
            self.send_data(DataUpdate::Loading(false));
        }
        Ok(events)
    }

    /// Applies one watch event to the open Location.
    pub fn apply_event(&mut self, event: ChangeEvent) -> Result<Vec<LocationEvent>, RuntimeError> {
        let dead = {
            let session = self
                .location
                .session
                .as_mut()
                .ok_or_else(|| location_error("no Location_Session is open"))?;
            if let ChangeEvent::RescanRequired { path } = &event
                && path != &session.path
            {
                return Err(location_error("the rescan is for another folder"));
            }

            let mut ids = self
                .shared
                .ids
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            session.model.apply(&event, &mut ids)
        };

        if matches!(event, ChangeEvent::RescanRequired { .. }) {
            let Some(session) = self.location.session.as_mut() else {
                return Ok(Vec::new());
            };
            session.loading = true;
            let dropped: Vec<SessionId> = session.displayed_records.keys().cloned().collect();
            session.displayed.clear();
            session.displayed_records.clear();
            self.location.selection.clear();
            self.send_data(DataUpdate::Drop(dropped));
            self.send_data(DataUpdate::ResetVisible(Vec::new()));
            self.send_data(DataUpdate::Selection(Vec::new()));
            self.send_data(DataUpdate::Loading(true));
            return Ok(Vec::new());
        }

        // Delete-on-death: everything filed under an id that died — a Removed
        // entry, or the old id of a Renamed one — goes with it, so no child id
        // outlives the folder that issued it.
        for dir in &dead {
            let expanded = self
                .location
                .session
                .as_ref()
                .is_some_and(|session| session.model.children(dir).is_some());
            if expanded {
                self.drop_expanded(dir);
            }
        }

        self.prune_selection();
        let events = self.refresh_visible();
        Ok(events)
    }

    /// Adds one child page for an expanded folder.
    pub fn add_child_page(
        &mut self,
        dir: &SessionId,
        page: DirectoryPage,
    ) -> Result<(), RuntimeError> {
        let record = self
            .shared
            .ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .lookup(dir)
            .cloned()
            .ok_or_else(|| location_error("the folder id is not in this session"))?;
        if !record.is_directory() {
            return Err(location_error("the id does not name a folder"));
        }
        if record.depth >= 16 {
            return Err(location_error("the folder is more than 16 levels deep"));
        }
        if page.path != record.path {
            return Err(location_error("the child page is for another folder"));
        }
        let session = self
            .location
            .session
            .as_mut()
            .ok_or_else(|| location_error("no Location_Session is open"))?;

        {
            let mut ids = self
                .shared
                .ids
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let depth = record.depth.saturating_add(1);
            let entries: Vec<(SessionId, Entry)> = page
                .entries
                .into_iter()
                .map(|entry| {
                    let id = ids.entry_id(&entry.id, entry.path.clone(), entry.kind, depth);
                    (id, entry)
                })
                .collect();
            session.model.add_children(dir, entries);
        }

        self.refresh_children(dir);
        Ok(())
    }

    /// Removes `dir` and every folder expanded under it from Data.
    pub fn collapse(&mut self, dir: &SessionId) -> Result<(), RuntimeError> {
        {
            let session = self
                .location
                .session
                .as_mut()
                .ok_or_else(|| location_error("no Location_Session is open"))?;
            let known = self
                .shared
                .ids
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .lookup(dir)
                .is_some();
            if !known || session.model.children(dir).is_none() {
                return Err(location_error("the id does not name an expanded folder"));
            }
        }
        self.drop_expanded(dir);
        self.prune_selection();
        Ok(())
    }

    /// Drops `dir`'s subtree from the model and from Data. The caller has
    /// verified that `dir` names an expanded folder.
    fn drop_expanded(&mut self, dir: &SessionId) {
        let filters = self.location.filters.clone();
        let mut updates = Vec::new();
        let mut old_children = Vec::new();
        {
            let Some(session) = self.location.session.as_mut() else {
                return;
            };
            let subtree = session.model.subtree(dir);
            session.model.collapse(dir);
            for gone in &subtree {
                if let Some(records) = session.displayed_children.remove(gone) {
                    old_children.extend(records.into_iter().map(|record| record.id));
                }
                updates.push(DataUpdate::Children {
                    dir: gone.clone(),
                    ids: None,
                });
            }

            let referenced = session.referenced_ids(&filters);
            let drops: Vec<SessionId> = old_children
                .into_iter()
                .filter(|id| !referenced.contains(id))
                .collect();
            if !drops.is_empty() {
                updates.push(DataUpdate::Drop(drops));
            }
        }
        for update in updates {
            self.send_data(update);
        }
    }

    /// Keeps only selected ids that still name an entry in the model or children.
    pub fn set_selection(&mut self, ids: &[SessionId]) -> Result<(), RuntimeError> {
        let session = self
            .location
            .session
            .as_ref()
            .ok_or_else(|| location_error("no Location_Session is open"))?;
        let mut seen = HashSet::new();
        let mut kept = Vec::new();
        for id in ids {
            if session.model.contains_session(id) && seen.insert(id.clone()) {
                kept.push(id.clone());
            }
        }
        self.location.selection = kept.clone();
        self.send_data(DataUpdate::Selection(kept));
        Ok(())
    }

    /// Replaces the hidden and name filters and recomputes Visible_Entries.
    pub fn set_filters(&mut self, filters: Filters) -> Result<(), RuntimeError> {
        if self.location.session.is_none() {
            return Err(location_error("no Location_Session is open"));
        }
        self.location.filters = filters;
        self.shared
            .ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .set_show_hidden(self.location.filters.show_hidden);
        let _ = self.refresh_visible();
        // R6.7: the hidden rule and name filter apply to child entries too.
        let expanded: Vec<SessionId> = self
            .location
            .session
            .as_ref()
            .map(|session| session.model.expanded().cloned().collect())
            .unwrap_or_default();
        for dir in expanded {
            self.refresh_children(&dir);
        }
        Ok(())
    }

    /// What a Session_Id names, for `host.open` and the frame.
    pub fn resolve(&self, id: &SessionId) -> Option<(VfsPath, Option<Entry>)> {
        let path = self
            .shared
            .ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .lookup(id)
            .map(|record| record.path.clone())?;
        let entry = self
            .location
            .session
            .as_ref()
            .and_then(|session| session.model.entry_by_session(id))
            .cloned();
        Some((path, entry))
    }

    /// Rebuilds Data from the current model, for the equivalence property.
    ///
    /// Exists only with the `test-hooks` feature.
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn test_resend_snapshot(&mut self) {
        if let Some(session) = self.location.session.as_ref() {
            let snapshot = session.snapshot(&self.location.filters, &self.location.selection);
            self.send_data(DataUpdate::Snapshot(Box::new(snapshot)));
        }
    }

    /// The offered views of the open Location_Session, score descending.
    pub fn offered_views(&self) -> Result<Vec<OfferedView>, RuntimeError> {
        let Some(session) = self.location.session.as_ref() else {
            return Err(location_error("no Location_Session is open"));
        };
        Ok(self.choice_for(session.id, &session.path).offered)
    }

    /// Makes `view` the Active_View and remembers it for this Location.
    pub fn choose_view(&mut self, view: &ViewAddress) -> Result<(), RuntimeError> {
        let offered = self.offered_views()?;
        if !offered.iter().any(|offered| &offered.address == view) {
            return Err(location_error("the view is not offered for this location"));
        }
        let plugin = view.plugin().clone();
        if self.location.active_plugin.as_ref() != Some(&plugin) {
            self.release_active();
            self.location.active_plugin = Some(plugin);
            self.send_snapshot();
        }
        self.location.active = Some(view.clone());
        if let Some(session) = self.location.session.as_ref() {
            self.location
                .memory
                .insert(session.path.clone(), view.clone());
        }
        Ok(())
    }

    /// Feeds one worker response back in.
    ///
    /// Replies for an ended Location_Session are ignored. When the last score
    /// arrives the Runtime chooses and reports `ViewChosen`.
    pub fn observe(&mut self, response: &Response) -> Vec<LocationEvent> {
        let Some(session_id) = self.location.session.as_ref().map(|session| session.id) else {
            return Vec::new();
        };

        match &response.result {
            Ok(Reply::Scored(report)) => {
                if report.session != session_id {
                    return Vec::new();
                }
                let complete = {
                    let Some(board) = self.location.board.as_mut() else {
                        return Vec::new();
                    };
                    if board.session() != session_id {
                        return Vec::new();
                    }
                    board.record(&response.plugin, report.scores.clone());
                    self.location.matches.remove(&response.plugin);
                    board.is_complete()
                };
                if complete { self.decide() } else { Vec::new() }
            }
            Ok(Reply::Reloaded) => self.rescore_plugin(&response.plugin),
            Err(_) => {
                let active = self.location.active_plugin.as_ref() == Some(&response.plugin);
                let complete = {
                    let Some(board) = self.location.board.as_mut() else {
                        return Vec::new();
                    };
                    if board.session() != session_id {
                        return Vec::new();
                    }
                    if board.is_pending(&response.plugin) {
                        board.fail(&response.plugin);
                        self.location.matches.remove(&response.plugin);
                        board.is_complete()
                    } else {
                        active && board.is_complete()
                    }
                };
                if complete { self.decide() } else { Vec::new() }
            }
            _ => Vec::new(),
        }
    }

    fn start_scoring(&mut self) -> Vec<LocationEvent> {
        let Some(session) = self.location.session.as_ref() else {
            return Vec::new();
        };
        let session_id = session.id;
        let request = MatchesRequest {
            session: session_id,
            location: session.location(),
            sample: session.sample.clone(),
        };
        let plugins: Vec<PluginId> = self
            .shared
            .views
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .cloned()
            .collect();

        let mut pending = BTreeSet::new();
        for plugin in plugins {
            if matches!(self.status(&plugin), LoadStatus::Loaded)
                && let Ok(seq) = self.send(&plugin, Request::Matches(request.clone()))
            {
                self.location.matches.insert(plugin.clone(), seq);
                pending.insert(plugin);
            }
        }
        self.location.board = Some(ScoreBoard::new(session_id, pending));
        if self
            .location
            .board
            .as_ref()
            .is_some_and(ScoreBoard::is_complete)
        {
            self.decide()
        } else {
            Vec::new()
        }
    }

    fn rescore_plugin(&mut self, plugin: &PluginId) -> Vec<LocationEvent> {
        let Some(session) = self.location.session.as_ref() else {
            return Vec::new();
        };
        if !self.location.sample_ready {
            return Vec::new();
        }
        let session_id = session.id;
        let request = MatchesRequest {
            session: session_id,
            location: session.location(),
            sample: session.sample.clone(),
        };
        let has_views = self
            .shared
            .views
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(plugin)
            .is_some_and(|views| !views.is_empty());

        let mut expected = false;
        if has_views
            && matches!(self.status(plugin), LoadStatus::Loaded)
            && let Ok(seq) = self.send(plugin, Request::Matches(request))
        {
            self.location.matches.insert(plugin.clone(), seq);
            if self
                .location
                .board
                .as_ref()
                .is_none_or(|board| board.session() != session_id)
            {
                self.location.board = Some(ScoreBoard::new(session_id, std::iter::empty()));
            }
            if let Some(board) = self.location.board.as_mut() {
                board.expect(plugin.clone());
            }
            expected = true;
        }

        if self.location.active_plugin.as_ref() == Some(plugin) {
            self.send_snapshot();
        }
        if !expected
            && self
                .location
                .board
                .as_ref()
                .is_some_and(ScoreBoard::is_complete)
        {
            return self.decide();
        }
        Vec::new()
    }

    fn decide(&mut self) -> Vec<LocationEvent> {
        let Some(session) = self.location.session.as_ref() else {
            return Vec::new();
        };
        let session_id = session.id;
        let path = session.path.clone();
        let mut choice = self.choice_for(session_id, &path);

        let memory_offered = self.location.memory.get(&path).is_some_and(|remembered| {
            choice
                .offered
                .iter()
                .any(|view| &view.address == remembered)
        });
        if !memory_offered
            && let Some(active) = self.location.active.clone()
            && choice.offered.iter().any(|view| view.address == active)
        {
            choice.active = Some(active);
        }

        let chosen_plugin = choice.active.as_ref().map(|view| view.plugin().clone());
        if chosen_plugin != self.location.active_plugin {
            if let Some(previous) = self.location.active_plugin.take() {
                let _ = self.send_message(&previous, Message::Data(DataUpdate::Release));
            }
            self.location.active_plugin = chosen_plugin;
            if self.location.active_plugin.is_some() {
                self.send_snapshot();
            }
        }
        self.location.active = choice.active.clone();
        vec![LocationEvent::ViewChosen(choice)]
    }

    fn choice_for(&self, session_id: LocationSessionId, path: &VfsPath) -> crate::view::ViewChoice {
        let registry = self.views();
        let statuses = self
            .shared
            .status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let scores = self
            .location
            .board
            .as_ref()
            .map(|board| board.scores().clone())
            .unwrap_or_default();
        let remembered = self.location.memory.get(path);
        choose(&registry, &statuses, &scores, remembered, session_id)
    }

    fn send_snapshot(&self) {
        let Some(plugin) = self.location.active_plugin.as_ref() else {
            return;
        };
        let Some(session) = self.location.session.as_ref() else {
            return;
        };
        if session.data_capped {
            // Data is withheld while the session is over the cap.
            let _ = self.send_message(plugin, Message::Data(DataUpdate::Release));
            return;
        }
        let snapshot = session.snapshot(&self.location.filters, &self.location.selection);
        let _ = self.send_message(
            plugin,
            Message::Data(DataUpdate::Snapshot(Box::new(snapshot))),
        );
    }

    fn refresh_visible(&mut self) -> Vec<LocationEvent> {
        // Compute Visible_Entries, send only the delta, then score once the sample is ready.
        let filters = self.location.filters.clone();
        let mut updates = Vec::new();
        let mut sample = None;
        let mut capped_now = false;
        let mut uncapped_now = false;
        let already_ready = self.location.sample_ready;
        {
            let Some(session) = self.location.session.as_mut() else {
                return Vec::new();
            };
            let new_records = session.visible_records(&filters);
            let new_ids: Vec<SessionId> = new_records.iter().map(|(id, _)| id.clone()).collect();
            let new_map: HashMap<SessionId, EntryRecord> = new_records.iter().cloned().collect();

            let over_cap = new_ids.len() > self.shared.data_entry_cap;
            if over_cap {
                if !session.data_capped {
                    session.data_capped = true;
                    capped_now = true;
                }
            } else if session.data_capped {
                // Back under the cap: a full snapshot rebuilds Data after the
                // borrow, instead of a delta built from withheld entries.
                session.data_capped = false;
                uncapped_now = true;
            } else {
                visible_delta(
                    session,
                    &filters,
                    &new_records,
                    new_ids.clone(),
                    &mut updates,
                );
            }

            session.displayed = new_ids;
            session.displayed_records = new_map;

            if !already_ready && (session.displayed.len() >= 200 || !session.loading) {
                sample =
                    Some(session.records(&session.displayed[..session.displayed.len().min(200)]));
            }
        }
        if capped_now {
            // Data is withheld past the cap; a diagnostic reports it, and the
            // visible notice is MOR-21's.
            if let Some(plugin) = self.location.active_plugin.clone() {
                record(
                    &self.shared,
                    &plugin,
                    Severity::Warning,
                    format!(
                        "the location has more than {} visible entries; data is withheld until it shrinks",
                        self.shared.data_entry_cap
                    ),
                );
            }
            updates.push(DataUpdate::Release);
        }
        updates.push(DataUpdate::Now(now_ms()));
        for update in updates {
            self.send_data(update);
        }
        if uncapped_now {
            self.send_snapshot();
        }
        if let Some(sample) = sample {
            self.location.sample_ready = true;
            if let Some(session) = self.location.session.as_mut() {
                session.sample = sample;
            }
            return self.start_scoring();
        }
        Vec::new()
    }

    fn refresh_children(&mut self, dir: &SessionId) {
        let filters = self.location.filters.clone();
        let mut updates = Vec::new();
        {
            let Some(session) = self.location.session.as_mut() else {
                return;
            };
            let records = session.child_records(dir, &filters);
            let old = session
                .displayed_children
                .get(dir)
                .cloned()
                .unwrap_or_default();
            let old_map: HashMap<SessionId, EntryRecord> = old
                .into_iter()
                .map(|record| (record.id.clone(), record))
                .collect();
            let upserts: Vec<EntryRecord> = records
                .iter()
                .filter(|(_, record)| old_map.get(&record.id) != Some(record))
                .map(|(_, record)| record.clone())
                .collect();
            if !upserts.is_empty() {
                updates.push(DataUpdate::Upsert(upserts));
            }
            let ids: Vec<SessionId> = records.iter().map(|(id, _)| id.clone()).collect();
            updates.push(DataUpdate::Children {
                dir: dir.clone(),
                ids: Some(ids),
            });
            session.displayed_children.insert(
                dir.clone(),
                records.into_iter().map(|(_, record)| record).collect(),
            );
        }
        for update in updates {
            self.send_data(update);
        }
    }

    fn prune_selection(&mut self) {
        let Some(session) = self.location.session.as_ref() else {
            return;
        };
        let kept: Vec<SessionId> = self
            .location
            .selection
            .iter()
            .filter(|id| session.model.contains_session(id))
            .cloned()
            .collect();
        if kept != self.location.selection {
            self.location.selection = kept.clone();
            self.send_data(DataUpdate::Selection(kept));
        }
    }

    fn release_active(&mut self) {
        if let Some(plugin) = self.location.active_plugin.take() {
            let _ = self.send_message(&plugin, Message::Data(DataUpdate::Release));
        }
    }

    pub(crate) fn send_data(&self, update: DataUpdate) {
        if let Some(plugin) = &self.location.active_plugin {
            let _ = self.send_message(plugin, Message::Data(update));
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn location_error(message: impl Into<String>) -> RuntimeError {
    RuntimeError::Protocol {
        plugin: PluginId::from_validated("runtime".to_owned()),
        message: message.into(),
    }
}
