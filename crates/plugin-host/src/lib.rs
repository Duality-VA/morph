//! Lua plugin runtime and the public plugin API.
//!
//! Why this file exists: it is the crate's only public surface; everything else stays private so no mlua type, platform handle or file descriptor can leak out.
//!
//! `plugin-host` discovers Lua view plugins, validates their manifests, and — in
//! later slices — runs each plugin on its own thread inside a sandbox. No `mlua`
//! type, raw platform handle, or open file descriptor appears in this crate's
//! public API (`plugin.md` §13, `tech.md`).
//!
//! The architecture is `docs/specs/plugin.md`; the implementation plan is
//! `.kiro/specs/plugin-runtime/tasks.md`.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

mod bridge;
pub mod budget;
mod choice;
mod contract;
pub mod diagnostics;
pub mod discovery;
pub mod error;
mod fs_api;
pub mod location;
pub mod manifest;
mod model;
mod projection;
pub mod protocol;
pub mod runtime;
mod sandbox;
pub mod session;
pub mod view;
mod worker;

pub use budget::{BudgetKind, Phase};
#[cfg(feature = "test-hooks")]
pub use choice::{TestScore, test_choose, test_normalise};
pub use diagnostics::{Diagnostic, Severity};
pub use discovery::{DiscoveredPlugin, Discovery, discover};
pub use error::RuntimeError;
pub use location::LocationEvent;
pub use manifest::{
    API_MAJOR, Manifest, ParsedManifest, PluginId, UnknownKey, parse_manifest, serialize_manifest,
};
pub use model::Filters;
#[cfg(feature = "test-hooks")]
pub use model::TestEntryModel;
#[cfg(feature = "test-hooks")]
pub use projection::{TestEntryRecord, test_project};
pub use protocol::{MatchesRequest, Reply, Request, Response, ScoreReport, ScrapeBatch, Seq};
pub use runtime::{
    FsAccess, JoinOutcome, JoinRecord, LoadStatus, PluginInfo, Responses, Runtime, RuntimeConfig,
    ShutdownReport,
};
#[cfg(feature = "test-hooks")]
pub use runtime::{TestFault, live_worker_threads};
pub use session::{LocationSessionId, SessionId};
#[cfg(feature = "test-hooks")]
pub use view::test_view_address;
pub use view::{LostReason, LostView, OfferedView, ViewAddress, ViewChoice, ViewId, ViewInfo};
#[cfg(feature = "test-hooks")]
pub use worker::TestValue;
