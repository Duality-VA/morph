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
use crate::diagnostics::{Diagnostic, Severity};
use crate::error::RuntimeError;
use crate::instance::{InstancePhase, InstanceState, RenderedAnswer, ViewInstanceId};
use crate::manifest::PluginId;
use crate::model::{EntryModel, Filters};
use crate::projection::{EntryRecord, project};
use crate::protocol::{
    InitRequest, MatchesRequest, Message, RenderRequest, Reply, Request, Response, Seq,
    StateChange, UpdateRequest,
};
use crate::runtime::{LoadStatus, Runtime, protocol, record};
use crate::scrape::ScrapeProgress;
use crate::session::{LocationSessionId, SessionId};

/// The live entries of the open Location_Session, as the Shell sees them.
///
/// `location` holds every live entry of the Location in model order, and
/// `children` holds one `(folder, children)` group per expanded folder in page
/// order. Both include hidden entries and have no Filters applied, because the
/// Application applies the hidden and name-filter rules itself (`view.md` 6.1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocationEntries {
    /// Every live entry of the Location, in model order.
    pub location: Vec<(SessionId, Entry)>,
    /// One `(folder, children)` group per expanded folder, children in page order.
    pub children: Vec<(SessionId, Vec<(SessionId, Entry)>)>,
}

use crate::view::{OfferedView, ViewAddress, ViewInfo};
use view_model::value::FieldSet;

/// What one Preview_Worker needs from the open Location_Session.
#[derive(Clone)]
pub(crate) struct PreviewInputs {
    pub(crate) session: LocationSessionId,
    pub(crate) location: LocationSnapshot,
    pub(crate) sample: Vec<EntryRecord>,
    pub(crate) snapshot: Box<DataSnapshot>,
    pub(crate) entries: Vec<(SessionId, EntryRecord)>,
}

/// What a Caller call reported about the open Location_Session.
#[non_exhaustive]
#[derive(Debug)]
pub enum LocationEvent {
    /// Every registered view has a score; the choice below is current.
    ViewChosen(crate::view::ViewChoice),
    /// A Draft_Plugin finished loading (Requirement 12.1).
    DraftLoaded {
        /// The plugin whose draft loaded.
        plugin: PluginId,
        /// Its views, or why the load failed.
        result: Result<Vec<ViewInfo>, RuntimeError>,
        /// The draft's diagnostics.
        diagnostics: Vec<Diagnostic>,
    },
    /// A Preview_Worker finished (Requirement 12.7).
    PreviewDone {
        /// The job's ticket.
        ticket: crate::preview::PreviewTicket,
        /// What the job produced.
        outcome: crate::preview::PreviewOutcome,
    },
    /// A View_Instance produced a ViewNode.
    Rendered(RenderedView),
    /// A View_Instance failed.
    ViewFailed(FailedView),
    /// A Host_Action asked to open one entry.
    OpenRequested {
        /// The session the action belongs to.
        session: LocationSessionId,
        /// The instance it came from.
        instance: ViewInstanceId,
        /// The entry's Session_Id.
        id: SessionId,
    },
    /// A Uri_Action was pressed (Requirement 37.2).
    OpenUriRequested {
        /// The session the action belongs to.
        session: LocationSessionId,
        /// The instance it came from.
        instance: ViewInstanceId,
        /// The plugin that owns the view.
        plugin: PluginId,
        /// The URI the plugin built.
        uri: String,
    },
    /// An Open_With_Action was pressed (Requirement 49.2).
    OpenWithRequested {
        /// The session the action belongs to.
        session: LocationSessionId,
        /// The instance it came from.
        instance: ViewInstanceId,
        /// The plugin that owns the view.
        plugin: PluginId,
        /// The entry to open.
        id: SessionId,
        /// The role the user's application fills.
        role: view_model::action::Role,
    },
    /// `host.select` or `set_selection` replaced the selection.
    SelectionChanged {
        /// The session the selection belongs to.
        session: LocationSessionId,
        /// The instance that caused it, when there is one.
        instance: Option<ViewInstanceId>,
        /// The kept ids.
        ids: Vec<SessionId>,
    },
    /// Scrape progress changed.
    ScrapeProgress {
        /// The session.
        session: LocationSessionId,
        /// The instance.
        instance: ViewInstanceId,
        /// The new progress.
        progress: ScrapeProgress,
    },
    /// One batch of validated fields.
    Fields {
        /// The session.
        session: LocationSessionId,
        /// The instance.
        instance: ViewInstanceId,
        /// One set per entry, in batch order.
        entries: Vec<(SessionId, FieldSet)>,
    },
    /// A plugin added with [`Runtime::add_plugin`] finished loading.
    ///
    /// The Shell uses this to report the Plugin_Install result and its next
    /// tool result. When the load succeeded and a Location_Session is open, the
    /// following [`LocationEvent::ViewChosen`] carries the expanded offered
    /// list; the active view is unchanged (`plugin.md` §13).
    PluginAdded {
        /// The plugin that was added.
        plugin: PluginId,
        /// Its registered views, or the load error.
        result: Result<Vec<ViewInfo>, RuntimeError>,
        /// The plugin's diagnostics after the load.
        diagnostics: Vec<Diagnostic>,
    },
    /// Data became withheld.
    DataWithheld {
        /// The session.
        session: LocationSessionId,
        /// The current instance, when there is one.
        instance: Option<ViewInstanceId>,
        /// Visible entries.
        visible: usize,
        /// The cap in force.
        cap: usize,
    },
    /// Data is available again.
    DataRestored {
        /// The session.
        session: LocationSessionId,
        /// The current instance, when there is one.
        instance: Option<ViewInstanceId>,
        /// Visible entries.
        visible: usize,
    },
}

/// One rendered ViewNode.
#[derive(Clone, Debug)]
pub struct RenderedView {
    /// The session.
    pub session: LocationSessionId,
    /// The instance.
    pub instance: ViewInstanceId,
    /// The view address.
    pub address: ViewAddress,
    /// The Render_Id the node belongs to.
    pub render_id: Seq,
    /// The converted tree.
    pub node: view_model::node::ViewNode,
}

/// One failed View_Instance.
#[derive(Clone, Debug)]
pub struct FailedView {
    /// The session.
    pub session: LocationSessionId,
    /// The instance.
    pub instance: ViewInstanceId,
    /// The view address.
    pub address: ViewAddress,
    /// The failing phase.
    pub phase: crate::budget::Phase,
    /// One line, at most 256 bytes.
    pub reason: String,
}

/// The request a pending Sequence_Number stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PendingKind {
    Init,
    Render,
    Update,
    Scrape,
}

/// One outstanding request of a View_Instance.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pending {
    pub(crate) instance: ViewInstanceId,
    pub(crate) kind: PendingKind,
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
    pub(crate) matches: BTreeMap<PluginId, Seq>,
    /// The one View_Instance of the open session.
    pub(crate) instance: Option<InstanceState>,
    /// Whether Data_Withheld holds (Requirement 25.4).
    pub(crate) withheld: bool,
    /// Whether a DataWithheld start event has been reported.
    pub(crate) withheld_reported: bool,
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
    /// `run` calls made by every Scrape_Job of this Location_Session (R21.4).
    scrape_runs: u32,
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
            scrape_runs: 0,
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
            fields: std::collections::BTreeMap::new(),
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
        self.end_instance();
        self.release_active();
        self.location.active = None;
        self.location.sample_ready = false;
        self.location.selection.clear();
        self.location.filters.name.clear();
        self.location.board = None;
        self.location.matches.clear();
        // A fresh Location_Session starts with Data available, whatever the
        // previous session's cap state was (B4).
        self.location.withheld = false;
        self.location.withheld_reported = false;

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
        self.end_instance();
        self.release_active();
        self.location.active = None;
        self.location.sample_ready = false;
        self.location.selection.clear();
        self.location.board = None;
        self.location.matches.clear();
        self.location.withheld = false;
        self.location.withheld_reported = false;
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
                    let id = ids.entry_id(&entry, 1);
                    session.model.upsert(id, entry);
                }
            }
            if page.next_cursor.is_none() {
                session.loading = false;
            }
            session.loading
        };

        let events = self.refresh_visible();
        self.sync_scrape();
        if !loading {
            self.send_data(DataUpdate::Loading(false));
        }
        // R6.2: a page applied is a Data change.
        self.request_render(false);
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
            // R6.2: the rescan cleared Data, which is a Data change.
            self.request_render(false);
            return Ok(Vec::new());
        }

        // Delete-on-death: everything filed under an id that died — a Removed
        // entry, or the old id of a Renamed one — goes with it, so no child id
        // outlives the folder that issued it.
        {
            let mut ids = self
                .shared
                .ids
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for id in &dead {
                if let Some(path) = ids.lookup(id).map(|record| record.path.clone()) {
                    ids.forget_below(&path);
                }
            }
        }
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

        if let ChangeEvent::Modified { entry } = &event {
            let id = self
                .shared
                .ids
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .entry_id(entry, 1);
            if let Some(state) = self.location.instance.as_mut()
                && let Some(job) = state.scrape.as_mut()
            {
                job.rescrape(id);
            }
        }
        self.prune_selection();
        let events = self.refresh_visible();
        self.sync_scrape();
        // R6.2: a watch event applied is a Data change.
        self.request_render(false);
        Ok(events)
    }

    /// Adds one child page for an expanded folder.
    pub fn add_child_page(
        &mut self,
        dir: &SessionId,
        page: DirectoryPage,
    ) -> Result<Vec<LocationEvent>, RuntimeError> {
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
                    let id = ids.entry_id(&entry, depth);
                    (id, entry)
                })
                .collect();
            session.model.add_children(dir, entries);
        }

        self.refresh_children(dir);
        self.sync_scrape();
        // R6.2: a child page applied is a Data change.
        self.request_render(false);
        Ok(Vec::new())
    }

    /// Removes `dir` and every folder expanded under it from Data.
    pub fn collapse(&mut self, dir: &SessionId) -> Result<Vec<LocationEvent>, RuntimeError> {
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
        self.sync_scrape();
        // R6.2: a collapse changes Data.
        self.request_render(false);
        Ok(Vec::new())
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
    pub fn set_selection(&mut self, ids: &[SessionId]) -> Result<Vec<LocationEvent>, RuntimeError> {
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
        self.send_data(DataUpdate::Selection(kept.clone()));
        let instance = self.location.instance.as_ref().map(|instance| instance.id);
        let events = vec![LocationEvent::SelectionChanged {
            session: session.id,
            instance,
            ids: kept,
        }];
        self.request_render(false);
        Ok(events)
    }

    /// Replaces the hidden and name filters and recomputes Visible_Entries.
    pub fn set_filters(&mut self, filters: Filters) -> Result<Vec<LocationEvent>, RuntimeError> {
        if self.location.session.is_none() {
            return Err(location_error("no Location_Session is open"));
        }
        self.location.filters = filters;
        self.shared
            .ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .set_show_hidden(self.location.filters.show_hidden);
        let mut events = self.refresh_visible();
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
        self.sync_scrape();
        // R6.2: a filter change is a Data change.
        self.request_render(false);
        Ok(std::mem::take(&mut events))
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
            let mut snapshot = session.snapshot(&self.location.filters, &self.location.selection);
            if let Some(instance) = self.location.instance.as_ref() {
                snapshot.fields = instance
                    .fields
                    .iter()
                    .map(|(id, fields)| (id.clone(), fields.clone()))
                    .collect();
            }
            self.send_data(DataUpdate::Snapshot(Box::new(snapshot)));
        }
    }

    /// Every live entry of the open Location_Session, hidden entries included.
    ///
    /// The Shell uses this to fill the template's `Entry_Store` and to map an
    /// engine `EntryId` back to the `Session_Id` the Plugin_Host issued for it.
    ///
    /// # Errors
    ///
    /// Returns `RuntimeError::Protocol` with "no Location_Session is open" when
    /// no Location is open, as [`Runtime::offered_views`] does.
    pub fn entries(&self) -> Result<LocationEntries, RuntimeError> {
        let Some(session) = self.location.session.as_ref() else {
            return Err(location_error("no Location_Session is open"));
        };
        Ok(LocationEntries {
            location: session.model.location_entries().collect(),
            children: session.model.child_groups().collect(),
        })
    }

    /// The views offered for the open Location, in score order.
    pub fn offered_views(&self) -> Result<Vec<OfferedView>, RuntimeError> {
        let Some(session) = self.location.session.as_ref() else {
            return Err(location_error("no Location_Session is open"));
        };
        Ok(self.choice_for(session.id, &session.path).offered)
    }

    /// Makes `view` the Active_View and remembers it for this Location.
    pub fn choose_view(&mut self, view: &ViewAddress) -> Result<Vec<LocationEvent>, RuntimeError> {
        let offered = self.offered_views()?;
        if !offered.iter().any(|offered| &offered.address == view) {
            return Err(location_error("the view is not offered for this location"));
        }
        if self.location.active.as_ref() == Some(view) {
            return Ok(Vec::new());
        }
        let plugin = view.plugin().clone();
        self.end_instance();
        if self.location.active_plugin.as_ref() != Some(&plugin) {
            self.release_active();
            self.location.active_plugin = Some(plugin);
            self.send_snapshot();
        } else {
            self.send_data(DataUpdate::ClearFields);
        }
        self.location.active = Some(view.clone());
        if let Some(session) = self.location.session.as_ref() {
            self.location
                .memory
                .insert(session.path.clone(), view.clone());
        }
        Ok(self.activate_instance())
    }

    /// Feeds one worker response back in.
    ///
    /// Replies for an ended Location_Session or View_Instance are ignored, and
    /// so is every reply from a worker generation that was replaced at runtime.
    pub fn observe(&mut self, response: &Response) -> Vec<LocationEvent> {
        if self.response_is_stale(&response.plugin, response.slot, response.seq) {
            return Vec::new();
        }
        if self.take_addition(&response.plugin, response.seq) {
            return self.report_plugin_added(response);
        }
        if response.slot == crate::protocol::Slot::Draft
            && self.take_draft_addition(&response.plugin, response.seq)
        {
            return self.report_draft_loaded(response);
        }
        if response.slot == crate::protocol::Slot::Preview {
            return self.handle_preview_response(response);
        }

        let Some(session_id) = self.location.session.as_ref().map(|session| session.id) else {
            return Vec::new();
        };

        let pending = self
            .pending
            .remove(&(response.plugin.clone(), response.seq));
        if let Some(pending) = pending
            && self
                .location
                .instance
                .as_ref()
                .is_none_or(|instance| instance.id != pending.instance)
        {
            // The instance ended; its answer is discarded silently (R6.8).
            return Vec::new();
        }

        // R8.3: once the instance is a Failed_Instance, every in-flight
        // success answer is discarded — reported, applied and cached never.
        if pending.is_some()
            && self
                .location
                .instance
                .as_ref()
                .is_some_and(|instance| instance.is_failed())
            && matches!(
                response.result,
                Ok(Reply::Rendered { .. })
                    | Ok(Reply::Updated { .. })
                    | Ok(Reply::Initialised { .. })
                    | Ok(Reply::Scraped(_))
            )
        {
            return Vec::new();
        }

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
            Ok(Reply::Reloaded) => {
                self.reloads.remove(&response.plugin);
                self.rescore_plugin(&response.plugin)
            }
            Ok(Reply::Initialised { instance }) => {
                let mut events = Vec::new();
                if let Some(state) = self.location.instance.as_mut()
                    && state.id == *instance
                {
                    state.phase = InstancePhase::Ready;
                }
                events.extend(self.request_render(true));
                events
            }
            Ok(Reply::Rendered { instance, node }) => {
                let mut events = Vec::new();
                let address = match self.location.instance.as_ref() {
                    Some(state) if state.id == *instance => state.address.clone(),
                    _ => return Vec::new(),
                };
                let answer = self
                    .location
                    .instance
                    .as_mut()
                    .map(|state| state.render.rendered(response.seq))
                    .unwrap_or(RenderedAnswer::Discard);
                if let RenderedAnswer::Report { send_next, first } = answer {
                    if let Some(state) = self.location.instance.as_mut()
                        && state.id == *instance
                    {
                        state.last_node = Some(node.clone());
                    }
                    events.push(LocationEvent::Rendered(RenderedView {
                        session: session_id,
                        instance: *instance,
                        address,
                        render_id: response.seq,
                        node: node.clone(),
                    }));
                    if first {
                        self.start_scrape(*instance);
                    }
                    if send_next {
                        events.extend(self.request_render(true));
                    }
                }
                self.pump_scrape();
                events
            }
            Ok(Reply::Updated { instance, state }) => {
                if let Some(live) = self.location.instance.as_mut()
                    && live.id == *instance
                {
                    live.updates_outstanding = live.updates_outstanding.saturating_sub(1);
                }
                let events = if matches!(state, StateChange::Replaced | StateChange::Kept) {
                    self.request_render(false)
                } else {
                    Vec::new()
                };
                self.pump_scrape();
                events
            }
            Ok(Reply::Scraped(report)) => self.apply_scrape_report(report),
            Ok(Reply::Skipped { .. }) => {
                if let Some(pending) = pending
                    && pending.kind == PendingKind::Update
                    && let Some(live) = self.location.instance.as_mut()
                    && live.id == pending.instance
                {
                    live.updates_outstanding = live.updates_outstanding.saturating_sub(1);
                }
                Vec::new()
            }
            Ok(_) => Vec::new(),
            Err(error) => {
                let Some(pending) = pending else {
                    if self.reloads.get(&response.plugin) == Some(&response.seq) {
                        self.reloads.remove(&response.plugin);
                        if matches!(self.status(&response.plugin), LoadStatus::Failed { .. }) {
                            if self.location.active_plugin.as_ref() == Some(&response.plugin) {
                                self.end_instance();
                                self.location.active = None;
                            }
                            return Vec::new();
                        }
                    }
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
                    return if complete { self.decide() } else { Vec::new() };
                };
                if pending.kind == PendingKind::Scrape {
                    return Vec::new();
                }
                if pending.kind == PendingKind::Update
                    && let Some(live) = self.location.instance.as_mut()
                    && live.id == pending.instance
                {
                    live.updates_outstanding = live.updates_outstanding.saturating_sub(1);
                }
                self.fail_instance(error, pending.kind)
            }
        }
    }

    /// Reports one runtime-added plugin's load result and rescores the open Location.
    ///
    /// On success the registered views are returned and, when the open
    /// Location_Session already has its sample, `matches` runs for the new
    /// plugin. Its `Scored` reply later produces the ordinary `ViewChosen`
    /// event through [`Runtime::decide`], with the current active view kept.
    fn report_plugin_added(&mut self, response: &Response) -> Vec<LocationEvent> {
        let plugin = response.plugin.clone();
        let result = match &response.result {
            Ok(Reply::Loaded) => Ok(self.plugin_views(&plugin)),
            Ok(_) => Err(protocol(
                &plugin,
                "the Load request answered with an unexpected reply",
            )),
            Err(error) => Err(error.clone()),
        };
        let success = result.is_ok();
        let diagnostics = self.diagnostics(&plugin).unwrap_or_default();
        let mut events = vec![LocationEvent::PluginAdded {
            plugin: plugin.clone(),
            result,
            diagnostics,
        }];
        if success {
            events.extend(self.rescore_plugin(&plugin));
        }
        events
    }

    /// The inputs a Preview_Worker needs, when a Location_Session is open.
    pub(crate) fn preview_inputs(&self) -> Option<PreviewInputs> {
        let session = self.location.session.as_ref()?;
        let snapshot = session.snapshot(&self.location.filters, &self.location.selection);
        let mut entries: Vec<(SessionId, EntryRecord)> = session
            .visible_records(&self.location.filters)
            .into_iter()
            .take(crate::preview::MAX_ENTRIES + 1)
            .collect();
        if entries.is_empty() {
            entries = Vec::new();
        }
        Some(PreviewInputs {
            session: session.id,
            location: session.location(),
            sample: session.sample.clone(),
            snapshot: Box::new(snapshot),
            entries,
        })
    }

    /// Reports one Draft_Plugin's load result and rescores the open Location.
    fn report_draft_loaded(&mut self, response: &Response) -> Vec<LocationEvent> {
        let plugin = response.plugin.clone();
        let result = match &response.result {
            Ok(Reply::Loaded) => Ok(self.plugin_views(&plugin)),
            Ok(_) => Err(protocol(
                &plugin,
                "the draft Load request answered with an unexpected reply",
            )),
            Err(error) => Err(error.clone()),
        };
        let diagnostics = self.diagnostics(&plugin).unwrap_or_default();
        let mut events = vec![LocationEvent::DraftLoaded {
            plugin: plugin.clone(),
            result,
            diagnostics,
        }];
        events.extend(self.rescore_plugin(&plugin));
        events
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
                && let Ok(seq) = self.send_routed(&plugin, Request::Matches(request.clone()))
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

    pub(crate) fn rescore_plugin(&mut self, plugin: &PluginId) -> Vec<LocationEvent> {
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
            && let Ok(seq) = self.send_routed(plugin, Request::Matches(request))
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

    pub(crate) fn decide(&mut self) -> Vec<LocationEvent> {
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
        let mut events = vec![LocationEvent::ViewChosen(choice)];
        events.extend(self.activate_instance());
        events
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
        let mut snapshot = snapshot;
        if let Some(instance) = self.location.instance.as_ref() {
            snapshot.fields = instance
                .fields
                .iter()
                .map(|(id, fields)| (id.clone(), fields.clone()))
                .collect();
        }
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
        let visible_count;
        let already_ready = self.location.sample_ready;
        {
            let Some(session) = self.location.session.as_mut() else {
                return Vec::new();
            };
            let new_records = session.visible_records(&filters);
            let new_ids: Vec<SessionId> = new_records.iter().map(|(id, _)| id.clone()).collect();
            let new_map: HashMap<SessionId, EntryRecord> = new_records.iter().cloned().collect();

            visible_count = new_ids.len();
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
        let session_id = self.location.session.as_ref().map(|session| session.id);
        let instance = self.location.instance.as_ref().map(|instance| instance.id);
        let mut events = Vec::new();
        if capped_now {
            self.location.withheld = true;
            if !self.location.withheld_reported {
                self.location.withheld_reported = true;
                if let Some(session) = session_id {
                    events.push(LocationEvent::DataWithheld {
                        session,
                        instance,
                        visible: visible_count,
                        cap: self.shared.data_entry_cap,
                    });
                }
            }
            // The phase is left alone (B5): a Failed instance stays failed, so
            // a later restore cannot resurrect it, and a Ready instance keeps
            // its completed init, so R25.8 restores it with `Render` only.
            // Every request path already refuses to run while
            // `self.location.withheld` holds, so no `Waiting` phase is needed.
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
            self.location.withheld = false;
            self.location.withheld_reported = false;
            if let Some(session) = session_id {
                events.push(LocationEvent::DataRestored {
                    session,
                    instance,
                    visible: visible_count,
                });
            }
            self.send_snapshot();
            let restore = match self.location.instance.as_ref().map(|state| state.phase) {
                Some(InstancePhase::Waiting) | Some(InstancePhase::Initialising) => Some(true),
                Some(InstancePhase::Ready) => Some(false),
                _ => None,
            };
            let id = self.location.instance.as_ref().map(|state| state.id);
            if let (Some(id), Some(needs_init)) = (id, restore) {
                if needs_init {
                    if let Some(state) = self.location.instance.as_mut() {
                        state.phase = InstancePhase::Initialising;
                    }
                    self.send_init(id);
                } else {
                    events.extend(self.request_render(true));
                }
            }
        }
        if let Some(sample) = sample {
            self.location.sample_ready = true;
            if let Some(session) = self.location.session.as_mut() {
                session.sample = sample;
            }
            events.extend(self.start_scoring());
        }
        events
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

impl Runtime {
    /// The open session's id.
    pub(crate) fn session_id(&self) -> Option<LocationSessionId> {
        self.location.session.as_ref().map(|session| session.id)
    }

    /// The active plugin's id.
    pub(crate) fn active_plugin_id(&self) -> Option<PluginId> {
        self.location.active_plugin.clone()
    }

    /// Whether `id` names an entry of the open session.
    pub(crate) fn session_contains_id(&self, id: &SessionId) -> bool {
        self.location
            .session
            .as_ref()
            .is_some_and(|session| session.model.contains_session(id))
    }

    /// Whether `id` is the open folder's own id, the one `ctx.location.id`
    /// carries. It is not an entry of the listing, so `session_contains_id`
    /// does not know it, but `host.open_with` accepts it so a view can open
    /// the folder it is showing in an application.
    pub(crate) fn is_location_id(&self, id: &SessionId) -> bool {
        self.location
            .session
            .as_ref()
            .is_some_and(|session| &session.location_id == id)
    }

    /// Whether `id` names a hidden entry while the toggle is off.
    pub(crate) fn hidden_id(&self, id: &SessionId) -> bool {
        let ids = self
            .shared
            .ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        ids.lookup(id)
            .is_some_and(|record| record.hidden && !ids.show_hidden())
    }

    /// Ends the current View_Instance and releases its state.
    pub(crate) fn end_instance(&mut self) {
        let Some(instance) = self.location.instance.take() else {
            return;
        };
        if let Some(plugin) = self.location.active_plugin.clone() {
            let _ = self.send_message(&plugin, Message::EndInstance(instance.id));
        }
        self.shared
            .live_instance
            .store(0, std::sync::atomic::Ordering::SeqCst);
        self.pending
            .retain(|_, pending| pending.instance != instance.id);
    }

    /// Starts a View_Instance for the Active_View and sends `Init`.
    pub(crate) fn activate_instance(&mut self) -> Vec<LocationEvent> {
        self.end_instance();
        let Some(view) = self.location.active.clone() else {
            return Vec::new();
        };
        let plugin = view.plugin().clone();
        if self.status(&plugin) != LoadStatus::Loaded {
            return Vec::new();
        }
        let Some(session) = self.location.session.as_ref() else {
            return Vec::new();
        };
        let session_id = session.id;
        let has_scraper = self.has_scraper(&view);
        let id = self.instances.issue();
        let instance =
            InstanceState::new(id, view, session_id, self.location.withheld, has_scraper);
        self.location.instance = Some(instance);
        self.shared
            .live_instance
            .store(id.get(), std::sync::atomic::Ordering::SeqCst);
        self.send_snapshot();
        let progress = self
            .location
            .instance
            .as_ref()
            .and_then(|instance| instance.scrape.as_ref())
            .map(crate::scrape::ScrapeJob::progress);
        self.send_data(DataUpdate::Scrape(progress));
        if !self.location.withheld {
            self.send_init(id);
        }
        Vec::new()
    }

    fn has_scraper(&self, view: &ViewAddress) -> bool {
        self.shared
            .scrapers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(view)
    }

    fn send_init(&mut self, id: ViewInstanceId) {
        let Some(instance) = self.location.instance.as_ref() else {
            return;
        };
        if instance.id != id {
            return;
        }
        let address = instance.address.clone();
        let plugin = address.plugin().clone();
        let Some(session) = self.location.session.as_ref() else {
            return;
        };
        let request = InitRequest {
            instance: id,
            address,
            location: session.location(),
            sample: session.sample.clone(),
        };
        if let Ok(seq) = self.send_routed(&plugin, Request::Init(request)) {
            self.pending.insert(
                (plugin, seq),
                Pending {
                    instance: id,
                    kind: PendingKind::Init,
                },
            );
        }
    }

    /// Sends a Render when one is due; `force` bypasses the dirty check.
    pub(crate) fn request_render(&mut self, force: bool) -> Vec<LocationEvent> {
        let Some(instance) = self.location.instance.as_mut() else {
            return Vec::new();
        };
        if !instance.is_ready() || self.location.withheld {
            return Vec::new();
        }
        if !force && !instance.render.on_change() {
            return Vec::new();
        }
        let id = instance.id;
        let plugin = instance.address.plugin().clone();
        let seq = match self.send_routed(&plugin, Request::Render(RenderRequest { instance: id })) {
            Ok(seq) => seq,
            Err(_) => return Vec::new(),
        };
        if let Some(instance) = self.location.instance.as_mut() {
            instance.render.sent(seq);
        }
        self.pending.insert(
            (plugin, seq),
            Pending {
                instance: id,
                kind: PendingKind::Render,
            },
        );
        Vec::new()
    }

    fn fail_instance(&mut self, error: &RuntimeError, kind: PendingKind) -> Vec<LocationEvent> {
        let Some(instance) = self.location.instance.as_mut() else {
            return Vec::new();
        };
        if instance.is_failed() {
            return Vec::new();
        }
        let phase = match kind {
            PendingKind::Init => crate::budget::Phase::Init,
            PendingKind::Update => crate::budget::Phase::Update,
            _ => crate::budget::Phase::Render,
        };
        let reason = first_line(&error.to_string());
        instance.fail();
        let id = instance.id;
        let address = instance.address.clone();
        let session = instance.session;
        // R8.2 records exactly one error Diagnostic for the failure, and the
        // Worker records it — with the Lua traceback — when it answers the
        // failing Request. The Runtime must not record a second one.
        vec![LocationEvent::ViewFailed(FailedView {
            session,
            instance: id,
            address,
            phase,
            reason,
        })]
    }

    /// Writes one scrape batch's results back.
    fn apply_scrape_report(&mut self, report: &crate::scrape::ScrapeReport) -> Vec<LocationEvent> {
        let (session, id, was_stopped) = {
            let Some(instance) = self.location.instance.as_ref() else {
                return Vec::new();
            };
            if instance.id != report.instance || instance.is_failed() {
                return Vec::new();
            }
            let was_stopped = instance.scrape.as_ref().and_then(|job| job.stopped());
            (instance.session, instance.id, was_stopped)
        };
        let runs = report.runs;
        let report_stopped = report.stopped;
        let mut fields_update = Vec::new();
        let mut reported = Vec::new();
        let spec = self
            .location
            .instance
            .as_ref()
            .map(|instance| instance.address.clone())
            .and_then(|view| {
                self.shared
                    .scrapers
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(&view)
                    .cloned()
            });
        let view = self
            .location
            .instance
            .as_ref()
            .map(|instance| instance.address.clone());
        {
            let Some(instance) = self.location.instance.as_mut() else {
                return Vec::new();
            };
            if instance.id != report.instance || instance.is_failed() {
                return Vec::new();
            }
            let Some(job) = instance.scrape.as_mut() else {
                return Vec::new();
            };
            job.apply(&report.results, runs, report_stopped);
            for result in &report.results {
                match &result.outcome {
                    crate::scrape::ScrapeOutcome::Settled(fields) => {
                        // Kept for every settled entry, in Data or not, so the
                        // next Snapshot carries them (R20.9, design S12).
                        instance.fields.insert(result.id.clone(), fields.clone());
                    }
                    crate::scrape::ScrapeOutcome::Failed => {
                        instance.fields.remove(&result.id);
                    }
                    _ => {}
                }
                let settled = match &result.outcome {
                    crate::scrape::ScrapeOutcome::Settled(fields) => Some(fields),
                    _ => None,
                };
                if let Some(fields) = settled {
                    if let (Some(spec), Some(view)) = (spec.as_ref(), view.as_ref()) {
                        let ids = self
                            .shared
                            .ids
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        let engine = ids.engine_id(&result.id).cloned();
                        if let Some(engine) = engine {
                            let key = crate::scrape::cache::CacheKey::new(
                                view.clone(),
                                engine,
                                result.record.size,
                                result.record.modified,
                                spec,
                            );
                            self.scrape_cache.store(key, fields, &ids);
                        }
                    }
                    if result.in_data {
                        fields_update.push((result.id.clone(), fields.clone()));
                        let mut owned = view_model::value::FieldSet::new();
                        for (name, value) in fields {
                            owned.insert(name.clone(), value.to_field_value());
                        }
                        reported.push((result.id.clone(), owned));
                    }
                }
            }
        }
        // R21.4: the 5,000-`run` cap counts every Scrape_Job of this
        // Location_Session, not just the current View_Instance.
        let runs_left = {
            let Some(session) = self.location.session.as_mut() else {
                return Vec::new();
            };
            session.scrape_runs = session
                .scrape_runs
                .saturating_add(runs)
                .min(self.shared.scrape_run_limit);
            self.shared
                .scrape_run_limit
                .saturating_sub(session.scrape_runs)
        };
        // A session whose budget is exhausted stops this job too, before the
        // progress below is read, so the stop reaches `data.scrape` (R21.5).
        if runs_left == 0
            && let Some(job) = self.live_job()
            && job.stopped().is_none()
        {
            job.stop(crate::scrape::ScrapeStop::Limit);
        }
        let progress = self
            .location
            .instance
            .as_ref()
            .and_then(|instance| instance.scrape.as_ref())
            .map(crate::scrape::ScrapeJob::progress);
        let Some(progress) = progress else {
            return Vec::new();
        };
        // A newly stopped job records its stop exactly once (R21.3, R21.4).
        let now_stopped = progress.stopped;
        if was_stopped.is_none()
            && let Some(reason) = now_stopped
        {
            self.record_scrape_stop(reason);
        }
        let mut events = Vec::new();
        if !fields_update.is_empty() {
            self.send_data(DataUpdate::Fields(fields_update));
            events.push(LocationEvent::Fields {
                session,
                instance: id,
                entries: reported,
            });
        }
        self.send_data(DataUpdate::Scrape(Some(progress)));
        events.push(LocationEvent::ScrapeProgress {
            session,
            instance: id,
            progress,
        });
        events.extend(self.request_render(false));
        self.pump_scrape();
        events
    }

    /// The scrape job of the live instance, mutably.
    fn live_job(&mut self) -> Option<&mut crate::scrape::ScrapeJob> {
        self.location.instance.as_mut()?.scrape.as_mut()
    }

    /// Records the one stop diagnostic of a Scrape_Job (R21.3 error, R21.4
    /// warning), naming the View_Address.
    fn record_scrape_stop(&mut self, reason: crate::scrape::ScrapeStop) {
        let Some(plugin) = self.location.active_plugin.clone() else {
            return;
        };
        let Some(view) = self
            .location
            .instance
            .as_ref()
            .map(|instance| instance.address.clone())
        else {
            return;
        };
        let (severity, message) = match reason {
            crate::scrape::ScrapeStop::Failures => (
                Severity::Error,
                "the scrape job stopped after 20 consecutive `run` failures".to_owned(),
            ),
            crate::scrape::ScrapeStop::Limit => (
                Severity::Warning,
                format!(
                    "the scrape job stopped after {} `run` calls in this Location_Session",
                    self.shared.scrape_run_limit
                ),
            ),
        };
        let diagnostic = Diagnostic::for_plugin(
            &plugin,
            Some(crate::budget::Phase::ScrapeRun),
            severity,
            message,
        )
        .with_view(view.view().as_str());
        self.shared
            .diagnostics
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .record(&plugin, diagnostic);
    }

    /// Starts scraping for one instance after its first ViewNode (R19.1).
    fn start_scrape(&mut self, instance: ViewInstanceId) {
        let Some(session) = self.location.session.as_ref() else {
            return;
        };
        let entries = session.displayed.clone();
        let mut children = Vec::new();
        for dir in session.model.expanded() {
            children.extend(
                session
                    .model
                    .visible_children(dir, &self.location.filters.matcher()),
            );
        }
        let Some(state) = self.location.instance.as_mut() else {
            return;
        };
        if state.id != instance {
            return;
        }
        let Some(job) = state.scrape.as_mut() else {
            return;
        };
        job.start(entries, children);
        self.pump_scrape();
    }

    /// Queues every entry in Data again, so a Permission change is reflected
    /// without leaving the Location (Requirement 47.7).
    pub(crate) fn rescrape_all(&mut self) {
        let Some(session) = self.location.session.as_ref() else {
            return;
        };
        let mut ids = session.displayed.clone();
        for dir in session.model.expanded() {
            ids.extend(
                session
                    .model
                    .visible_children(dir, &self.location.filters.matcher()),
            );
        }
        if let Some(state) = self.location.instance.as_mut()
            && let Some(job) = state.scrape.as_mut()
        {
            for id in ids {
                job.rescrape(id);
            }
        }
        self.pump_scrape();
    }

    /// Reconciles the Scrape_Job with the entries currently in Data.
    pub(crate) fn sync_scrape(&mut self) {
        let Some(session) = self.location.session.as_ref() else {
            return;
        };
        let mut ids = session.displayed.clone();
        for dir in session.model.expanded() {
            ids.extend(
                session
                    .model
                    .visible_children(dir, &self.location.filters.matcher()),
            );
        }
        if let Some(state) = self.location.instance.as_mut()
            && let Some(job) = state.scrape.as_mut()
        {
            job.sync(ids);
        }
        self.pump_scrape();
    }

    /// Sends the next batch when the job may run one (design S6).
    fn pump_scrape(&mut self) {
        if self.location.withheld {
            return;
        }
        // R21.4: the run cap counts every Scrape_Job of this
        // Location_Session; a job that starts after the cap is exhausted
        // stops at once.
        let session_runs = self
            .location
            .session
            .as_ref()
            .map(|session| session.scrape_runs);
        if let Some(runs) = session_runs
            && runs >= self.shared.scrape_run_limit
            && let Some(job) = self.live_job()
            && job.stopped().is_none()
        {
            job.stop(crate::scrape::ScrapeStop::Limit);
            self.record_scrape_stop(crate::scrape::ScrapeStop::Limit);
            // The stop must reach `data.scrape` even though no batch ran
            // (R21.5).
            if let Some(progress) = self
                .location
                .instance
                .as_ref()
                .and_then(|instance| instance.scrape.as_ref())
                .map(crate::scrape::ScrapeJob::progress)
            {
                self.send_data(DataUpdate::Scrape(Some(progress)));
            }
        }
        let prepared = {
            let Some(instance) = self.location.instance.as_mut() else {
                return;
            };
            if instance.is_failed() {
                return;
            }
            let id = instance.id;
            let view = instance.address.clone();
            let render_outstanding = instance.render.outstanding.is_some();
            let update_outstanding = instance.updates_outstanding > 0;
            let Some(job) = instance.scrape.as_mut() else {
                return;
            };
            let Some(session) = self.location.session.as_ref() else {
                return;
            };
            // The runs left in the whole Location_Session (R21.4), never more
            // than the job's own backstop.
            let runs_left = self
                .shared
                .scrape_run_limit
                .saturating_sub(session.scrape_runs)
                .min(job.runs_left());
            let mut records: std::collections::HashMap<SessionId, EntryRecord> =
                std::collections::HashMap::new();
            for (id, record) in session.visible_records(&self.location.filters).into_iter() {
                records.insert(id, record);
            }
            for dir in session.model.expanded() {
                for (id, record) in session.child_records(dir, &self.location.filters) {
                    records.insert(id, record);
                }
            }
            let spec = self
                .shared
                .scrapers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&view)
                .cloned();
            let mut ids = self
                .shared
                .ids
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let cache = &mut self.scrape_cache;
            let items = job.next_batch(
                render_outstanding,
                update_outstanding,
                |id| records.get(id).cloned(),
                |id, record| {
                    let spec = spec.as_ref()?;
                    let scraped = ids.lookup(id)?.path.clone();
                    let engine = ids.engine_id(id)?.clone();
                    let key = crate::scrape::cache::CacheKey::new(
                        view.clone(),
                        engine,
                        record.size,
                        record.modified,
                        spec,
                    );
                    cache.get(&key, &mut ids, &scraped)
                },
            );
            (id, job.consecutive_failures(), runs_left, items)
        };
        let (id, consecutive_failures, runs_left, items) = prepared;
        let Some(items) = items else {
            return;
        };
        let Some(plugin) = self.location.active_plugin.clone() else {
            return;
        };
        let batch = crate::protocol::ScrapeBatch {
            instance: id,
            items,
            consecutive_failures,
            runs_left,
        };
        if let Ok(seq) = self.send_routed(&plugin, Request::Scrape(batch)) {
            self.pending.insert(
                (plugin, seq),
                Pending {
                    instance: id,
                    kind: PendingKind::Scrape,
                },
            );
        }
    }

    /// Wires one `Update` request for an action (task 11 fills the checks in).
    pub(crate) fn send_update(
        &mut self,
        instance: ViewInstanceId,
        action: view_model::action::Action,
    ) -> Option<Seq> {
        let plugin = self.location.active_plugin.clone()?;
        let seq = self
            .send(&plugin, Request::Update(UpdateRequest { instance, action }))
            .ok()?;
        self.pending.insert(
            (plugin, seq),
            Pending {
                instance,
                kind: PendingKind::Update,
            },
        );
        if let Some(state) = self.location.instance.as_mut()
            && state.id == instance
        {
            state.updates_outstanding += 1;
        }
        Some(seq)
    }
}

fn first_line(message: &str) -> String {
    let line = message.lines().next().unwrap_or("");
    let mut limited = String::new();
    for character in line.chars() {
        if limited.len() + character.len_utf8() > 256 {
            break;
        }
        limited.push(character);
    }
    limited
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
