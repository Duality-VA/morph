//! The Shell's Plugin_Project state, its files and its project record.
//!
//! The Draft belongs to a project, not to one Turn. This module owns the
//! per-window [`ProjectState`], the confined Draft IO, the Project_Store and
//! the Save/Revert paths. Everything that touches the disk runs on the
//! Async_Runtime; the Update_Function only holds plain data.

pub mod draft_io;
pub mod events;
pub mod hash;
pub mod manifest;
pub mod starters;
pub mod store;

use std::collections::BTreeMap;
use std::sync::Arc;

use ai_host::{ProjectSession, ToolResult};
use engine_core::{ProviderId, Vfs, VfsPath};
use view_model::assistant::StepId;
use view_model::project::ProjectStatus;

use crate::config::ConfigDir;

/// The Shell's Plugin_Project state for one window.
#[derive(Debug)]
pub struct ProjectState {
    /// drafts_root, user_plugins and the open project.
    pub session: ProjectSession,
    /// The project records read at start, keyed by plugin id.
    pub records: BTreeMap<String, ProjectRecord>,
    /// The open project's status.
    pub status: Option<ProjectStatus>,
    /// Bumped on every Draft write; a reload result names its revision.
    pub revision: u64,
    /// Edit_Reports waiting for a reload of at least their revision.
    pub waiting: Vec<WaitingReport>,
    /// The view the Location showed before the project opened.
    pub previous_view: Option<plugin_host::ViewAddress>,
}

impl ProjectState {
    /// The state for one window, with the configured Draft and plugin folders.
    #[must_use]
    pub fn new(config: &ConfigDir) -> Self {
        Self {
            session: ProjectSession {
                drafts_root: vfs_path(&config.plugin_drafts()),
                user_plugins: vfs_path(&config.user_plugins),
                open: None,
            },
            records: BTreeMap::new(),
            status: None,
            revision: 0,
            waiting: Vec::new(),
            previous_view: None,
        }
    }
}

impl Default for ProjectState {
    fn default() -> Self {
        Self {
            session: ProjectSession {
                drafts_root: vfs_path(&std::env::temp_dir().join("morph-plugin-drafts")),
                user_plugins: vfs_path(&std::env::temp_dir().join("morph-plugins")),
                open: None,
            },
            records: BTreeMap::new(),
            status: None,
            revision: 0,
            waiting: Vec::new(),
            previous_view: None,
        }
    }
}

/// One Edit_Report waiting for the reload of its revision.
#[derive(Debug)]
pub struct WaitingReport {
    /// The Step whose result carries the report.
    pub step: StepId,
    /// The Draft revision the edit produced.
    pub revision: u64,
    /// The change line, such as `patched views/table.lua: 1 edit`.
    pub change: String,
    /// The reply the bridge waits on.
    pub reply: tokio::sync::oneshot::Sender<ToolResult>,
}

fn vfs_path(path: &std::path::Path) -> VfsPath {
    VfsPath::new(ProviderId::new(crate::engine::PROVIDER_ID), path)
        .or_else(|_| {
            VfsPath::new(
                ProviderId::new(crate::engine::PROVIDER_ID),
                std::env::temp_dir(),
            )
        })
        .expect("the temporary directory is absolute")
}

/// The record type the store reads and writes.
pub use crate::assistant::project::store::ProjectRecord;

/// Keeps the `Arc` import meaningful for callers building Vfs handles.
#[allow(dead_code)]
pub type SharedVfs = Arc<dyn Vfs>;
