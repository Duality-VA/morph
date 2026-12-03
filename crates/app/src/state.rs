//! The shell's own data models (design "Application state").
//!
//! Everything here is plain data: the one handle is the
//! `Option<plugin_host::Runtime>`, and it is taken out of the state at teardown.

use std::collections::VecDeque;

use engine_core::{EngineError, OperationKind, OperationRequest, VfsPath};
use plugin_host::SessionId as HostSessionId;
use view_host::ClipboardMode;
use view_model::value::FieldSet;

use crate::assistant::commands::SecretDraft;
use crate::config::ConfigDir;
use crate::settings::Settings;

/// The shell's navigable history: two stacks capped at 256 entries each.
///
/// The shell keeps engine paths, because the frame's `History` stores display
/// paths and cannot re-list a Location (Requirement 4.10).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PathHistory {
    back: Vec<VfsPath>,
    forward: Vec<VfsPath>,
    current: Option<VfsPath>,
}

impl PathHistory {
    /// The cap on each stack (Requirement 4.1, 4.9).
    pub const LIMIT: usize = 256;

    /// Records a new Location, pushing the previous one onto the back stack and
    /// clearing the forward stack (Requirement 4.1).
    pub fn visit(&mut self, next: VfsPath) {
        if let Some(previous) = self.current.replace(next) {
            Self::push_capped(&mut self.back, previous);
        }
        self.forward.clear();
    }

    /// Moves to the previous Location, if any (Requirement 4.2).
    pub fn back(&mut self) -> Option<VfsPath> {
        let previous = self.back.pop()?;
        if let Some(current) = self.current.replace(previous.clone()) {
            Self::push_capped(&mut self.forward, current);
        }
        Some(previous)
    }

    /// Moves to the next Location, if any (Requirement 4.3).
    pub fn forward(&mut self) -> Option<VfsPath> {
        let next = self.forward.pop()?;
        if let Some(current) = self.current.replace(next.clone()) {
            Self::push_capped(&mut self.back, current);
        }
        Some(next)
    }

    /// Whether a Back target exists.
    #[must_use]
    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    /// Whether a Forward target exists.
    #[must_use]
    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// The open Location.
    #[must_use]
    pub fn current(&self) -> Option<&VfsPath> {
        self.current.as_ref()
    }

    /// Pushes onto a stack, evicting the oldest entry at the cap.
    pub fn push_capped(stack: &mut Vec<VfsPath>, path: VfsPath) {
        if stack.len() == Self::LIMIT {
            stack.remove(0);
        }
        stack.push(path);
    }

    /// Test-only view of the two stacks.
    #[cfg(test)]
    pub(crate) fn stacks(&self) -> (&[VfsPath], &[VfsPath]) {
        (&self.back, &self.forward)
    }
}

/// Morph's own clipboard: a mode plus paths, never Session_Ids (Requirement 16).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clipboard {
    /// The mode, absent when the clipboard is empty.
    pub mode: Option<ClipboardMode>,
    /// The copied or cut paths, in the order they were selected.
    pub paths: Vec<VfsPath>,
}

impl Clipboard {
    /// Whether the clipboard holds nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    /// Empties the clipboard.
    pub fn clear(&mut self) {
        self.mode = None;
        self.paths.clear();
    }
}

/// Watch liveness as the shell tracks it, mapped to `view_host::WatchState`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum WatchLife {
    /// Watching is not available here.
    #[default]
    Inactive,
    /// The stream is open and has not ended.
    Live,
    /// The stream is not live, with a short reason.
    NotLive {
        /// Why the watch is not live.
        reason: String,
    },
}

/// How far a Location listing has got.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListingProgress {
    /// The cursor of the next page, absent when the listing is complete.
    pub cursor: Option<String>,
    /// The generation the listing belongs to.
    pub generation: u64,
    /// Whether pages are still arriving.
    pub loading: bool,
}

/// Where the shell is in its lifecycle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// The window is open.
    #[default]
    Running,
    /// The window is closing and teardown is in flight.
    TearingDown,
}

/// How far plugin loading has got.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PluginPhase {
    /// `Runtime::start` has not been called.
    #[default]
    NotStarted,
    /// `Runtime::start` is running on its own thread.
    Starting,
    /// The Plugin_Runtime is in `AppState`.
    Ready,
}

/// One pending modal dialog and the data its reply needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingDialog {
    /// The New-folder dialog and the candidate names it walks (PD-4).
    NewFolder {
        /// The candidate names, in order.
        candidates: Vec<String>,
        /// How many have been tried.
        attempt: usize,
    },
    /// The new-file dialog and the candidate names it walks, as for a folder.
    NewFile {
        /// The candidate names, in order.
        candidates: Vec<String>,
        /// How many have been tried.
        attempt: usize,
    },
    /// The Rename dialog.
    Rename {
        /// The entry being renamed.
        path: VfsPath,
    },
    /// The permanent-delete confirmation.
    DeletePermanently {
        /// The entries the confirmation names.
        paths: Vec<VfsPath>,
    },
    /// The "no Trash here" dialog.
    NoTrash {
        /// The Items the Engine refused to trash.
        paths: Vec<VfsPath>,
    },
}

/// The live operation and the report rows collected from its events.
#[derive(Debug)]
pub struct RunningOp {
    /// What the operation is doing.
    pub kind: OperationKind,
    /// Items the engine counted.
    pub items_total: u64,
    /// Items finished so far.
    pub items_done: u64,
    /// Bytes the engine counted, when it knows them.
    pub bytes_total: u64,
    /// Bytes finished so far.
    pub bytes_done: u64,
    /// Failed items: source, error and the `remaining` paths.
    pub failed: Vec<(VfsPath, EngineError, Vec<VfsPath>)>,
    /// Skipped entries: path and error.
    pub skipped: Vec<(VfsPath, EngineError)>,
    /// The source of the Item in progress, from the latest `Progress`.
    pub current: Option<VfsPath>,
    /// The cancel token the operation task selects on (Requirement 17.9).
    pub cancel: CancelToken,
}

impl RunningOp {
    /// A fresh operation of `kind` with the token its task watches.
    #[must_use]
    pub fn new(kind: OperationKind) -> Self {
        Self {
            kind,
            items_total: 0,
            items_done: 0,
            bytes_total: 0,
            bytes_done: 0,
            failed: Vec::new(),
            skipped: Vec::new(),
            current: None,
            cancel: CancelToken::default(),
        }
    }
}

/// A cancellation flag the operation task can await.
///
/// `update` cancels it directly, so no Command has to carry a handle to the
/// `OperationHandle` (Requirement 17.9).
#[derive(Clone, Default)]
pub struct CancelToken {
    flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
    notify: std::sync::Arc<tokio::sync::Notify>,
}

impl std::fmt::Debug for CancelToken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CancelToken")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

impl CancelToken {
    /// Requests cancellation. Safe to call any number of times.
    pub fn cancel(&self) {
        self.flag.store(true, std::sync::atomic::Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    /// Whether cancellation was requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Resolves once cancellation was requested.
    pub async fn cancelled(&self) {
        loop {
            if self.is_cancelled() {
                return;
            }
            let notified = self.notify.notified();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }
}

/// The request the operation queue is running, plus the shell's report rows.
pub type OperationQueue = VecDeque<OperationRequest>;

/// Scraped field values, keyed by Session_Id (Requirement 21).
pub type FieldValues = std::collections::HashMap<HostSessionId, FieldSet>;

/// The display settings of the running shell.
pub type ShellSettings = Settings;

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::Instant;

use plugin_host::{
    Filters, LocationEntries, OfferedView, Runtime as PluginRuntime, Seq, ViewAddress,
    ViewInstanceId,
};
use view_host::template::{EntryStore, TemplateState};
use view_host::view_area::ViewArea;
use view_host::{FrameState, Place};
use view_model::selection::Selection;

/// The Shell's assistant-runtime state.
///
/// The secret draft lives here, never in `PanelState` (Requirement 7.14). The
/// handle only queues requests; the events arrive as `Msg::AssistantEvent`.
#[derive(Debug, Default)]
pub struct AssistantState {
    /// The runtime handle, once the runtime started.
    pub handle: Option<ai_host::AssistantHandle>,
    /// The Turn currently running, when one does.
    pub turn: Option<view_model::assistant::TurnId>,
    /// The typed key of the Setup screen, cleared when Setup ends.
    pub secret: Option<SecretDraft>,
    /// The generation the current connection test belongs to.
    pub test_generation: u64,
    /// The prior key of an edited connection, for a failed save.
    pub previous_secret: Option<SecretDraft>,
    /// The connection being edited, when Setup edits one.
    pub editing: Option<view_model::assistant::ConnectionId>,
    /// When the running Turn started.
    pub turn_started: Option<Instant>,
    /// The context projection rebuilt after every Location or Selection change.
    pub context: Option<ai_host::TurnContext>,
    /// The cards the running Turn waits on, keyed by decision id.
    #[allow(clippy::type_complexity)]
    pub cards: std::collections::HashMap<
        view_model::assistant::DecisionId,
        tokio::sync::oneshot::Sender<view_model::assistant::ApprovalDecision>,
    >,
    /// The Session_Grants this process holds.
    pub session_grants: Vec<ai_host::Grant>,
    /// The Privacy_Log of this session.
    pub privacy: ai_host::PrivacyLog,
    /// What earlier turns of this conversation found out, and the journal of
    /// changes that says whether it still holds.
    pub memory: crate::assistant::memory::Memory,
    /// The conversation `memory` belongs to; a different one starts it afresh.
    pub memory_conversation: Option<view_model::assistant::ConversationId>,
    /// API reference topics already read in this conversation.
    pub reference: crate::assistant::memory::ReferenceMemory,
    /// The open Plugin_Project and the records read at start.
    pub project: crate::assistant::project::ProjectState,
}

/// An open request that waits for the user's answer in a dialog.
#[derive(Debug, Clone)]
pub enum PendingOpen {
    /// A link the user is asked about (Requirement 37.5).
    Uri {
        /// The plugin whose view asked.
        plugin: plugin_host::PluginId,
        /// The URI that passed every check.
        uri: crate::uri::CheckedUri,
    },
    /// An entry the user is asked about opening with an application
    /// (Requirement 49.5).
    With {
        /// The plugin whose view asked.
        plugin: plugin_host::PluginId,
        /// The entry.
        id: plugin_host::SessionId,
        /// The Role.
        role: view_model::action::Role,
    },
}

impl view_host::template::RoleLookup for AppState {
    fn label(&self, role: view_model::action::Role) -> Option<&str> {
        self.resolved_roles
            .get(&role)
            .map(|app| app.display.as_str())
    }
}

/// The one value the `Update_Function` owns.
///
/// Every field is plain data except `plugin`, which owns the Plugin_Runtime so
/// that teardown can consume it (design D3).
pub struct AppState {
    /// The frame the window draws.
    pub frame: FrameState,
    /// The assistant runtime, its Turn and its secret draft.
    pub assistant: AssistantState,
    /// The view area.
    pub view_area: ViewArea,
    /// The active template, when the view has one.
    pub template: Option<TemplateState>,
    /// The open Location.
    pub location: Option<VfsPath>,
    /// The navigable history.
    pub history: PathHistory,
    /// The last `Runtime::entries()` projection.
    pub entries: LocationEntries,
    /// The template's store, always the visible subset.
    pub store: EntryStore,
    /// How far the listing has got.
    pub listing: ListingProgress,
    /// The epoch of the current listing, raised whenever the Shell asks for a
    /// fresh first page so replies of an abandoned listing are dropped
    /// (Requirement 8.6).
    pub listing_epoch: u64,
    /// The engine ids a watch event removed during the current listing, so a
    /// page still in flight cannot resurrect them (Requirement 8.14).
    pub dead: std::collections::HashSet<engine_core::EntryId>,
    /// The watch liveness.
    pub watch: WatchLife,
    /// Bumped on every `open_location`, to drop stale replies.
    pub load_generation: u64,
    /// The Plugin_Runtime, once `Runtime::start` has returned.
    pub plugin: Option<PluginRuntime>,
    /// How far plugin loading has got.
    pub plugin_phase: PluginPhase,
    /// The plugin roots this process uses.
    pub plugin_dirs: Vec<PathBuf>,
    /// The active view address.
    pub active_view: Option<ViewAddress>,
    /// A saved view waiting for the host's `ViewChosen` batch to finish.
    pub pending_view_restore: Option<ViewAddress>,
    /// The views offered for the Location.
    pub offered: Vec<OfferedView>,
    /// The active view instance and the render id of its last definition.
    pub active_instance: Option<(ViewInstanceId, Seq)>,
    /// Folders expanded in the tree.
    pub expanded: BTreeSet<HostSessionId>,
    /// The host-owned selection.
    pub selection: Selection,
    /// Morph's own clipboard.
    pub clipboard: Clipboard,
    /// Operations waiting to run.
    pub op_queue: OperationQueue,
    /// The running operation.
    pub running: Option<RunningOp>,
    /// The pending modal dialog.
    pub dialog: Option<PendingDialog>,
    /// The display settings.
    pub settings: Settings,
    /// The per-user directories the shell reads and writes (Requirement 23.11).
    pub config_dir: ConfigDir,
    /// Where the shell is in its lifecycle.
    pub phase: Phase,
    /// The filters the shell applies to its own entry list.
    pub filters: Filters,
    /// Scraped field values, keyed by Session_Id.
    pub fields: FieldValues,
    /// Child_Counts of the open Location's folders.
    pub child_counts: crate::child_count::ChildCounts,
    /// Recursive sizes of the open Location's folders.
    pub folder_sizes: crate::folder_size::FolderSizes,
    /// Decoded thumbnails of the open Location (Requirement 35).
    pub thumbs: crate::thumbs::Thumbnails,
    /// The Permission grants the Shell loaded and the user approved.
    pub grants: plugin_host::GrantSet,
    /// `ui.image` ids already reported for one view instance and render.
    pub thumb_warnings: std::collections::HashSet<(ViewInstanceId, u64, String)>,
    /// The allowed Uri_Action schemes the user confirmed per plugin
    /// (Requirement 37.5). Lives for the app process and is never saved.
    pub confirmed_uris: std::collections::HashSet<(plugin_host::PluginId, crate::uri::Scheme)>,
    /// The Open_With Roles the user confirmed per plugin (Requirement 49.5).
    pub confirmed_roles:
        std::collections::HashSet<(plugin_host::PluginId, view_model::action::Role)>,
    /// The Role_Resolver's environment, with its per-session PATH cache.
    pub role_env: std::sync::Arc<dyn crate::open_with::RoleEnv>,
    /// The open request a confirmation dialog is waiting on.
    pub pending_open: Option<PendingOpen>,
    /// The entry and application of the newest Open_With launch, for the
    /// warning a refused launch raises.
    pub last_launch: Option<(String, String)>,
    /// The last resolution of each Role, for the Open_With tooltips.
    pub resolved_roles:
        std::collections::HashMap<view_model::action::Role, crate::open_with::ResolvedApp>,
    /// The Places and the paths they navigate to.
    pub places: Vec<(Place, VfsPath)>,
    /// Whether `roots()` has answered, so the Places exist (Requirement 6.1).
    pub roots_ready: bool,
    /// The Home location whose first listing decides the startup fallback,
    /// with the root to fall back to (Requirement 2.3).
    pub startup: Option<(VfsPath, Option<VfsPath>)>,
    /// The clock the caller sets before each `update`.
    pub now: Instant,
    /// The Issue_Count the Frame was last sent, so an unchanged count sends
    /// nothing (Requirement 12.5).
    pub issues_sent: u32,
    /// Whether the Diagnostics drawer is open, so a changed Diagnostic_Set
    /// refreshes it (Requirement 12.13).
    pub diagnostics_open: bool,
    /// The Selection_Summary the Frame was last sent, so an unchanged
    /// selection sends nothing (Requirement 15.11).
    pub selection_sent: view_host::frame::state::SelectionSummary,
    /// The selected folders whose size is being or was measured, so the walk
    /// restarts only when the set of folders changes.
    pub measured_folders: Vec<engine_core::VfsPath>,
    /// The generation of the current folder-size walk. A walk stops as soon
    /// as this moves on, and a reply from an older walk is ignored.
    pub folder_size_generation: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Every tab, in strip order. The open tab's slot is stale: its live
    /// state is the rest of `AppState`, and it is written back on a switch.
    pub tabs: Vec<crate::update::tabs::TabSlot>,
    /// The index of the open tab.
    pub active_tab: usize,
    /// The saved session's tabs, waiting for the first Location to open.
    pub pending_tabs: Option<(Vec<VfsPath>, usize)>,
    /// Engine ids the Shell will select once `Runtime::entries()` holds them
    /// (Requirement 18.6, 19.3).
    pub pending_select: Vec<engine_core::EntryId>,
    /// The Settings the file holds, as last loaded or written
    /// (Requirement 23.6).
    pub settings_stored: Settings,
}

impl AppState {
    /// A fresh state for `plugin_dirs` and the resolved Config_Directory, with
    /// the caller's clock.
    #[must_use]
    pub fn new(plugin_dirs: Vec<PathBuf>, config_dir: ConfigDir) -> Self {
        let now = Instant::now();
        let mut thumbs = crate::thumbs::Thumbnails::default();
        thumbs.set_cache_dir(config_dir.data_dir.join("thumbnails"));
        Self {
            frame: FrameState::new(view_host::DisplaySettings::default()),
            assistant: AssistantState {
                project: crate::assistant::project::ProjectState::new(&config_dir),
                ..AssistantState::default()
            },
            view_area: ViewArea::new(now),
            template: None,
            location: None,
            history: PathHistory::default(),
            entries: LocationEntries::default(),
            store: EntryStore::default(),
            listing: ListingProgress::default(),
            listing_epoch: 0,
            dead: std::collections::HashSet::new(),
            watch: WatchLife::default(),
            load_generation: 0,
            plugin: None,
            plugin_phase: PluginPhase::default(),
            plugin_dirs,
            active_view: None,
            pending_view_restore: None,
            offered: Vec::new(),
            active_instance: None,
            expanded: BTreeSet::new(),
            selection: Selection::default(),
            clipboard: Clipboard::default(),
            op_queue: VecDeque::new(),
            running: None,
            dialog: None,
            settings: Settings::default(),
            config_dir,
            phase: Phase::default(),
            filters: Filters::default(),
            fields: HashMap::new(),
            child_counts: crate::child_count::ChildCounts::default(),
            folder_sizes: crate::folder_size::FolderSizes::default(),
            thumbs,
            grants: plugin_host::GrantSet::new(),
            thumb_warnings: std::collections::HashSet::new(),
            confirmed_uris: std::collections::HashSet::new(),
            confirmed_roles: std::collections::HashSet::new(),
            role_env: std::sync::Arc::new(crate::open_with::SystemRoleEnv::new(None)),
            pending_open: None,
            last_launch: None,
            resolved_roles: std::collections::HashMap::new(),
            places: Vec::new(),
            roots_ready: false,
            startup: None,
            now,
            issues_sent: 0,
            diagnostics_open: false,
            selection_sent: view_host::frame::state::SelectionSummary::default(),
            measured_folders: Vec::new(),
            folder_size_generation: std::sync::Arc::default(),
            tabs: vec![crate::update::tabs::TabSlot::default()],
            active_tab: 0,
            pending_tabs: None,
            pending_select: Vec::new(),
            settings_stored: Settings::default(),
        }
    }

    /// Whether the Plugin_Runtime is in `AppState`, so the Shell may open the
    /// first Location_Session (Requirement 10.10).
    #[must_use]
    pub fn plugins_ready(&self) -> bool {
        self.plugin_phase == PluginPhase::Ready && self.plugin.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::ProviderId;
    use proptest::prelude::*;

    fn path(index: u8) -> VfsPath {
        VfsPath::new(
            ProviderId::new("test"),
            std::env::temp_dir().join(format!("morph-history-{index}")),
        )
        .expect("absolute path")
    }

    #[derive(Debug, Clone, Copy)]
    enum Op {
        Visit(u8),
        Back,
        Forward,
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            any::<u8>().prop_map(Op::Visit),
            Just(Op::Back),
            Just(Op::Forward),
        ]
    }

    fn push_capped(stack: &mut Vec<u8>, value: u8) {
        if stack.len() == PathHistory::LIMIT {
            stack.remove(0);
        }
        stack.push(value);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]
        #[test]
        fn history_matches_a_reference_model(ops in prop::collection::vec(op(), 0..64)) {
            let mut history = PathHistory::default();
            let mut back: Vec<u8> = Vec::new();
            let mut forward: Vec<u8> = Vec::new();
            let mut current: Option<u8> = None;

            for op in ops {
                match op {
                    Op::Visit(index) => {
                        if let Some(previous) = current.replace(index) {
                            push_capped(&mut back, previous);
                        }
                        forward.clear();
                        history.visit(path(index));
                    }
                    Op::Back => {
                        if let Some(previous) = back.pop() {
                            if let Some(old) = current.replace(previous) {
                                push_capped(&mut forward, old);
                            }
                            prop_assert!(history.back().is_some());
                        } else {
                            prop_assert!(history.back().is_none());
                        }
                    }
                    Op::Forward => {
                        if let Some(next) = forward.pop() {
                            if let Some(old) = current.replace(next) {
                                push_capped(&mut back, old);
                            }
                            prop_assert!(history.forward().is_some());
                        } else {
                            prop_assert!(history.forward().is_none());
                        }
                    }
                }

                prop_assert_eq!(history.can_go_back(), !back.is_empty());
                prop_assert_eq!(history.can_go_forward(), !forward.is_empty());
                prop_assert_eq!(history.stacks().0.len(), back.len());
                prop_assert_eq!(history.stacks().1.len(), forward.len());
                prop_assert!(back.len() <= PathHistory::LIMIT);
                prop_assert!(forward.len() <= PathHistory::LIMIT);
            }
        }
    }
}
