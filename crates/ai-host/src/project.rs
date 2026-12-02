//! The project policy types shared between the Agent_Loop and the Shell.
//!
//! The Shell owns a [`ProjectSession`] for the window and hands each Turn a
//! snapshot; `ai-host` never creates a project from model input. The DTOs here
//! keep `plugin-host` out of `ai-host`'s dependency list: the Shell maps a
//! `plugin_host::Diagnostic` into a [`DiagnosticDto`] before it reaches a Tool
//! result.

use engine_core::VfsPath;
use view_model::assistant::{ConversationId, StepId};
use view_model::project::PluginOrigin;

use crate::provider::ToolResult;
use crate::tools::project::args::{
    CreatePluginArgs, DeletePluginArgs, DeletePluginFileArgs, ForkPluginArgs, OpenPluginArgs,
    PatchPluginFileArgs, PeekFileArgs, PeekFolderArgs, PreviewRenderArgs, ReadPluginFileArgs,
    RenamePluginFileArgs, SampleDataArgs, SetManifestArgs, TestScraperArgs, WritePluginFileArgs,
};
use crate::tools::project::paths::PluginIdArg;

/// One Structured_Diagnostic as the model reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticDto {
    /// `error` or `warning`.
    pub severity: String,
    /// The plugin-relative file, when the host reported one.
    pub file: Option<String>,
    /// The 1-based line, when the host reported one.
    pub line: Option<u32>,
    /// The phase that reported it, such as `render` or `load`.
    pub phase: String,
    /// The message, without a native path.
    pub message: String,
}

/// The project a Turn sees in its context (Requirement 18.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectContext {
    /// The plugin id.
    pub plugin: PluginIdArg,
    /// Where the plugin comes from.
    pub origin: PluginOrigin,
    /// How the project relates to its Saved_Plugin.
    pub status: view_model::project::ProjectStatus,
    /// The Draft's files with their sizes.
    pub files: Vec<(String, u64)>,
    /// The newest Structured_Diagnostics, at most five.
    pub diagnostics: Vec<DiagnosticDto>,
    /// The views the plugin installs.
    pub views: Vec<ProjectView>,
    /// The view the user is looking at, whichever plugin it belongs to.
    pub active_view: Option<ActiveView>,
}

/// One view of the open project's plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectView {
    /// The view id inside the plugin, for example `details`.
    pub id: String,
    /// The title the view switcher shows.
    pub title: String,
    /// The draft file that holds the view, when it follows the `views/<id>.lua`
    /// layout the Starters use.
    pub file: Option<String>,
    /// Whether this view is the one on screen.
    pub active: bool,
}

/// The view on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveView {
    /// The view's address, `<plugin>.<view>`.
    pub address: String,
    /// The title the view switcher shows.
    pub title: String,
    /// The display name of the plugin that owns it.
    pub plugin_name: String,
    /// Whether the plugin is the open project's plugin.
    pub in_project: bool,
}

/// The project a Turn may edit. The Shell builds it; `ai-host` never creates
/// one from model input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenProject {
    /// The plugin id.
    pub plugin: PluginIdArg,
    /// Where the plugin comes from.
    pub origin: PluginOrigin,
    /// `<Data_Directory>/plugin-drafts/<id>`.
    pub draft_dir: VfsPath,
    /// The Conversation that owns the project (18.1).
    pub conversation: ConversationId,
}

/// The project policy the Shell keeps across Turns (Requirement 9.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSession {
    /// `<Data_Directory>/plugin-drafts`, the only folder `EditDraft` targets.
    pub drafts_root: VfsPath,
    /// The User_Plugin_Directory, named in Save and delete cards.
    pub user_plugins: VfsPath,
    /// The open project, when there is one.
    pub open: Option<OpenProject>,
}

impl ProjectSession {
    /// Whether `target` lies inside the open project's Draft_Directory.
    pub fn targets_open_draft(&self, target: &VfsPath) -> bool {
        self.open
            .as_ref()
            .is_some_and(|project| target.is_within(&project.draft_dir))
    }

    /// The Draft_Directory an id would use under `drafts_root`.
    pub fn draft_dir_for(&self, id: &PluginIdArg) -> Option<VfsPath> {
        self.drafts_root.join(id.as_str()).ok()
    }
}

/// Whether an edit batch is the last edit of one model response.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EditBatch {
    /// The Shell runs the one Draft_Reload and the full Edit_Report only when
    /// this is true.
    pub last: bool,
}

/// One project Tool call the gate already allowed.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectCall {
    /// The Step the result belongs to.
    pub step: StepId,
    /// The typed request.
    pub request: ProjectRequest,
    /// Where this call sits in its model response.
    pub batch: EditBatch,
}

impl ProjectCall {
    /// Whether this request changes the Draft.
    pub fn is_edit(&self) -> bool {
        matches!(
            self.request,
            ProjectRequest::Write(_)
                | ProjectRequest::Patch(_)
                | ProjectRequest::DeleteFile(_)
                | ProjectRequest::Rename(_)
                | ProjectRequest::SetManifest(_)
        )
    }
}

/// One project Tool request, carrying its typed arguments.
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectRequest {
    /// `list_plugins`.
    ListPlugins,
    /// `create_plugin`.
    Create(CreatePluginArgs),
    /// `open_plugin`.
    Open(OpenPluginArgs),
    /// `fork_plugin`.
    Fork(ForkPluginArgs),
    /// `list_plugin_files`.
    ListFiles,
    /// `read_plugin_file`.
    ReadFile(ReadPluginFileArgs),
    /// `write_plugin_file`.
    Write(WritePluginFileArgs),
    /// `patch_plugin_file`.
    Patch(PatchPluginFileArgs),
    /// `delete_plugin_file`.
    DeleteFile(DeletePluginFileArgs),
    /// `rename_plugin_file`.
    Rename(RenamePluginFileArgs),
    /// `set_manifest`.
    SetManifest(SetManifestArgs),
    /// `get_diagnostics`.
    Diagnostics,
    /// `validate_plugin`.
    Validate,
    /// `preview_render`.
    Preview(PreviewRenderArgs),
    /// `sample_data`.
    SampleData(SampleDataArgs),
    /// `peek_file`.
    PeekFile(PeekFileArgs),
    /// `peek_folder`.
    PeekFolder(PeekFolderArgs),
    /// `test_scraper`.
    TestScraper(TestScraperArgs),
    /// `save_plugin`: the Shell builds the Save summary and token.
    SaveSummary,
    /// `delete_plugin`: the Shell builds the Trash summary and token.
    DeleteSummary(DeletePluginArgs),
    /// The user approved a card; commit the token.
    Commit(WriteToken),
    /// `discard_draft`.
    Discard,
}

/// One Permission a Save card lists (Requirement 47.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionLine {
    /// The manifest spelling.
    pub permission: String,
    /// The text the card shows.
    pub description: String,
    /// Whether the plugin already has it.
    pub granted: bool,
}

/// What a Save or delete card shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteSummary {
    /// The plugin id.
    pub plugin: PluginIdArg,
    /// The target folder, or the folder to Trash.
    pub target: VfsPath,
    /// Files that do not exist yet, with their sizes.
    pub added: Vec<(String, u64)>,
    /// Files that change, with their sizes.
    pub changed: Vec<(String, u64)>,
    /// Draft files the Saved_Plugin does not have.
    pub removed: Vec<String>,
    /// Whether this is a delete card rather than a Save card.
    pub delete: bool,
    /// The Permissions the Draft declares, and whether each is granted.
    pub permissions: Vec<PermissionLine>,
}

/// The proof that a Save or delete card was built from this Draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteToken {
    /// The plugin id the card named.
    pub plugin: PluginIdArg,
    /// The Draft's content hash when the summary was built; `None` for a
    /// delete card, which never reads the Draft.
    pub draft_hash: Option<String>,
}

/// What the Shell answered for one project call.
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectOutcome {
    /// A plain Tool result.
    Result(ToolResult),
    /// The result of `create_plugin`, `open_plugin` or `fork_plugin`.
    Opened {
        /// The Tool result.
        result: ToolResult,
        /// The project the gate now allows edits on.
        project: OpenProject,
    },
    /// The result of `discard_draft`.
    Closed {
        /// The Tool result.
        result: ToolResult,
    },
    /// A Save or delete card the gate must show.
    NeedsApproval {
        /// What the card lists.
        summary: WriteSummary,
        /// What an approved commit must present.
        token: WriteToken,
    },
}
