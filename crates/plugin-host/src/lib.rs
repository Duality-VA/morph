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

pub mod budget;
pub mod diagnostics;
pub mod discovery;
pub mod error;
pub mod manifest;
pub mod protocol;
pub mod runtime;
mod sandbox;
mod worker;

pub use budget::{BudgetKind, Phase};
pub use diagnostics::{Diagnostic, Severity};
pub use discovery::{DiscoveredPlugin, Discovery, discover};
pub use error::RuntimeError;
pub use manifest::{
    API_MAJOR, Manifest, ParsedManifest, PluginId, UnknownKey, parse_manifest, serialize_manifest,
};
pub use protocol::{Reply, Request, Response, ScrapeBatch, Seq};
pub use runtime::{
    JoinOutcome, JoinRecord, LoadStatus, PluginInfo, Responses, Runtime, RuntimeConfig,
    ShutdownReport,
};
#[cfg(feature = "test-hooks")]
pub use runtime::{TestFault, live_worker_threads};
