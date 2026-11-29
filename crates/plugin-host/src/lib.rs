//! Lua plugin runtime and the public plugin API.
//!
//! Why this file exists: it is the crate's only public surface; everything else stays private so no mlua type, platform handle or file descriptor can leak out.
//!
//! `plugin-host` discovers Lua view plugins, validates their manifests, and
//! runs each plugin on its own thread inside a sandbox: scoring, Data, view
//! instances, rendering, actions and scrapers all cross the typed request
//! boundary this crate owns. No `mlua` type, raw platform handle, or open
//! file descriptor appears in this crate's public API (`plugin.md` §13,
//! `tech.md`).
//!
//! The architecture is `docs/specs/plugin.md`; the implementation plans are
//! the specs under `.kiro/specs/` — `plugin-runtime` (MOR-19),
//! `plugin-data-bridge` (MOR-20) and `plugin-render-actions-scrapers`
//! (MOR-21).

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

mod bounded_read;
mod bridge;
#[cfg(feature = "test-hooks")]
pub use bounded_read::test_hooks as bounded_read_hooks;
pub mod budget;
mod choice;
mod contract;
mod convert;
mod delivery;
pub mod diagnostics;
pub mod discovery;
pub mod error;
mod fmt_api;
mod fs_api;
mod instance;
pub mod location;
pub mod manifest;
mod model;
mod projection;
pub mod protocol;
pub mod runtime;
mod sandbox;
mod schedule;
mod scrape;
pub mod session;
mod ui_api;
pub mod view;
mod worker;

#[cfg(feature = "test-hooks")]
pub mod print;

pub use budget::{BudgetKind, Phase};
#[cfg(feature = "test-hooks")]
pub use choice::{TestScore, test_choose, test_normalise};
pub use delivery::{ActionOutcome, Delivery, DropReason};
pub use diagnostics::{Diagnostic, Severity};
pub use discovery::{DiscoveredPlugin, Discovery, discover};
pub use error::RuntimeError;
pub use instance::ViewInstanceId;
pub use location::{LocationEntries, LocationEvent};
pub use manifest::{
    API_MAJOR, Manifest, ParsedManifest, PluginId, UnknownKey, parse_manifest, serialize_manifest,
};
pub use model::Filters;
#[cfg(feature = "test-hooks")]
pub use model::TestEntryModel;
#[cfg(feature = "test-hooks")]
pub use projection::{TestEntryRecord, test_project};
pub use protocol::{
    InitRequest, MatchesRequest, RenderRequest, Reply, Request, Response, ScoreReport, ScrapeBatch,
    Seq, SkipReason, StateChange, UpdateRequest,
};
pub use runtime::{
    FsAccess, JoinOutcome, JoinRecord, LoadStatus, PluginInfo, Responses, Runtime, RuntimeConfig,
    ShutdownReport,
};
#[cfg(feature = "test-hooks")]
pub use runtime::{TestFault, WorkerStats, live_worker_threads};
pub use scrape::{ScrapeProgress, ScrapeReport, ScrapeStop};
pub use session::{LocationSessionId, SessionId};
#[cfg(feature = "test-hooks")]
pub use view::test_view_address;
pub use view::{LostReason, LostView, OfferedView, ViewAddress, ViewChoice, ViewId, ViewInfo};
pub use view_model::action::{Action, ActionKey, ActionValue};
pub use view_model::node::ViewNode;
#[cfg(feature = "test-hooks")]
pub use worker::{TestConversion, TestValue};
