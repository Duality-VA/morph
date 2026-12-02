//! The worker request protocol (`plugin.md` §13).
//!
//! Why this file exists: the UI thread must never run Lua; every request crosses this typed, sequence-numbered boundary.
//!
//! The request set is complete now; MOR-19 implements `Load`, `Reload`, and
//! `Shutdown`. Later slices add payloads to the remaining variants without
//! changing the channel types or the sequence-number rule.

use std::fmt;

use view_model::action::Action;

use crate::bridge::{DataUpdate, LocationSnapshot};
use crate::error::RuntimeError;
use crate::instance::ViewInstanceId;
use crate::manifest::PluginId;
use crate::projection::EntryRecord;
use crate::scrape::{ScrapeItem, ScrapeReport};
use crate::session::LocationSessionId;
use crate::view::ViewAddress;

/// A strictly increasing per-plugin request number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Seq(u64);

impl Seq {
    /// The underlying number.
    pub fn get(self) -> u64 {
        self.0
    }

    pub(crate) fn new(value: u64) -> Self {
        Self(value)
    }

    /// A Sequence_Number one past this one, for tests that need a newer id.
    /// Only with `test-hooks`.
    #[cfg(feature = "test-hooks")]
    pub fn test_after(self) -> Self {
        Self(self.0 + 1)
    }
}

impl fmt::Display for Seq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A batch of entries to scrape.
///
/// Fields are private: the Runtime builds every batch (Requirement 25.5).
#[derive(Clone, Debug)]
pub struct ScrapeBatch {
    pub(crate) instance: ViewInstanceId,
    pub(crate) items: Vec<ScrapeItem>,
    pub(crate) consecutive_failures: u8,
    pub(crate) runs_left: u32,
}

impl ScrapeBatch {
    /// An empty batch, for protocol tests. Only with `test-hooks` (design S13).
    #[cfg(feature = "test-hooks")]
    pub fn empty() -> Self {
        Self {
            instance: ViewInstanceId::default(),
            items: Vec::new(),
            consecutive_failures: 0,
            runs_left: 5_000,
        }
    }

    /// An empty batch for one View_Instance, for protocol tests. Only with
    /// `test-hooks`.
    #[cfg(feature = "test-hooks")]
    pub fn for_instance(instance: ViewInstanceId) -> Self {
        Self {
            instance,
            items: Vec::new(),
            consecutive_failures: 0,
            runs_left: 5_000,
        }
    }

    /// A one-entry batch for one View_Instance, for protocol tests that probe
    /// what the Worker does with a request for a stale instance. Only with
    /// `test-hooks`.
    #[cfg(feature = "test-hooks")]
    pub fn probe(instance: ViewInstanceId, entry_id: &str) -> Self {
        let record = crate::projection::EntryRecord {
            id: crate::session::SessionId::new(entry_id),
            name: entry_id.to_owned(),
            kind: "file",
            ext: String::new(),
            size: Some(1),
            modified: None,
            created: None,
            accessed: None,
            hidden: false,
            readonly: false,
            link_target: None,
            mode: None,
            mode_octal: None,
            owner: None,
            group: None,
            system: None,
            archive: None,
        };
        Self {
            instance,
            items: vec![crate::scrape::ScrapeItem {
                id: crate::session::SessionId::new(entry_id),
                record,
                wants: Some(true),
                cached: None,
            }],
            consecutive_failures: 0,
            runs_left: 5_000,
        }
    }
}

/// The payload of [`Request::Init`].
#[derive(Clone, Debug)]
pub struct InitRequest {
    pub(crate) instance: ViewInstanceId,
    pub(crate) address: ViewAddress,
    pub(crate) location: LocationSnapshot,
    pub(crate) sample: Vec<EntryRecord>,
}

/// The payload of [`Request::Render`].
#[derive(Clone, Debug)]
pub struct RenderRequest {
    pub(crate) instance: ViewInstanceId,
}

/// The payload of [`Request::Update`].
#[derive(Clone, Debug)]
pub struct UpdateRequest {
    pub(crate) instance: ViewInstanceId,
    pub(crate) action: Action,
}

/// The payload of [`Request::Matches`].
///
/// Fields are private: only the Runtime builds one. The Worker echoes
/// `session` back in its `Scored` reply; the Runtime checks it there, so no
/// session check happens at `send` time.
#[derive(Clone, Debug)]
pub struct MatchesRequest {
    pub(crate) session: LocationSessionId,
    pub(crate) location: LocationSnapshot,
    pub(crate) sample: Vec<EntryRecord>,
}

/// One request to a plugin worker.
#[non_exhaustive]
#[derive(Clone, Debug)]
pub enum Request {
    /// Load the entry script.
    Load,
    /// Evaluate every view's `matches` predicate against `ctx`.
    Matches(MatchesRequest),
    /// Initialise a view instance.
    Init(InitRequest),
    /// Render a view definition.
    Render(RenderRequest),
    /// Apply an action.
    Update(UpdateRequest),
    /// Scrape a batch of entries. Defined by MOR-21.
    Scrape(ScrapeBatch),
    /// Discard the Lua state and load the entry script again.
    Reload,
    /// Reply and stop the worker.
    Shutdown,
}

/// The scores one plugin's views returned for a Location_Session.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreReport {
    /// The Location_Session the scores belong to.
    pub session: LocationSessionId,
    /// One entry per registered view of the plugin.
    pub scores: Vec<(ViewAddress, f64)>,
}

/// The successful result of a request.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum Reply {
    /// The entry script loaded and returned a table.
    Loaded,
    /// The plugin was reloaded.
    Reloaded,
    /// The worker stopped.
    Stopped,
    /// The answer to `Matches`.
    Scored(ScoreReport),
    /// `init` completed; the View_State is kept.
    Initialised {
        /// The instance that answered.
        instance: ViewInstanceId,
    },
    /// `render` produced a ViewNode.
    Rendered {
        /// The instance that answered.
        instance: ViewInstanceId,
        /// The converted tree.
        node: view_model::node::ViewNode,
    },
    /// `update` completed.
    Updated {
        /// The instance that answered.
        instance: ViewInstanceId,
        /// What happened to the View_State.
        state: StateChange,
    },
    /// One Scrape_Batch completed.
    Scraped(ScrapeReport),
    /// The worker answered without running Lua.
    Skipped {
        /// Why no Lua ran.
        reason: SkipReason,
    },
}

/// What an `update` did to the View_State.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateChange {
    /// The first return value replaced the state.
    Replaced,
    /// No value or nil: the previous state is kept.
    Kept,
    /// The call raised; in-place changes are kept.
    Raised,
}

/// Why a worker answered without running Lua.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    /// An older Render was replaced by a newer one.
    Superseded,
    /// The instance ended.
    Cancelled,
    /// The view has no `update` function.
    NoUpdate,
}

/// Which worker slot a response comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Slot {
    /// The Saved_Plugin's worker.
    #[default]
    Saved,
    /// The Draft_Plugin's worker.
    Draft,
    /// A one-shot Preview_Worker.
    Preview,
}

/// A plugin id and the slot whose worker carries the message.
pub(crate) type PluginKey = (PluginId, Slot);

/// One reply or typed error from a worker.
#[derive(Clone, Debug)]
pub struct Response {
    /// The plugin that answered.
    pub plugin: PluginId,
    /// The slot whose worker answered.
    pub slot: Slot,
    /// The request's sequence number.
    pub seq: Seq,
    /// The reply or the typed error.
    pub result: Result<Reply, RuntimeError>,
}

/// A request plus the sequence number assigned by the runtime.
#[derive(Clone, Debug)]
pub(crate) struct Envelope {
    pub(crate) seq: Seq,
    pub(crate) request: Request,
}

/// Everything the worker channel carries.
///
/// Data updates have no reply and no sequence number (M1), so they are not a
/// [`Request`].
#[derive(Debug)]
pub(crate) enum Message {
    Request(Envelope),
    Data(DataUpdate),
    /// Ends one View_Instance and releases its View_State (design S10).
    EndInstance(ViewInstanceId),
    /// Replaces the Permissions in effect for this worker (Requirement 47.2).
    Permissions(crate::permissions::PermissionSet),
    #[cfg(feature = "test-hooks")]
    Test(crate::worker::TestCall),
    #[cfg(feature = "test-hooks")]
    TestConvert(crate::worker::TestConvertCall),
}

/// How a worker treats a request when scheduling. MOR-19 schedules every class
/// by arrival; slice P6 gives `Background` a lower priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RequestClass {
    /// `Matches`, `Init`, `Render`, `Update`.
    Interactive,
    /// `Scrape(batch)`.
    Background,
    /// `Load`, `Reload`, `Shutdown`.
    Control,
}

impl RequestClass {
    pub(crate) fn of(request: &Request) -> Self {
        match request {
            Request::Matches(_) | Request::Init(_) | Request::Render(_) | Request::Update(_) => {
                Self::Interactive
            }
            Request::Scrape(_) => Self::Background,
            Request::Load | Request::Reload | Request::Shutdown => Self::Control,
        }
    }

    /// Lower wins. `Background` runs only when no Interactive or Control request
    /// is queued (MOR-21 Requirement 23).
    pub(crate) fn priority(self) -> u8 {
        match self {
            Self::Interactive | Self::Control => 0,
            Self::Background => 1,
        }
    }
}

/// A request waiting in the worker's local queue.
#[derive(Clone, Debug)]
pub(crate) struct Queued {
    pub(crate) arrival: u64,
    pub(crate) class: RequestClass,
    pub(crate) envelope: Envelope,
}
