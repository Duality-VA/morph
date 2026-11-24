//! The worker request protocol (`plugin.md` §13).
//!
//! Why this file exists: the UI thread must never run Lua; every request crosses this typed, sequence-numbered boundary.
//!
//! The request set is complete now; MOR-19 implements `Load`, `Reload`, and
//! `Shutdown`. Later slices add payloads to the remaining variants without
//! changing the channel types or the sequence-number rule.

use std::fmt;

use crate::error::RuntimeError;
use crate::manifest::PluginId;

/// A strictly increasing per-plugin request number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Seq(u64);

impl Seq {
    /// The underlying number.
    pub fn get(self) -> u64 {
        self.0
    }

    pub(crate) fn new(value: u64) -> Self {
        Self(value)
    }
}

impl fmt::Display for Seq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A batch of entries to scrape. Its contents are defined by MOR-21.
#[derive(Clone, Debug, Default)]
pub struct ScrapeBatch {
    _private: (),
}

impl ScrapeBatch {
    /// An empty batch, for protocol tests.
    pub fn empty() -> Self {
        Self { _private: () }
    }
}

/// One request to a plugin worker.
#[non_exhaustive]
#[derive(Clone, Debug)]
pub enum Request {
    /// Load the entry script.
    Load,
    /// Evaluate a view's `matches` predicate. Defined by MOR-20.
    Matches,
    /// Initialise a view instance. Defined by MOR-20.
    Init,
    /// Render a view definition. Defined by MOR-21.
    Render,
    /// Apply an action. Defined by MOR-21.
    Update,
    /// Scrape a batch of entries. Defined by MOR-21.
    Scrape(ScrapeBatch),
    /// Discard the Lua state and load the entry script again.
    Reload,
    /// Reply and stop the worker.
    Shutdown,
}

impl Request {
    /// The request kind as written in `plugin.md` §13.
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Self::Load => "Load",
            Self::Matches => "Matches",
            Self::Init => "Init",
            Self::Render => "Render",
            Self::Update => "Update",
            Self::Scrape(_) => "Scrape",
            Self::Reload => "Reload",
            Self::Shutdown => "Shutdown",
        }
    }
}

/// The successful result of a request.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// The entry script loaded and returned a table.
    Loaded,
    /// The plugin was reloaded.
    Reloaded,
    /// The worker stopped.
    Stopped,
}

/// One answer from a worker.
#[derive(Debug)]
pub struct Response {
    /// The plugin that answered.
    pub plugin: PluginId,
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
            Request::Matches | Request::Init | Request::Render | Request::Update => {
                Self::Interactive
            }
            Request::Scrape(_) => Self::Background,
            Request::Load | Request::Reload | Request::Shutdown => Self::Control,
        }
    }

    /// Lower wins. MOR-19 treats every class alike; P6 lowers `Background`.
    pub(crate) fn priority(self) -> u8 {
        match self {
            Self::Interactive | Self::Background | Self::Control => 0,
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
