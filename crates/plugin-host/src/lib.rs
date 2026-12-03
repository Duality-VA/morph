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

mod api_args;
mod bounded_read;
mod bridge;
mod doc_api;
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
mod git_api;
mod hash_api;
mod instance;
pub mod limits;
pub mod location;
pub mod manifest;
mod model;
pub mod permissions;
pub mod preview;
mod projection;
pub mod protocol;
pub mod reader;
pub mod runtime;
mod sandbox;
mod schedule;
mod scrape;
pub mod session;
mod ui_api;
pub mod view;
mod worker;
mod zlib_api;

#[cfg(feature = "test-hooks")]
pub mod print;

pub use budget::{BudgetKind, Phase};
#[cfg(feature = "test-hooks")]
pub use choice::{TestScore, test_choose, test_normalise};
pub use delivery::{ActionOutcome, Delivery, DropReason};
pub use diagnostics::{Diagnostic, Severity};
pub use discovery::{DiscoveredPlugin, Discovery, PreparedPlugin, discover, prepare_plugin};
pub use error::RuntimeError;
pub use hash_api::{HashAlgorithm, digest_hex};
pub use instance::ViewInstanceId;
pub use location::{LocationEntries, LocationEvent};
pub use manifest::{
    API_MAJOR, Manifest, ParsedManifest, PluginId, UnknownKey, parse_manifest, serialize_manifest,
};
pub use model::Filters;
#[cfg(feature = "test-hooks")]
pub use model::TestEntryModel;
pub use permissions::{
    Grant, GrantFileError, GrantSet, GrantSource, Permission, decode_grants, effective,
    encode_grants,
};
#[cfg(feature = "test-hooks")]
pub use projection::{TestEntryRecord, test_project};
pub use protocol::{
    InitRequest, MatchesRequest, RenderRequest, Reply, Request, Response, ScoreReport, ScrapeBatch,
    Seq, SkipReason, StateChange, UpdateRequest,
};
pub use reader::{
    Bounds, Cell, Deadline, InflateBudget, MetaValue, OutputBudget, ReadJob, ReadOpts, ReaderError,
    ReaderKind, ReaderPool, ReaderResult, ReaderTable, SheetSel, detect_kind, read_bytes,
    text_form,
};
pub use runtime::{
    FsAccess, JoinOutcome, JoinRecord, LoadStatus, OpenTarget, PluginInfo, PluginSource,
    ResolvedId, Responses, Runtime, RuntimeConfig, ShutdownReport,
};
#[cfg(feature = "test-hooks")]
pub use runtime::{
    TestDuplicate, TestFault, TestOrigin, WorkerStats, live_worker_threads, test_duplicate_decision,
};
pub use scrape::{ScrapeProgress, ScrapeReport, ScrapeStop};
pub use session::{LocationSessionId, SessionId};
#[cfg(feature = "test-hooks")]
pub use view::test_view_address;
pub use view::{LostReason, LostView, OfferedView, ViewAddress, ViewChoice, ViewId, ViewInfo};
pub use view_model::action::{Action, ActionKey, ActionValue};
pub use view_model::node::ViewNode;
#[cfg(feature = "test-hooks")]
pub use worker::{TestConversion, TestValue};
pub use zlib_api::{InflateError, InflateFormat, InflateLimit, InflateOpts, Inflated, inflate};

/// Every name the sandbox registers for a plugin.
///
/// This is a read-only list for documentation and tests: the assistant's
/// Plugin_Skills must name exactly these functions, and a test compares the two
/// so the prompt cannot describe an API the host does not export. It is data,
/// not a new capability.
pub const HOST_API_NAMES: &[&str] = &[
    "fs.list",
    "fs.stat",
    "fs.read",
    "fs.count",
    "fs.find",
    "ui.column",
    "ui.row",
    "ui.container",
    "ui.scrollable",
    "ui.spacer",
    "ui.divider",
    "ui.text",
    "ui.icon",
    "ui.badge",
    "ui.progress",
    "ui.button",
    "ui.input",
    "ui.toggle",
    "ui.select",
    "ui.table",
    "ui.tree",
    "ui.grid",
    "ui.cards",
    "ui.image",
    "action.open",
    "action.select",
    "action.open_uri",
    "action.open_with",
    "fmt.size",
    "fmt.date",
    "fmt.relative",
    "fmt.count",
    "fmt.number",
    "fmt.money",
    "fmt.percent",
    "doc.read",
    "doc.parse_date",
    "git.status",
    "hash.sha1",
    "hash.sha256",
    "hash.md5",
    "zlib.inflate",
    "zlib.inflate_raw",
    "log.info",
    "log.warn",
    "log.error",
    "host.api_version",
    "host.platform",
];
