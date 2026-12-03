//! Commands: the asynchronous work the `Update_Function` asks the runner to
//! do, and the runner that performs it.
//!
//! The runner is the only place that touches the filesystem. It runs every
//! Command on the Async_Runtime and sends the resulting `Msg` values to a
//! sink; the `Update_Function` never sees a `Vfs` (Requirement 2.6).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use engine_core::{EntryKind, ListOptions, ProviderId, ReadOptions, Vfs, VfsPath, WatchOptions};
use plugin_host::{FsAccess, Responses, RuntimeConfig};
use tokio::sync::mpsc::UnboundedSender;
use view_host::Effect;
use view_model::value::ChildCount;

use crate::assistant::commands::SecretDraft;
use crate::message::{Msg, Reply};
use crate::state::CancelToken;

/// Why the shell asked for a `stat` (design `Command::Stat`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatIntent {
    /// A path the user typed: navigate only when it is a folder
    /// (Requirements 5.3, 5.4).
    TypedPath,
    /// The nearest existing ancestor of the folder that disappeared
    /// (Requirements 7.1, 7.2).
    Recovery {
        /// The folder whose listing failed with `NotFound`.
        missing: VfsPath,
    },
}

/// One selected file the next message carries to the model.
///
/// Only the handle: the runner reads the bytes off the UI thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentRequest {
    /// The file.
    pub path: VfsPath,
    /// The file's name, for the model's own labels and for warnings.
    pub name: String,
    /// What the file is.
    pub kind: view_model::attachment::AttachmentKind,
}

/// A kept tool result and what the journal says about it, for the runner to
/// check against the disk when a turn starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarlierCheck {
    /// The result.
    pub entry: crate::assistant::memory::Remembered,
    /// Whether the change journal already marked it changed.
    pub journal_changed: bool,
}

/// One unit of work for the Command runner.
///
/// Every variant is plain data; the handles a runner needs stay in the runner.
#[allow(
    clippy::large_enum_variant,
    reason = "a Command is built once and moved once through a channel; boxing the \
              large variants would add an allocation and a deref at every use for no gain"
)]
pub enum Command {
    /// Read the Places the engine can start browsing from.
    Roots,
    /// Apply effects the frame reducer returned to the widgets.
    RunFrameEffects(Vec<Effect>),
    /// Start the Plugin_Runtime on a dedicated thread (Requirement 10.2).
    StartPlugins {
        /// The Plugin_Directory override list; empty means resolve them.
        roots: Vec<PathBuf>,
        /// The user plugin directory under the Config_Directory.
        user_plugins: PathBuf,
    },
    /// Read Responses on the Async_Runtime and deliver each in receive order
    /// (Requirement 10.8).
    PumpResponses(Responses),
    /// Open the Watch of the Location before listing it (Requirement 8.1).
    OpenWatch {
        /// The load generation the watch belongs to.
        generation: u64,
        /// The folder to watch.
        path: VfsPath,
    },
    /// Close the open Watch, because the Shell left its Location
    /// (Requirement 8.6).
    CloseWatch {
        /// The generation that replaced the watch's own.
        generation: u64,
    },
    /// One page of a Location listing (Requirement 8.2).
    ListPage {
        /// The load generation the page belongs to.
        generation: u64,
        /// The listing epoch the page belongs to.
        epoch: u64,
        /// The folder to list.
        path: VfsPath,
        /// The cursor of the page; absent for the first page.
        cursor: Option<String>,
    },
    /// Add up the size of every file inside the selected folders.
    MeasureFolders {
        /// This walk's generation.
        generation: u64,
        /// The current generation; the walk stops once it moves on.
        current: std::sync::Arc<std::sync::atomic::AtomicU64>,
        /// The folders to walk.
        paths: Vec<VfsPath>,
    },
    /// One `stat` on the Async_Runtime (Requirements 5.3, 7.2).
    Stat {
        /// The path to examine.
        path: VfsPath,
        /// Why it is examined.
        intent: StatIntent,
    },
    /// Decode one thumbnail on the Async_Runtime (Requirement 35).
    DecodeThumb {
        /// The Thumbnail_Cache generation the decode belongs to.
        generation: u64,
        /// The cache key.
        key: crate::thumbs::ThumbKey,
        /// The file to read.
        path: VfsPath,
        /// The persistent cache file this decode reads or writes.
        cache: Option<std::path::PathBuf>,
    },
    /// Load one SVG entry's bytes for the image slot.
    LoadSvgThumb {
        /// The Thumbnail_Cache generation the load belongs to.
        generation: u64,
        /// The cache key.
        key: crate::thumbs::ThumbKey,
        /// The file to read.
        path: VfsPath,
    },
    /// Build one spreadsheet's sheet preview on the Async_Runtime.
    LoadSheetThumb {
        /// The Thumbnail_Cache generation the load belongs to.
        generation: u64,
        /// The cache key.
        key: crate::thumbs::ThumbKey,
        /// The file to read.
        path: VfsPath,
        /// The persistent cache file this preview reads or writes.
        cache: Option<std::path::PathBuf>,
    },
    /// One page of an expanded folder's child listing (Requirement 13.1).
    ListChild {
        /// The load generation the page belongs to.
        generation: u64,
        /// The expanded folder's Session_Id.
        dir: plugin_host::SessionId,
        /// The folder to list.
        path: VfsPath,
        /// The cursor of the page; absent for the first page.
        cursor: Option<String>,
        /// Whether this listing re-opens a folder renamed while expanded, so
        /// the template is told to stay expanded once its children arrive
        /// (Requirement 13.6).
        reopen: bool,
    },
    /// Count a folder's entries, cut at the Child_Count maximum.
    CountChildren {
        /// The Child_Counts generation the request belongs to.
        generation: u64,
        /// The folder's Session_Id.
        id: plugin_host::SessionId,
        /// The folder to list.
        path: VfsPath,
        /// Whether the Location's hidden rule includes hidden entries.
        include_hidden: bool,
    },
    /// Measure one folder's recursive size for a `folders = "size"` column.
    MeasureFolderSize {
        /// The Folder_Size generation the request belongs to.
        generation: u64,
        /// The folder's Session_Id.
        id: plugin_host::SessionId,
        /// The folder to walk.
        path: VfsPath,
        /// Whether the Location's hidden rule includes hidden entries.
        include_hidden: bool,
    },
    /// Run the view area's restore operations as widget tasks
    /// (Requirement 12.1).
    RunRestore(Vec<view_host::view_area::memory::RestoreOp>),
    /// Create one folder with the name exactly as given (Requirement 18.2).
    CreateDir {
        /// The load generation the request belongs to.
        generation: u64,
        /// The folder to create inside.
        parent: VfsPath,
        /// The name, already trimmed by the frame and never normalised here.
        name: String,
    },
    /// Create one empty file with the name exactly as given; an existing
    /// entry of that name is never replaced.
    CreateFile {
        /// The load generation the request belongs to.
        generation: u64,
        /// The folder to create inside.
        parent: VfsPath,
        /// The name, already trimmed by the frame.
        name: String,
    },
    /// Rename one entry (Requirement 18.8).
    Rename {
        /// The load generation the request belongs to.
        generation: u64,
        /// The entry's path.
        path: VfsPath,
        /// The new name, exactly as given.
        name: String,
    },
    /// Start one file operation and pump its events (Requirements 17.2, 17.3).
    StartOperation {
        /// The load generation the request belongs to.
        generation: u64,
        /// What the operation does.
        request: engine_core::OperationRequest,
        /// The token the task cancels the handle through (Requirement 17.9).
        cancel: CancelToken,
    },
    /// Open one resolved path in its default application
    /// (Requirement 22.1).
    OpenInDefaultApp {
        /// The path `Runtime::resolve` returned.
        path: VfsPath,
    },
    /// Create the user plugin directory when it is missing, then open it in the
    /// platform's default application (Requirement 12.8).
    OpenPluginDirectory {
        /// The user plugin directory under the Config_Directory.
        directory: PathBuf,
    },
    /// Read the Settings_File (Requirement 23.3).
    LoadSettings {
        /// The file to read.
        path: PathBuf,
    },
    /// Read the Grant_Store at startup (Requirement 47.2).
    LoadGrants {
        /// The file to read.
        path: PathBuf,
    },
    /// Write the Grant_Store by a temporary file and a rename.
    StoreGrants {
        /// The file to write.
        path: PathBuf,
        /// The grants to write.
        grants: plugin_host::GrantSet,
    },
    /// Write the Settings_File by a temporary file and a rename
    /// (Requirements 23.6, PD-9).
    StoreSettings {
        /// The file to write.
        path: PathBuf,
        /// The accepted values to write.
        settings: crate::settings::Settings,
        /// The write's position in the write order, so a write that finished
        /// after a newer one cannot replace it.
        seq: u64,
    },
    /// Start the Assistant_Runtime on the Async_Runtime (Requirement 31.1).
    StartAssistant,
    /// Read assistant events and deliver each in receive order
    /// (Requirement 31.2).
    PumpAssistant(ai_host::AssistantEvents),
    /// Test one connection with a single 15-second limit (PD-6).
    AssistantTestConnection {
        /// The test generation.
        generation: u64,
        /// The connection and its key.
        connection: Box<ai_host::ConnectionSecret>,
        /// The edited Connection whose saved key the test uses when the key
        /// field was left empty (Requirement 8.7).
        stored_key: Option<view_model::assistant::ConnectionId>,
    },
    /// List one saved Connection's models with its saved key, for the
    /// composer's model picker.
    AssistantListModels {
        /// The saved Connection.
        connection: view_model::assistant::Connection,
    },
    /// Save a key and then the Settings_File, rolling the key back when the
    /// settings write fails (Requirement 7.13).
    AssistantSaveConnection {
        /// The Setup generation.
        generation: u64,
        /// The saved connection description.
        connection: view_model::assistant::Connection,
        /// The key to write, or the existing key when editing with an empty
        /// field.
        secret: Option<SecretDraft>,
        /// The key the edited connection had before, for a rollback.
        previous_secret: Option<SecretDraft>,
        /// Whether this saves an existing Connection.
        editing: bool,
        /// The Settings the save commits.
        settings: crate::settings::Settings,
        /// The Settings_File.
        path: PathBuf,
        /// The write's position in the write order.
        seq: u64,
    },
    /// Queue one Turn on the Assistant_Runtime (Requirement 11.1).
    AssistantStartTurn {
        /// The runtime handle.
        handle: ai_host::AssistantHandle,
        /// The Turn's identity.
        turn: view_model::assistant::TurnId,
        /// The conversation before the Turn.
        conversation: view_model::assistant::Conversation,
        /// The fixed context and scope. Boxed: it is far larger than every
        /// other variant, and `Command` values queue in bulk.
        context: Box<ai_host::TurnContext>,
        /// The saved connection; the runner reads its key.
        connection: view_model::assistant::Connection,
        /// The User_Instructions file, when one is configured.
        instructions: Option<PathBuf>,
        /// The Grants already held for this Turn.
        grants: Vec<ai_host::Grant>,
        /// The provider-spelled reasoning effort, when one was chosen.
        effort: Option<String>,
        /// The selected files that travel with the message.
        attachments: Vec<AttachmentRequest>,
        /// Images pasted into the composer, as RGBA pixels.
        pasted: Vec<view_host::frame::assistant::state::PastedImage>,
        /// The results kept from earlier turns, to be checked against the disk.
        earlier: Vec<EarlierCheck>,
        /// API reference topics already read in this conversation.
        reference: Vec<(String, String)>,
    },
    /// Stop one Turn.
    AssistantStop {
        /// The runtime handle.
        handle: ai_host::AssistantHandle,
        /// The Turn to stop.
        turn: view_model::assistant::TurnId,
    },
    /// Save the open Conversation through the Chat_Store.
    AssistantSaveChat {
        /// The store under the Data_Directory.
        store: ai_host::ChatStore,
        /// The conversation to save.
        conversation: view_model::assistant::Conversation,
    },
    /// Open one `http` or `https` URL in the platform browser.
    OpenUrl {
        /// The URL, already checked by the panel.
        url: String,
    },
    /// Open one checked Uri_Action (Requirement 37.5).
    OpenUri {
        /// The URI that passed every check.
        uri: crate::uri::CheckedUri,
    },
    /// Start the resolved application with one argument (Requirement 49.6).
    OpenWith {
        /// The program to start.
        program: std::path::PathBuf,
        /// The entry's native path, as the only argument.
        argument: std::ffi::OsString,
    },
    /// Perform one read tool call on the Async_Runtime (Requirement 15.2).
    AssistantToolRead {
        /// The Turn's Scope_Folder.
        scope: VfsPath,
        /// Whether hidden entries are visible.
        show_hidden: bool,
        /// The already-decided call.
        request: ai_host::ToolRequest,
        /// The reply the Turn waits on.
        reply: tokio::sync::oneshot::Sender<ai_host::ToolResult>,
    },
    /// Run one approved Plan on the Async_Runtime (Requirement 15.5).
    AssistantRunPlan {
        /// The immutable approved Plan.
        plan: Box<ai_host::ApprovedPlan>,
        /// The reply the Turn waits on.
        reply: tokio::sync::oneshot::Sender<Vec<ai_host::PlanOutcome>>,
    },
    /// Run one project Tool's IO on the Async_Runtime.
    AssistantProjectIo {
        /// The Turn that asked, or `None` for a Panel action.
        turn: Option<view_model::assistant::TurnId>,
        /// The typed project call.
        call: ai_host::ProjectCall,
        /// The project policy snapshot.
        session: ai_host::ProjectSession,
        /// The Turn's Scope_Folder, for `peek_*`.
        scope: VfsPath,
        /// The source plugin directory for `open_plugin` and `fork_plugin`.
        source_dir: Option<PathBuf>,
        /// The Reader pool, for `peek_file`.
        reader: Option<plugin_host::ReaderPool>,
        /// The reply the Turn waits on.
        reply: tokio::sync::oneshot::Sender<ai_host::ProjectOutcome>,
    },
    /// Start one Draft_Reload after the debounce window.
    AssistantDraftReload {
        /// The Turn the edit belongs to.
        turn: view_model::assistant::TurnId,
        /// The prepared Draft.
        prepared: Box<plugin_host::PreparedPlugin>,
        /// How long to wait.
        delay: std::time::Duration,
    },
    /// Wait for the answer of a Panel project action and send it back.
    AssistantAwaitPanel {
        /// The answer the project request produces.
        answer: tokio::sync::oneshot::Receiver<ai_host::ProjectOutcome>,
    },
    /// Read the Project_Store at start.
    AssistantLoadProjects {
        /// `<Data_Directory>/plugin-projects`.
        root: VfsPath,
    },
    /// Write one Project_Store record.
    AssistantSaveProjectRecord {
        /// `<Data_Directory>/plugin-projects`.
        root: VfsPath,
        /// The record.
        record: crate::assistant::project::ProjectRecord,
    },
    /// Delete the record of a discarded Draft.
    AssistantRemoveProjectRecord {
        /// `<Data_Directory>/plugin-projects`.
        root: VfsPath,
        /// The plugin id whose record goes.
        plugin: String,
    },
    /// Delete a plugin the user owns, after confirmation: the plugin folder
    /// moves to the Trash and its draft folder and project record go.
    AssistantDeletePlugin {
        /// The plugin id.
        plugin: String,
        /// `<Config_Directory>/plugins`.
        user_plugins: VfsPath,
        /// `<Data_Directory>/plugin-drafts`.
        drafts: VfsPath,
        /// `<Data_Directory>/plugin-projects`.
        records: VfsPath,
    },
    /// Revert the open Draft to its Saved_Plugin.
    AssistantRevert {
        /// The project policy snapshot.
        session: ai_host::ProjectSession,
    },
    /// Resolve this Turn's inline code spans against the Scope_Folder.
    AssistantResolveLinks {
        /// The Turn's Scope_Folder.
        scope: VfsPath,
        /// The candidate code spans.
        texts: Vec<String>,
    },
    /// Load the History list from the Chat_Store.
    AssistantHistoryLoad {
        /// The store under the Data_Directory.
        store: ai_host::ChatStore,
    },
    /// Open one saved Conversation.
    AssistantHistoryOpen {
        /// The store under the Data_Directory.
        store: ai_host::ChatStore,
        /// The Conversation to open.
        id: view_model::assistant::ConversationId,
    },
    /// Rename one saved Conversation.
    AssistantHistoryRename {
        /// The store under the Data_Directory.
        store: ai_host::ChatStore,
        /// The Conversation.
        id: view_model::assistant::ConversationId,
        /// The new title.
        title: String,
    },
    /// Delete one saved Conversation.
    AssistantHistoryDelete {
        /// The store under the Data_Directory.
        store: ai_host::ChatStore,
        /// The Conversation.
        id: view_model::assistant::ConversationId,
    },
    /// Delete every saved Conversation.
    AssistantHistoryClear {
        /// The store under the Data_Directory.
        store: ai_host::ChatStore,
    },
    /// Remove one Connection: its key first, then its settings entry.
    AssistantRemoveConnection {
        /// The Connection to remove.
        id: view_model::assistant::ConnectionId,
    },
    /// `stat` one inline-code file link and report the entry.
    AssistantFileLink {
        /// The Turn's Scope_Folder.
        scope: VfsPath,
        /// The link text.
        path: String,
    },
}

/// What a Command needs to reach the outside world.
///
/// The `Vfs` is the Shell's one engine and the `Handle` belongs to the
/// Async_Runtime the Shell owns outside `AppState`. A raw platform handle and
/// an `mlua::Lua` value never appear here (Requirement 2.9); the Opener is the
/// only way a path is handed to the platform.
#[derive(Clone)]
pub struct RunnerCtx {
    /// The engine every filesystem Command uses.
    pub vfs: Arc<dyn Vfs>,
    /// A handle onto the Shell's Async_Runtime.
    pub handle: tokio::runtime::Handle,
    /// The load generation of the Watch the Shell wants open.
    ///
    /// The task that owns the open `WatchHandle` selects on this value and on
    /// the stream, so bumping it closes the previous watch promptly without
    /// the `Update_Function` ever touching a handle (Requirement 8.6).
    pub watch_generation: tokio::sync::watch::Sender<u64>,
    /// Set by the operation task when it ends, so bounded teardown can wait
    /// for its `Finished` without reading replies (Requirement 3.4).
    pub operation_done: Arc<AtomicBool>,
    /// The Opener every `OpenInDefaultApp` Command uses (Requirement 22.4).
    pub opener: Arc<dyn crate::opener_impl::Opener>,
    /// The Launcher every `OpenWith` Command uses (Requirement 49.6).
    pub launcher: Arc<dyn crate::open_with::Launcher>,
    /// The provider the Assistant_Runtime uses.
    pub assistant_provider: Option<Arc<dyn ai_host::ProviderClient>>,
    /// The Key_Store, when a test supplies a memory double.
    pub key_store: Option<Arc<dyn ai_host::KeyStore>>,
}

impl RunnerCtx {
    /// Builds a context from the Shell's engine and runtime handle.
    #[must_use]
    pub fn new(vfs: Arc<dyn Vfs>, handle: tokio::runtime::Handle) -> Self {
        let (watch_generation, _receiver) = tokio::sync::watch::channel(0);
        Self {
            vfs,
            handle,
            watch_generation,
            operation_done: Arc::new(AtomicBool::new(true)),
            opener: Arc::new(crate::opener_impl::SystemOpener),
            launcher: Arc::new(crate::open_with::SystemLauncher),
            assistant_provider: None,
            key_store: None,
        }
    }

    /// Installs the provider the Assistant_Runtime starts with.
    #[must_use]
    pub fn with_assistant_provider(mut self, provider: Arc<dyn ai_host::ProviderClient>) -> Self {
        self.assistant_provider = Some(provider);
        self
    }

    /// Installs a Key_Store double, which the e2e suite does.
    #[must_use]
    pub fn with_key_store(mut self, store: Arc<dyn ai_host::KeyStore>) -> Self {
        self.key_store = Some(store);
        self
    }

    /// Installs a different Opener, which the e2e suite does.
    #[must_use]
    pub fn with_opener(mut self, opener: Arc<dyn crate::opener_impl::Opener>) -> Self {
        self.opener = opener;
        self
    }

    /// Installs a Launcher double, which the e2e suite does.
    #[must_use]
    pub fn with_launcher(mut self, launcher: Arc<dyn crate::open_with::Launcher>) -> Self {
        self.launcher = launcher;
        self
    }

    /// Whether the last operation task has ended.
    #[must_use]
    pub fn operation_finished(&self) -> bool {
        self.operation_done.load(Ordering::SeqCst)
    }
}

/// Whether a watch task's generation was replaced before it started.
///
/// A `tokio::sync::watch` receiver starts at the version current when it
/// subscribed, so a task that only waits for the next change would never close
/// a watch that a newer `OpenWatch` or `CloseWatch` already replaced.
fn superseded(changes: &tokio::sync::watch::Receiver<u64>, generation: u64) -> bool {
    *changes.borrow() != generation
}

/// The History rows one Chat_Store reports, newest first.
fn history_rows(store: &ai_host::ChatStore) -> Vec<view_host::frame::assistant::HistoryRow> {
    let entries = store.list().unwrap_or_default();
    let mut rows: Vec<view_host::frame::assistant::HistoryRow> = entries
        .into_iter()
        .map(|entry| match entry {
            ai_host::ChatEntry::Saved(summary) => view_host::frame::assistant::HistoryRow {
                id: Some(summary.id),
                title: summary.title,
                mode: summary.mode,
                changed_at_ms: summary.changed_at_ms,
                damaged: false,
                project: summary.project,
            },
            ai_host::ChatEntry::Damaged {
                path,
                modified_at_ms,
            } => view_host::frame::assistant::HistoryRow {
                id: None,
                title: path,
                mode: view_model::assistant::Mode::Assist,
                changed_at_ms: modified_at_ms.unwrap_or(0),
                damaged: true,
                project: None,
            },
        })
        .collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.changed_at_ms));
    rows
}

/// Makes sure `directory` exists, then hands it to the Opener
/// (Requirement 12.8).
///
/// The Config_Directory is created lazily, so the user plugin directory may
/// not exist yet when the Shell is asked to open it. Creating it keeps the
/// request meaningful instead of failing with "no such file or directory";
/// any failure to create or open it is reported to the user.
fn open_plugin_directory(
    directory: &Path,
    opener: &dyn crate::opener_impl::Opener,
) -> std::result::Result<(), crate::opener_impl::OpenError> {
    use crate::opener_impl::OpenError;

    std::fs::create_dir_all(directory)
        .map_err(|error| OpenError::new(format!("{}: {error}", directory.display())))?;
    let path = VfsPath::new(ProviderId::new(crate::engine::PROVIDER_ID), directory)
        .map_err(|error| OpenError::new(format!("{}: {error}", directory.display())))?;
    opener.open(&path)
}

/// The safe text for a Key_Store failure (Requirement 7.13).
fn error_text_key(error: &ai_host::KeyStoreError) -> String {
    error.to_string()
}

/// Reads and decodes one thumbnail off the UI_Thread (Requirement 35).
async fn decode_thumb(
    vfs: &Arc<dyn Vfs>,
    path: &VfsPath,
    bucket: view_model::template::ThumbBucket,
    cache: Option<std::path::PathBuf>,
) -> std::result::Result<crate::thumbs::Rgba, crate::thumbs::ThumbFailure> {
    use crate::thumbs::{MAX_INPUT_BYTES, ThumbFailure};
    if let Some(cache) = &cache
        && let Some(rgba) = crate::thumbs::read_cached(cache)
    {
        return Ok(rgba);
    }
    let entry = vfs.stat(path).await.map_err(|_| ThumbFailure::Read)?;
    if entry.kind != EntryKind::File {
        return Err(ThumbFailure::NotAFile);
    }
    if entry.size.is_some_and(|size| size > MAX_INPUT_BYTES) {
        return Err(ThumbFailure::TooLarge);
    }
    let max_bytes = entry.size.unwrap_or(MAX_INPUT_BYTES).min(MAX_INPUT_BYTES);
    let read = vfs
        .read(
            path,
            ReadOptions {
                offset: 0,
                max_bytes,
            },
        )
        .await
        .map_err(|_| ThumbFailure::Read)?;
    if !read.eof {
        return Err(ThumbFailure::TooLarge);
    }
    let bytes = read.bytes;
    let rgba = tokio::task::spawn_blocking(move || crate::thumbs::decode(bytes, bucket))
        .await
        .map_err(|_| ThumbFailure::Decode)??;
    if let Some(cache) = cache {
        crate::thumbs::write_cached(&cache, &rgba);
    }
    Ok(rgba)
}

/// Reads one SVG's bytes, bounded like a raster thumbnail. A file that is not
/// clearly SVG is reported as a decode failure rather than handed to the
/// renderer.
async fn load_svg(
    vfs: &Arc<dyn Vfs>,
    path: &VfsPath,
) -> std::result::Result<Vec<u8>, crate::thumbs::ThumbFailure> {
    use crate::thumbs::{MAX_INPUT_BYTES, ThumbFailure};
    let entry = vfs.stat(path).await.map_err(|_| ThumbFailure::Read)?;
    if entry.kind != EntryKind::File {
        return Err(ThumbFailure::NotAFile);
    }
    if entry.size.is_some_and(|size| size > MAX_INPUT_BYTES) {
        return Err(ThumbFailure::TooLarge);
    }
    let max_bytes = entry.size.unwrap_or(MAX_INPUT_BYTES).min(MAX_INPUT_BYTES);
    let read = vfs
        .read(
            path,
            ReadOptions {
                offset: 0,
                max_bytes,
            },
        )
        .await
        .map_err(|_| ThumbFailure::Read)?;
    if !read.eof {
        return Err(ThumbFailure::TooLarge);
    }
    let head =
        String::from_utf8_lossy(&read.bytes[..read.bytes.len().min(512)]).to_ascii_lowercase();
    if !head.contains("<svg") {
        return Err(ThumbFailure::Decode);
    }
    Ok(read.bytes)
}

/// Builds one spreadsheet's sheet preview as a bitmap, or reads it from the
/// persistent cache. The parse and the rasterising run on a blocking thread
/// under the Reader's own bounds, so a large or damaged workbook never stalls
/// navigation or the frame being drawn.
async fn load_sheet(
    vfs: &Arc<dyn Vfs>,
    path: &VfsPath,
    bucket: view_model::template::ThumbBucket,
    cache: Option<std::path::PathBuf>,
) -> std::result::Result<crate::thumbs::Rgba, crate::thumbs::ThumbFailure> {
    use crate::thumbs::{MAX_INPUT_BYTES, ThumbFailure};
    if let Some(cache) = &cache
        && let Some(rgba) = crate::thumbs::read_cached(cache)
    {
        return Ok(rgba);
    }
    let entry = vfs.stat(path).await.map_err(|_| ThumbFailure::Read)?;
    if entry.kind != EntryKind::File {
        return Err(ThumbFailure::NotAFile);
    }
    if entry.size.is_some_and(|size| size > MAX_INPUT_BYTES) {
        return Err(ThumbFailure::TooLarge);
    }
    let max_bytes = entry.size.unwrap_or(MAX_INPUT_BYTES).min(MAX_INPUT_BYTES);
    let read = vfs
        .read(
            path,
            ReadOptions {
                offset: 0,
                max_bytes,
            },
        )
        .await
        .map_err(|_| ThumbFailure::Read)?;
    if !read.eof {
        return Err(ThumbFailure::TooLarge);
    }
    let ext = path
        .as_path()
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let bytes = read.bytes;
    let rgba =
        tokio::task::spawn_blocking(move || crate::thumbs::sheet_preview(&bytes, &ext, bucket))
            .await
            .map_err(|_| ThumbFailure::Decode)??;
    if let Some(cache) = cache {
        crate::thumbs::write_cached(&cache, &rgba);
    }
    Ok(rgba)
}

/// Entries a folder-size walk visits before it reports "at least" and stops,
/// so selecting a drive root does not walk the whole disk.
const FOLDER_SIZE_ENTRY_LIMIT: u64 = 2_000_000;

/// How often a running walk reports the bytes counted so far.
const FOLDER_SIZE_PROGRESS: std::time::Duration = std::time::Duration::from_millis(250);

/// Walks `paths` through the engine and reports the total file size.
///
/// Links are counted but never followed (the engine reports them without
/// following), so a cycle cannot trap the walk. A folder that cannot be read
/// is skipped and makes the result "at least". The walk stops quietly once
/// `current` moves past `generation`, i.e. when the selection changed.
async fn measure_folders(
    vfs: Arc<dyn Vfs>,
    generation: u64,
    current: Arc<std::sync::atomic::AtomicU64>,
    paths: Vec<VfsPath>,
    sink: UnboundedSender<Msg>,
) {
    use view_host::frame::state::FolderSize;
    let stale = || current.load(Ordering::SeqCst) != generation;
    let mut pending = paths;
    let mut bytes: u64 = 0;
    let mut visited: u64 = 0;
    let mut complete = true;
    let mut last_report = std::time::Instant::now();
    'walk: while let Some(folder) = pending.pop() {
        let mut cursor = None;
        loop {
            if stale() {
                return;
            }
            let options = engine_core::ListOptions {
                include_hidden: true,
                cursor,
                ..engine_core::ListOptions::default()
            };
            let Ok(page) = vfs.list(&folder, options).await else {
                complete = false;
                break;
            };
            for entry in page.entries {
                visited += 1;
                match entry.kind {
                    engine_core::EntryKind::Directory => pending.push(entry.path),
                    engine_core::EntryKind::File => {
                        bytes = bytes.saturating_add(entry.size.unwrap_or(0));
                    }
                    _ => {}
                }
            }
            if visited >= FOLDER_SIZE_ENTRY_LIMIT {
                complete = false;
                break 'walk;
            }
            if last_report.elapsed() >= FOLDER_SIZE_PROGRESS {
                last_report = std::time::Instant::now();
                let _ = sink.send(Msg::Reply(Reply::FolderSize {
                    generation,
                    size: FolderSize::Measuring(bytes),
                }));
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
    }
    if stale() {
        return;
    }
    let size = if complete {
        FolderSize::Done(bytes)
    } else {
        FolderSize::AtLeast(bytes)
    };
    let _ = sink.send(Msg::Reply(Reply::FolderSize { generation, size }));
}

/// Runs one Command on the Async_Runtime and sends what it produced to `sink`.
///
/// The call itself only spawns: it makes no filesystem call and returns at
/// once, so the caller may be the UI thread. The work runs on the runtime's
/// worker and blocking threads, except `StartPlugins`, which uses a dedicated
/// `std::thread` because `Runtime::start` blocks (Requirement 10.2).
pub fn run(command: Command, ctx: RunnerCtx, sink: UnboundedSender<Msg>) {
    match command {
        Command::Roots => {
            ctx.handle.spawn(async move {
                let roots = ctx.vfs.roots().await;
                let _ = sink.send(Msg::Reply(Reply::Roots(roots)));
            });
        }
        Command::StartPlugins {
            roots,
            user_plugins,
        } => {
            let vfs = Arc::clone(&ctx.vfs);
            let handle = ctx.handle.clone();
            let failure = sink.clone();
            let spawned = std::thread::Builder::new()
                .name("morph-plugin-start".to_owned())
                .spawn(move || {
                    let config = RuntimeConfig {
                        plugin_roots: crate::config::plugin_directories(&roots, &user_plugins),
                        user_root: Some(user_plugins.clone()),
                        fs: Some(FsAccess { vfs, handle }),
                        ..RuntimeConfig::default()
                    };
                    let (runtime, responses) = plugin_host::Runtime::start(config);
                    let _ = sink.send(Msg::Reply(Reply::PluginsStarted {
                        runtime: Box::new(runtime),
                        responses,
                    }));
                });
            if let Err(error) = spawned {
                let _ = failure.send(Msg::Reply(Reply::CommandFailed {
                    what: format!("starting the plugin thread: {error}"),
                }));
            }
        }
        Command::PumpResponses(mut responses) => {
            ctx.handle.spawn(async move {
                while let Some(response) = responses.recv().await {
                    if sink.send(Msg::Response(response)).is_err() {
                        break;
                    }
                }
            });
        }
        Command::OpenWatch { generation, path } => {
            // Subscribe before the bump, and check the generation once the task
            // runs: a task that subscribed after a later bump would never see a
            // change and would stream its folder forever (a leaked watch).
            let changes = ctx.watch_generation.subscribe();
            let _ = ctx.watch_generation.send_replace(generation);
            ctx.handle.spawn(async move {
                let mut changes = changes;
                if superseded(&changes, generation) {
                    return;
                }
                let options = WatchOptions {
                    recursive: false,
                    debounce_ms: None,
                };
                let mut handle = match ctx.vfs.watch(&path, options).await {
                    Ok(handle) => {
                        let _ = sink.send(Msg::Reply(Reply::WatchOpened {
                            generation,
                            result: Ok(()),
                        }));
                        handle
                    }
                    Err(error) => {
                        let _ = sink.send(Msg::Reply(Reply::WatchOpened {
                            generation,
                            result: Err(error),
                        }));
                        return;
                    }
                };

                loop {
                    tokio::select! {
                        biased;
                        changed = changes.changed() => {
                            if changed.is_err() || *changes.borrow() != generation {
                                break;
                            }
                        }
                        event = handle.next() => match event {
                            Some(Ok(event)) => {
                                let message = Msg::Reply(Reply::WatchEvent { generation, event });
                                if sink.send(message).is_err() {
                                    break;
                                }
                            }
                            // The stream may still produce events, so keep
                            // reading (Requirement 8.12).
                            Some(Err(error)) => {
                                eprintln!("morph: the watch reported an error: {error}");
                            }
                            None => {
                                let _ = sink.send(Msg::Reply(Reply::WatchEnded { generation }));
                                break;
                            }
                        },
                    }
                }
                handle.close();
            });
        }
        Command::CloseWatch { generation } => {
            // Any live watch task sees a generation other than its own and
            // drops its handle, which releases the OS watch.
            let _ = ctx.watch_generation.send_replace(generation);
        }
        Command::ListPage {
            generation,
            epoch,
            path,
            cursor,
        } => {
            ctx.handle.spawn(async move {
                let options = engine_core::ListOptions {
                    include_hidden: true,
                    cursor,
                    ..engine_core::ListOptions::default()
                };
                let result = ctx.vfs.list(&path, options).await;
                let _ = sink.send(Msg::Reply(Reply::Listed {
                    generation,
                    epoch,
                    path,
                    result,
                }));
            });
        }
        Command::MeasureFolders {
            generation,
            current,
            paths,
        } => {
            ctx.handle.spawn(measure_folders(
                ctx.vfs.clone(),
                generation,
                current,
                paths,
                sink,
            ));
        }
        Command::Stat { path, intent } => {
            ctx.handle.spawn(async move {
                let result = ctx.vfs.stat(&path).await;
                let _ = sink.send(Msg::Reply(Reply::Stat {
                    path,
                    intent,
                    result,
                }));
            });
        }
        Command::DecodeThumb {
            generation,
            key,
            path,
            cache,
        } => {
            ctx.handle.spawn(async move {
                let result = decode_thumb(&ctx.vfs, &path, key.bucket, cache).await;
                let _ = sink.send(Msg::Reply(Reply::ThumbDecoded {
                    generation,
                    key,
                    result,
                }));
            });
        }
        Command::LoadSvgThumb {
            generation,
            key,
            path,
        } => {
            ctx.handle.spawn(async move {
                let result = load_svg(&ctx.vfs, &path).await;
                let _ = sink.send(Msg::Reply(Reply::SvgThumbLoaded {
                    generation,
                    key,
                    result,
                }));
            });
        }
        Command::LoadSheetThumb {
            generation,
            key,
            path,
            cache,
        } => {
            ctx.handle.spawn(async move {
                let result = load_sheet(&ctx.vfs, &path, key.bucket, cache).await;
                let _ = sink.send(Msg::Reply(Reply::ThumbDecoded {
                    generation,
                    key,
                    result,
                }));
            });
        }
        Command::ListChild {
            generation,
            dir,
            path,
            cursor,
            reopen,
        } => {
            ctx.handle.spawn(async move {
                let options = engine_core::ListOptions {
                    include_hidden: true,
                    cursor,
                    ..engine_core::ListOptions::default()
                };
                let result = ctx.vfs.list(&path, options).await;
                let _ = sink.send(Msg::Reply(Reply::ChildListed {
                    generation,
                    dir,
                    path,
                    reopen,
                    result,
                }));
            });
        }
        Command::CountChildren {
            generation,
            id,
            path,
            include_hidden,
        } => {
            ctx.handle.spawn(async move {
                let result = count_entries(&ctx.vfs, &path, include_hidden).await;
                let _ = sink.send(Msg::Reply(Reply::ChildrenCounted {
                    generation,
                    id,
                    result,
                }));
            });
        }
        Command::MeasureFolderSize {
            generation,
            id,
            path,
            include_hidden,
        } => {
            ctx.handle.spawn(async move {
                let result = measure_folder_size(&ctx.vfs, &path, include_hidden).await;
                let _ = sink.send(Msg::Reply(Reply::FolderSizeMeasured {
                    generation,
                    id,
                    result,
                }));
            });
        }
        Command::CreateDir {
            generation,
            parent,
            name,
        } => {
            ctx.handle.spawn(async move {
                let result = ctx.vfs.create_dir(&parent, &name).await;
                let _ = sink.send(Msg::Reply(Reply::Created {
                    generation,
                    name,
                    result,
                }));
            });
        }
        // The reply is the same one a new folder gets, so the dialog, the
        // retry with the next free name and selecting the result are shared.
        Command::CreateFile {
            generation,
            parent,
            name,
        } => {
            ctx.handle.spawn(async move {
                let result = ctx
                    .vfs
                    .write_file(&parent, &name, &[], engine_core::WriteMode::CreateNew)
                    .await;
                let _ = sink.send(Msg::Reply(Reply::Created {
                    generation,
                    name,
                    result,
                }));
            });
        }
        Command::Rename {
            generation,
            path,
            name,
        } => {
            ctx.handle.spawn(async move {
                let result = ctx.vfs.rename(&path, &name).await;
                let _ = sink.send(Msg::Reply(Reply::Renamed {
                    generation,
                    path,
                    result,
                }));
            });
        }
        Command::StartOperation {
            generation,
            request,
            cancel,
        } => {
            ctx.operation_done.store(false, Ordering::SeqCst);
            let done = Arc::clone(&ctx.operation_done);
            ctx.handle.spawn(async move {
                let mut handle = match ctx.vfs.start(request).await {
                    Ok(handle) => {
                        let _ = sink.send(Msg::Reply(Reply::OperationStarted {
                            generation,
                            result: Ok(()),
                        }));
                        handle
                    }
                    Err(error) => {
                        let _ = sink.send(Msg::Reply(Reply::OperationStarted {
                            generation,
                            result: Err(error),
                        }));
                        done.store(true, Ordering::SeqCst);
                        return;
                    }
                };

                // One task owns the handle from `start` until `next` returns
                // `None`, because dropping it cancels the operation
                // (Requirement 17.3). After a cancel the task keeps reading
                // until `Finished`, so the engine's rollback completes
                // (Requirement 17.9).
                let mut cancel_requested = false;
                loop {
                    tokio::select! {
                        biased;
                        () = cancel.cancelled(), if !cancel_requested => {
                            cancel_requested = true;
                            handle.cancel();
                        }
                        event = handle.next() => match event {
                            Some(event) => {
                                let finished =
                                    matches!(event, engine_core::OperationEvent::Finished(_));
                                let message = Msg::Reply(Reply::OperationEvent {
                                    generation,
                                    event,
                                });
                                if sink.send(message).is_err() {
                                    break;
                                }
                                if finished {
                                    break;
                                }
                            }
                            None => break,
                        },
                    }
                }
                done.store(true, Ordering::SeqCst);
            });
        }
        Command::OpenInDefaultApp { path } => {
            ctx.handle.spawn_blocking(move || {
                let result = ctx.opener.open(&path);
                let _ = sink.send(Msg::Reply(Reply::Opened { path, result }));
            });
        }
        Command::OpenPluginDirectory { directory } => {
            ctx.handle.spawn_blocking(move || {
                let result = open_plugin_directory(&directory, ctx.opener.as_ref());
                let _ = sink.send(Msg::Reply(Reply::PluginDirectoryOpened { result }));
            });
        }
        Command::LoadGrants { path } => {
            ctx.handle.spawn_blocking(move || {
                let outcome = crate::grants::load(&path);
                let _ = sink.send(Msg::Reply(Reply::GrantsLoaded { outcome }));
            });
        }
        Command::StoreGrants { path, grants } => {
            ctx.handle.spawn_blocking(move || {
                let result =
                    crate::grants::store(&path, &grants).map_err(|error| error.to_string());
                let _ = sink.send(Msg::Reply(Reply::GrantsStored { result }));
            });
        }
        Command::LoadSettings { path } => {
            ctx.handle.spawn_blocking(move || {
                let outcome = crate::update::settings::load(&path);
                let _ = sink.send(Msg::Reply(Reply::SettingsLoaded { outcome }));
            });
        }
        Command::StoreSettings {
            path,
            settings,
            seq,
        } => {
            ctx.handle.spawn_blocking(move || {
                let result = crate::update::settings::store(&path, &settings, seq)
                    .map_err(|error| error.to_string());
                let _ = sink.send(Msg::Reply(Reply::SettingsStored { result }));
            });
        }
        Command::StartAssistant => match ctx.assistant_provider.clone() {
            Some(provider) => {
                ctx.handle.spawn(async move {
                    let (handle, events) = ai_host::start(provider);
                    let _ = sink.send(Msg::Reply(Reply::AssistantStarted { handle, events }));
                });
            }
            None => {
                let _ = sink.send(Msg::Reply(Reply::CommandFailed {
                    what: "no assistant provider is configured".to_owned(),
                }));
            }
        },
        Command::PumpAssistant(mut events) => {
            ctx.handle.spawn(async move {
                while let Some(event) = events.recv().await {
                    if sink.send(Msg::AssistantEvent(event)).is_err() {
                        break;
                    }
                }
            });
        }
        Command::AssistantTestConnection {
            generation,
            mut connection,
            stored_key,
        } => {
            let Some(provider) = ctx.assistant_provider.clone() else {
                let _ = sink.send(Msg::Reply(Reply::AssistantTested {
                    generation,
                    result: Err("No provider adapter is available in this build".to_owned()),
                }));
                return;
            };
            let base_url = connection.connection.base_url.clone();
            let store = stored_key
                .filter(|_| connection.secret.is_empty())
                .map(|id| {
                    let store = ctx
                        .key_store
                        .clone()
                        .unwrap_or_else(|| Arc::new(ai_host::OsKeyStore::new()));
                    (store, id)
                });
            ctx.handle.spawn(async move {
                // The Key_Store is read here, off the UI thread, and only for
                // the test that needs it (Requirement 6.4).
                if let Some((store, id)) = store {
                    match store.get(&id).await {
                        Ok(Some(secret)) => connection.secret = secret,
                        Ok(None) => {}
                        Err(error) => {
                            let _ = sink.send(Msg::Reply(Reply::AssistantTested {
                                generation,
                                result: Err(format!(
                                    "The saved key could not be read: {}",
                                    error_text_key(&error)
                                )),
                            }));
                            return;
                        }
                    }
                }
                let result = tokio::time::timeout(
                    std::time::Duration::from_secs(15),
                    provider.test_connection(&connection),
                )
                .await;
                let result = match result {
                    Ok(Ok(discovery)) => Ok(discovery),
                    Ok(Err(error)) => {
                        Err(crate::assistant::commands::error_text(&error, &base_url))
                    }
                    Err(_) => Err("The request timed out".to_owned()),
                };
                let _ = sink.send(Msg::Reply(Reply::AssistantTested { generation, result }));
            });
        }
        Command::AssistantListModels { connection } => {
            let id = connection.id;
            let Some(provider) = ctx.assistant_provider.clone() else {
                let _ = sink.send(Msg::Reply(Reply::AssistantModels {
                    connection: id,
                    result: Err("No provider adapter is available in this build".to_owned()),
                    efforts: Vec::new(),
                    inputs: Default::default(),
                }));
                return;
            };
            let store = ctx
                .key_store
                .clone()
                .unwrap_or_else(|| Arc::new(ai_host::OsKeyStore::new()));
            let base_url = connection.base_url.clone();
            ctx.handle.spawn(async move {
                let secret = match store.get(&id).await {
                    Ok(Some(secret)) => secret,
                    Ok(None) => ai_host::SecretString::new(""),
                    Err(error) => {
                        let _ = sink.send(Msg::Reply(Reply::AssistantModels {
                            connection: id,
                            result: Err(format!(
                                "The saved key could not be read: {}",
                                error_text_key(&error)
                            )),
                            efforts: Vec::new(),
                            inputs: Default::default(),
                        }));
                        return;
                    }
                };
                let model_id = connection.model_id.clone();
                let connection = ai_host::ConnectionSecret { connection, secret };
                let facts = provider.model_facts(&connection, &model_id).await;
                let result = tokio::time::timeout(
                    std::time::Duration::from_secs(15),
                    provider.test_connection(&connection),
                )
                .await;
                let result = match result {
                    Ok(Ok(discovery)) if discovery.listing_supported => Ok(discovery.models),
                    Ok(Ok(_)) => Err("This server does not list its models".to_owned()),
                    Ok(Err(error)) => {
                        Err(crate::assistant::commands::error_text(&error, &base_url))
                    }
                    Err(_) => Err("The request timed out".to_owned()),
                };
                let _ = sink.send(Msg::Reply(Reply::AssistantModels {
                    connection: id,
                    result,
                    efforts: facts.efforts,
                    inputs: facts.inputs,
                }));
            });
        }
        Command::AssistantSaveConnection {
            generation,
            connection,
            secret,
            previous_secret,
            editing,
            settings,
            path,
            seq,
        } => {
            let store = ctx
                .key_store
                .clone()
                .unwrap_or_else(|| Arc::new(ai_host::OsKeyStore::new()));
            ctx.handle.spawn(async move {
                let id = connection.id;
                let mut previous_secret = previous_secret;
                if editing && previous_secret.is_none() {
                    previous_secret = store
                        .get(&id)
                        .await
                        .ok()
                        .flatten()
                        .map(|secret| SecretDraft::new(secret.expose_secret()));
                }
                let mut wrote_key = false;
                if let Some(secret) = secret {
                    match store.set(&id, secret.into_secret()).await {
                        Ok(_) => wrote_key = true,
                        Err(error) => {
                            let _ = sink.send(Msg::Reply(Reply::AssistantConnectionSaved {
                                generation,
                                connection,
                                result: Err(error_text_key(&error)),
                            }));
                            return;
                        }
                    }
                }
                let stored = tokio::task::spawn_blocking({
                    let path = path.clone();
                    let settings = settings.clone();
                    move || crate::update::settings::store(&path, &settings, seq)
                })
                .await
                .map_err(|_| "the settings task failed".to_owned())
                .and_then(|result| result.map_err(|error| error.to_string()));
                if let Err(message) = stored {
                    if wrote_key {
                        match previous_secret {
                            Some(previous) => {
                                let _ = store.set(&id, previous.into_secret()).await;
                            }
                            None => {
                                let _ = store.delete(&id).await;
                            }
                        }
                    }
                    let _ = sink.send(Msg::Reply(Reply::AssistantConnectionSaved {
                        generation,
                        connection,
                        result: Err(message),
                    }));
                    return;
                }
                let _ = sink.send(Msg::Reply(Reply::AssistantConnectionSaved {
                    generation,
                    connection,
                    result: Ok(()),
                }));
            });
        }
        Command::AssistantStartTurn {
            handle,
            turn,
            conversation,
            context,
            connection,
            instructions,
            grants,
            effort,
            attachments,
            pasted,
            earlier,
            reference,
        } => {
            let bridge_sink = sink.clone();
            let vfs = Arc::clone(&ctx.vfs);
            ctx.handle.spawn(async move {
                let (user_instructions, warning) = match instructions {
                    Some(path) => match tokio::task::spawn_blocking(move || std::fs::read(&path))
                        .await
                    {
                        Ok(Ok(bytes)) => {
                            let too_long = bytes.len() > 16 * 1024;
                            let cut = bytes.len().min(16 * 1024);
                            let mut end = cut;
                            while end > 0 && std::str::from_utf8(&bytes[..end]).is_err() {
                                end -= 1;
                            }
                            (
                                Some(String::from_utf8_lossy(&bytes[..end]).into_owned()),
                                too_long
                                    .then(|| "Your instructions were cut to 16 KiB.".to_owned()),
                            )
                        }
                        Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                            (None, None)
                        }
                        _ => (
                            None,
                            Some("Your instructions could not be read.".to_owned()),
                        ),
                    },
                    None => (None, None),
                };
                if let Some(warning) = warning {
                    let _ = sink.send(Msg::Reply(Reply::AssistantWarning(warning)));
                }
                let store = ctx
                    .key_store
                    .clone()
                    .unwrap_or_else(|| Arc::new(ai_host::OsKeyStore::new()));
                let secret = match store.get(&connection.id).await {
                    Ok(Some(secret)) => secret,
                    Ok(None) => {
                        let _ = sink.send(Msg::Reply(Reply::AssistantMissingKey { connection }));
                        return;
                    }
                    Err(error) => {
                        let _ = sink.send(Msg::Reply(Reply::CommandFailed {
                            what: format!("reading the assistant key: {error}"),
                        }));
                        return;
                    }
                };
                let connection = ai_host::ConnectionSecret { connection, secret };
                let mut attachments = read_attachments(&vfs, &attachments, &sink).await;
                attachments.extend(read_pasted_images(pasted, &sink));
                let mut context = context;
                context.earlier = check_earlier(&vfs, earlier, context.show_hidden).await;
                // Reference topics are immutable for this app version, so they
                // travel as unchanged earlier results instead of being read
                // again every Turn.
                let at_ms = now_millis();
                context
                    .earlier
                    .extend(
                        reference
                            .into_iter()
                            .map(|(topic, text)| ai_host::EarlierResult {
                                tool: "api_reference".to_owned(),
                                args: topic,
                                at_ms,
                                freshness: ai_host::Freshness::Unchanged,
                                text,
                            }),
                    );
                let mode = context.mode;
                let environment: Arc<dyn ai_host::ToolEnvironment> = Arc::new(
                    crate::assistant::bridge::ShellEnvironment::new(bridge_sink, turn),
                );
                let input = ai_host::TurnInput {
                    turn,
                    conversation,
                    context: *context,
                    connection,
                    user_instructions,
                    plugin_skills: None,
                    tools: ai_host::tools::tool_specs(mode),
                    environment,
                    grants,
                    effort,
                    attachments,
                };
                if handle
                    .send(ai_host::AssistantRequest::StartTurn(Box::new(input)))
                    .is_err()
                {
                    let _ = sink.send(Msg::Reply(Reply::CommandFailed {
                        what: "queueing the assistant turn".to_owned(),
                    }));
                } else {
                    let _ = sink.send(Msg::Reply(Reply::AssistantTurnQueued { turn }));
                }
            });
        }
        Command::AssistantToolRead {
            scope,
            show_hidden,
            request,
            reply,
        } => {
            let vfs = Arc::clone(&ctx.vfs);
            ctx.handle.spawn(async move {
                let result =
                    crate::assistant::tools::read_tool(&vfs, &scope, show_hidden, &request).await;
                if let Some(entry) = remembered(&vfs, &scope, show_hidden, &request, &result).await
                {
                    let _ = sink.send(Msg::Reply(Reply::AssistantRemember(Box::new(entry))));
                }
                if result.content_bytes > 0 {
                    let _ = sink.send(Msg::Reply(Reply::AssistantPrivacy {
                        path: result.path.clone(),
                        bytes: result.content_bytes,
                    }));
                }
                let _ = reply.send(result);
                let _ = sink.send(Msg::Reply(Reply::AssistantServed));
            });
        }
        Command::AssistantRunPlan { plan, reply } => {
            let vfs = Arc::clone(&ctx.vfs);
            ctx.handle.spawn(async move {
                let touched: Vec<PathBuf> = plan
                    .operations
                    .iter()
                    .flat_map(|operation| operation.targets())
                    .map(|path| path.as_path().to_path_buf())
                    .collect();
                let outcomes = crate::assistant::plans::run(vfs, &plan).await;
                // Told before the model hears the outcome, so the next turn
                // already knows these paths changed.
                let _ = sink.send(Msg::Reply(Reply::AssistantChanged { paths: touched }));
                let _ = reply.send(outcomes);
                let _ = sink.send(Msg::Reply(Reply::AssistantServed));
            });
        }
        Command::AssistantRevert { session } => {
            let vfs = Arc::clone(&ctx.vfs);
            let sink = sink.clone();
            ctx.handle.spawn(async move {
                let result = match crate::assistant::project::save::revert(&vfs, &session).await {
                    Ok(()) => match session.open.as_ref() {
                        Some(open) => {
                            let path = open.draft_dir.as_path().to_path_buf();
                            match tokio::task::spawn_blocking(move || {
                                plugin_host::prepare_plugin(&path)
                            })
                            .await
                            {
                                Ok(Ok(prepared)) => Ok(Box::new(prepared)),
                                Ok(Err(diagnostics)) => Err(diagnostics
                                    .into_iter()
                                    .map(|diagnostic| diagnostic.message)
                                    .collect::<Vec<_>>()
                                    .join("\n")),
                                Err(error) => Err(error.to_string()),
                            }
                        }
                        None => Err("no plugin project is open".to_owned()),
                    },
                    Err(error) => Err(error),
                };
                let _ = sink.send(Msg::Reply(Reply::AssistantReverted { result }));
            });
        }
        Command::AssistantAwaitPanel { answer } => {
            let sink = sink.clone();
            ctx.handle.spawn(async move {
                if let Ok(outcome) = answer.await {
                    let _ = sink.send(Msg::Reply(Reply::AssistantPanelOutcome(outcome)));
                }
            });
        }
        Command::AssistantLoadProjects { root } => {
            let vfs = Arc::clone(&ctx.vfs);
            let sink = sink.clone();
            ctx.handle.spawn(async move {
                let store = crate::assistant::project::store::ProjectStore::new(root);
                let loaded = store.read_all(&vfs).await;
                let _ = sink.send(Msg::Reply(Reply::AssistantProjectsLoaded(loaded)));
            });
        }
        Command::AssistantSaveProjectRecord { root, record } => {
            let vfs = Arc::clone(&ctx.vfs);
            let sink = sink.clone();
            ctx.handle.spawn(async move {
                let store = crate::assistant::project::store::ProjectStore::new(root);
                if let Err(error) = store.write(&vfs, &record).await {
                    let _ = sink.send(Msg::Reply(Reply::AssistantWarning(format!(
                        "could not save the project record: {error}"
                    ))));
                } else {
                    let _ = sink.send(Msg::Reply(Reply::AssistantProjectRecordSaved));
                }
            });
        }
        Command::AssistantRemoveProjectRecord { root, plugin } => {
            let vfs = Arc::clone(&ctx.vfs);
            let sink = sink.clone();
            ctx.handle.spawn(async move {
                let store = crate::assistant::project::store::ProjectStore::new(root);
                if let Err(error) = store.remove(&vfs, &plugin).await {
                    let _ = sink.send(Msg::Reply(Reply::AssistantWarning(format!(
                        "could not remove the project record: {error}"
                    ))));
                }
            });
        }
        Command::AssistantDeletePlugin {
            plugin,
            user_plugins,
            drafts,
            records,
        } => {
            let vfs = Arc::clone(&ctx.vfs);
            let sink = sink.clone();
            ctx.handle.spawn(async move {
                let mut error = None;
                // A saved plugin moves to the Trash, so the delete is undoable.
                if let Ok(dir) = user_plugins.join(&plugin) {
                    match vfs.stat(&dir).await {
                        Ok(_) => {
                            if let Err(failure) =
                                crate::assistant::project::tools::trash(&vfs, &[dir]).await
                            {
                                error = Some(format!("could not delete the plugin: {failure}"));
                            }
                        }
                        Err(engine_core::EngineError::NotFound { .. }) => {}
                        Err(failure) => {
                            error = Some(format!("could not delete the plugin: {failure}"));
                        }
                    }
                }
                // The draft folder is working state, so it goes for good.
                if let Ok(dir) = drafts.join(&plugin)
                    && let Ok(mut handle) = vfs
                        .start(engine_core::OperationRequest {
                            kind: engine_core::OperationKind::DeletePermanently,
                            sources: vec![dir],
                            destination: None,
                        })
                        .await
                {
                    while let Some(event) = handle.next().await {
                        if matches!(event, engine_core::OperationEvent::Finished(_)) {
                            break;
                        }
                    }
                }
                let store = crate::assistant::project::store::ProjectStore::new(records);
                if let Err(failure) = store.remove(&vfs, &plugin).await {
                    error = Some(
                        error.unwrap_or(format!("could not remove the project record: {failure}")),
                    );
                }
                let _ = sink.send(Msg::Reply(Reply::AssistantPluginDeleted { plugin, error }));
            });
        }
        Command::AssistantDraftReload {
            turn,
            prepared,
            delay,
        } => {
            let sink = sink.clone();
            ctx.handle.spawn(async move {
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                let _ = sink.send(Msg::Reply(Reply::AssistantDraftReady { turn, prepared }));
            });
        }
        Command::AssistantProjectIo {
            turn,
            call,
            session,
            scope,
            source_dir,
            reader,
            reply,
        } => {
            let vfs = Arc::clone(&ctx.vfs);
            let sink = sink.clone();
            ctx.handle.spawn(async move {
                let outcome = crate::assistant::project::tools::run_io_with_reader(
                    &vfs,
                    &session,
                    &scope,
                    source_dir,
                    reader.as_ref(),
                    &call,
                )
                .await;
                let _ = sink.send(Msg::Reply(Reply::AssistantProjectIoDone {
                    turn,
                    call,
                    outcome,
                    reply,
                }));
            });
        }
        Command::AssistantResolveLinks { scope, texts } => {
            let vfs = Arc::clone(&ctx.vfs);
            ctx.handle.spawn(async move {
                let resolved = crate::assistant::tools::resolve_links(&vfs, &scope, &texts).await;
                let _ = sink.send(Msg::Reply(Reply::AssistantLinksResolved(resolved)));
            });
        }
        Command::AssistantHistoryLoad { store } => {
            ctx.handle.spawn_blocking(move || {
                let rows = history_rows(&store);
                let _ = sink.send(Msg::Reply(Reply::AssistantHistory(rows)));
            });
        }
        Command::AssistantHistoryOpen { store, id } => {
            ctx.handle.spawn_blocking(move || {
                let result = match store.load(&id) {
                    Ok(conversation) => {
                        let _ = sink.send(Msg::Reply(Reply::AssistantChatOpened(Box::new(
                            conversation,
                        ))));
                        Ok(history_rows(&store))
                    }
                    Err(error) => Err(error.to_string()),
                };
                let _ = sink.send(Msg::Reply(Reply::AssistantHistoryChanged { result }));
            });
        }
        Command::AssistantHistoryRename { store, id, title } => {
            ctx.handle.spawn_blocking(move || {
                let result = store
                    .rename(&id, &title)
                    .map(|()| history_rows(&store))
                    .map_err(|error| error.to_string());
                let _ = sink.send(Msg::Reply(Reply::AssistantHistoryChanged { result }));
            });
        }
        Command::AssistantHistoryDelete { store, id } => {
            ctx.handle.spawn_blocking(move || {
                let result = store
                    .delete(&id)
                    .map(|()| history_rows(&store))
                    .map_err(|error| error.to_string());
                let _ = sink.send(Msg::Reply(Reply::AssistantHistoryChanged { result }));
            });
        }
        Command::AssistantHistoryClear { store } => {
            ctx.handle.spawn_blocking(move || {
                let result = store
                    .clear()
                    .map(|()| history_rows(&store))
                    .map_err(|error| error.to_string());
                let _ = sink.send(Msg::Reply(Reply::AssistantHistoryChanged { result }));
            });
        }
        Command::AssistantRemoveConnection { id } => {
            ctx.handle.spawn(async move {
                let store = ctx
                    .key_store
                    .clone()
                    .unwrap_or_else(|| Arc::new(ai_host::OsKeyStore::new()));
                let result = store.delete(&id).await.map_err(|error| error.to_string());
                let _ = sink.send(Msg::Reply(Reply::AssistantConnectionRemoved { id, result }));
            });
        }
        Command::AssistantStop { handle, turn } => {
            let _ = handle.send(ai_host::AssistantRequest::Stop(turn));
            let _ = sink.send(Msg::Reply(Reply::AssistantStopped));
        }
        Command::AssistantSaveChat {
            store,
            conversation,
        } => {
            ctx.handle.spawn_blocking(move || {
                let result = store.save(&conversation).map_err(|error| error.to_string());
                let _ = sink.send(Msg::Reply(Reply::AssistantChatSaved { result }));
            });
        }
        Command::OpenUrl { url } => {
            let opener = Arc::clone(&ctx.opener);
            ctx.handle.spawn_blocking(move || {
                let result = opener.open_url(&url);
                let _ = sink.send(Msg::Reply(Reply::UrlOpened { result }));
            });
        }
        Command::OpenUri { uri } => {
            let opener = Arc::clone(&ctx.opener);
            ctx.handle.spawn_blocking(move || {
                let result = opener.open_uri(&uri);
                let _ = sink.send(Msg::Reply(Reply::UriOpened { result }));
            });
        }
        Command::OpenWith { program, argument } => {
            let launcher = Arc::clone(&ctx.launcher);
            ctx.handle.spawn_blocking(move || {
                let result = launcher.start(&program, &argument);
                let _ = sink.send(Msg::Reply(Reply::OpenedWith { result }));
            });
        }
        Command::AssistantFileLink { scope, path } => {
            ctx.handle.spawn(async move {
                let provider = scope.provider().clone();
                let target = if std::path::Path::new(&path).is_absolute() {
                    VfsPath::new(provider, &path)
                } else {
                    scope.join(&path)
                };
                let result = match target {
                    Ok(target) => match ctx.vfs.stat(&target).await {
                        Ok(entry) => Ok(Some((target, entry))),
                        Err(engine_core::EngineError::NotFound { .. }) => Ok(None),
                        Err(error) => Err(error.to_string()),
                    },
                    Err(error) => Err(error.to_string()),
                };
                let _ = sink.send(Msg::Reply(Reply::AssistantFileLink { path, result }));
            });
        }
        // Frame effects and restore operations are Iced widget tasks
        // (`view_host::run_effects`, `restore_task`): the Iced wiring and the
        // headless driver run them, so reaching the runner is a wiring bug.
        Command::RunFrameEffects(_) | Command::RunRestore(_) => {
            debug_assert!(false, "a widget task reached the Command runner");
        }
    }
}

/// Reads the selected files a message carries, off the UI thread.
///
/// A file that changed, vanished, or turns out not to be text is left out with
/// a warning, so the message still goes. Each file read is one Privacy record.
async fn read_attachments(
    vfs: &Arc<dyn Vfs>,
    requests: &[AttachmentRequest],
    sink: &tokio::sync::mpsc::UnboundedSender<Msg>,
) -> Vec<ai_host::Attachment> {
    let warn = |text: String| {
        let _ = sink.send(Msg::Reply(Reply::AssistantWarning(text)));
    };
    let mut attachments = Vec::new();
    for request in requests {
        let limit = request.kind.max_bytes();
        let read = vfs
            .read(
                &request.path,
                engine_core::ReadOptions {
                    offset: 0,
                    // One byte past the limit tells a file that grew from one
                    // that fits.
                    max_bytes: limit + 1,
                },
            )
            .await;
        let read = match read {
            Ok(read) if read.eof && read.bytes.len() as u64 <= limit => read,
            Ok(_) => {
                warn(format!(
                    "{} is now too large to attach and was not sent.",
                    request.name
                ));
                continue;
            }
            Err(error) => {
                warn(format!("{} could not be attached: {error}", request.name));
                continue;
            }
        };
        // A file with an unrecognised extension is tried as text; its bytes
        // decide. A NUL or invalid UTF-8 means it is not.
        if request.kind == view_model::attachment::AttachmentKind::Text
            && (read.bytes.contains(&0) || std::str::from_utf8(&read.bytes).is_err())
        {
            warn(format!(
                "{} is not a text file, and no model reads this type, so it was not sent.",
                request.name
            ));
            continue;
        }
        let _ = sink.send(Msg::Reply(Reply::AssistantPrivacy {
            path: Some(request.path.display()),
            bytes: read.bytes.len() as u64,
        }));
        attachments.push(ai_host::Attachment {
            name: request.name.clone(),
            kind: request.kind,
            bytes: read.bytes,
        });
    }
    attachments
}

/// Encodes pasted clipboard pixels as PNG attachments for the next Turn.
fn read_pasted_images(
    images: Vec<view_host::frame::assistant::state::PastedImage>,
    sink: &tokio::sync::mpsc::UnboundedSender<Msg>,
) -> Vec<ai_host::Attachment> {
    use view_model::attachment::{AttachmentKind, ImageType};

    let mut attachments = Vec::new();
    for (index, image) in images.into_iter().enumerate() {
        let Some(rgba) = image::RgbaImage::from_raw(image.width, image.height, image.rgba) else {
            let _ = sink.send(Msg::Reply(Reply::AssistantWarning(
                "A pasted image was not valid and was not sent.".to_owned(),
            )));
            continue;
        };
        let mut bytes = Vec::new();
        if image::DynamicImage::ImageRgba8(rgba)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .is_err()
        {
            let _ = sink.send(Msg::Reply(Reply::AssistantWarning(
                "A pasted image could not be prepared and was not sent.".to_owned(),
            )));
            continue;
        }
        let kind = AttachmentKind::Image(ImageType::Png);
        if bytes.len() as u64 > kind.max_bytes() {
            let _ = sink.send(Msg::Reply(Reply::AssistantWarning(format!(
                "Pasted image {} is too large to attach and was not sent.",
                index + 1
            ))));
            continue;
        }
        let _ = sink.send(Msg::Reply(Reply::AssistantPrivacy {
            path: None,
            bytes: bytes.len() as u64,
        }));
        attachments.push(ai_host::Attachment {
            name: format!("pasted-image-{}.png", index + 1),
            kind,
            bytes,
        });
    }
    attachments
}

/// The tool result to keep for later turns, or `None` for one that is not
/// worth keeping: a failure, a content tool, or a path that cannot be read.
///
/// The folder's modified time is taken now, so a later turn can tell whether
/// the folder changed in between.
async fn remembered(
    vfs: &Arc<dyn Vfs>,
    scope: &VfsPath,
    show_hidden: bool,
    request: &ai_host::ToolRequest,
    result: &ai_host::ToolResult,
) -> Option<crate::assistant::memory::Remembered> {
    use crate::assistant::memory::REMEMBERED_TOOLS;
    if result.is_error || !REMEMBERED_TOOLS.contains(&request.tool.as_str()) {
        return None;
    }
    let decoded =
        ai_host::tools::read::validate(&request.tool, &request.arguments, scope, show_hidden)
            .ok()?;
    let target = decoded.targets().into_iter().next()?;
    let modified_ms = vfs
        .stat(&target)
        .await
        .ok()
        .and_then(|entry| entry.modified_at)
        .map(|time| time.as_millis());
    let args = ai_host::tools::read::arguments_without_label(&request.arguments);
    Some(crate::assistant::memory::Remembered {
        seq: 0,
        tool: request.tool.clone(),
        args,
        path: target.as_path().to_path_buf(),
        show_hidden,
        modified_ms,
        at_ms: now_millis(),
        text: result.content.clone(),
    })
}

/// The wall clock in milliseconds since the Unix epoch.
/// Pages a folder and counts its entries, cut at the Child_Count maximum.
async fn count_entries(
    vfs: &Arc<dyn Vfs>,
    path: &VfsPath,
    include_hidden: bool,
) -> Result<ChildCount, engine_core::EngineError> {
    let max = plugin_host::limits::FS_COUNT_MAX as u32;
    let mut cursor = None;
    let mut count = 0_u32;
    loop {
        let page = vfs
            .list(
                path,
                ListOptions {
                    include_hidden,
                    follow_symlinks: false,
                    cursor,
                    limit: Some(1_000),
                },
            )
            .await?;
        let room = max - count;
        if page.entries.len() as u32 > room {
            return Ok(ChildCount { n: max, cut: true });
        }
        count += page.entries.len() as u32;
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    Ok(ChildCount {
        n: count,
        cut: false,
    })
}

/// Walks one folder and returns the bytes of every file inside it, or a cut
/// total when the entry budget runs out.
async fn measure_folder_size(
    vfs: &Arc<dyn Vfs>,
    path: &VfsPath,
    include_hidden: bool,
) -> Result<view_model::value::FolderSize, engine_core::EngineError> {
    let mut pending = vec![path.clone()];
    let mut bytes = 0u64;
    let mut visited = 0u64;
    let mut cut = false;
    while let Some(folder) = pending.pop() {
        let mut cursor = None;
        loop {
            let page = match vfs
                .list(
                    &folder,
                    ListOptions {
                        include_hidden,
                        follow_symlinks: false,
                        cursor,
                        limit: Some(1_000),
                    },
                )
                .await
            {
                Ok(page) => page,
                // A folder that cannot be read still leaves the bytes found so
                // far, marked as a cut total.
                Err(_) => {
                    cut = true;
                    break;
                }
            };
            for entry in page.entries {
                visited += 1;
                if visited > crate::folder_size::ENTRY_LIMIT {
                    return Ok(view_model::value::FolderSize { bytes, cut: true });
                }
                match entry.kind {
                    engine_core::EntryKind::Directory => pending.push(entry.path),
                    engine_core::EntryKind::File => {
                        bytes = bytes.saturating_add(entry.size.unwrap_or(0));
                    }
                    _ => {}
                }
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
    }
    Ok(view_model::value::FolderSize { bytes, cut })
}

pub(crate) fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

/// Decides, for each kept result, whether it still holds.
///
/// Changed when the journal says so, when hidden entries are shown differently
/// than when it was taken, or when the folder's modified time moved or the
/// folder is gone. The check is one `stat` per result and reads no contents.
async fn check_earlier(
    vfs: &Arc<dyn Vfs>,
    checks: Vec<EarlierCheck>,
    show_hidden_now: bool,
) -> Vec<ai_host::EarlierResult> {
    let mut results = Vec::with_capacity(checks.len());
    for check in checks {
        let entry = check.entry;
        let mut changed = check.journal_changed || entry.show_hidden != show_hidden_now;
        if !changed {
            changed = match VfsPath::new(ProviderId::new(crate::engine::PROVIDER_ID), &entry.path) {
                Ok(path) => match vfs.stat(&path).await {
                    Ok(now) => now.modified_at.map(|time| time.as_millis()) != entry.modified_ms,
                    Err(_) => true,
                },
                Err(_) => true,
            };
        }
        results.push(ai_host::EarlierResult {
            tool: entry.tool,
            args: entry.args,
            at_ms: entry.at_ms,
            freshness: if changed {
                ai_host::Freshness::Changed
            } else {
                ai_host::Freshness::Unchanged
            },
            text: if changed { String::new() } else { entry.text },
        });
    }
    results
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use engine_core::ProviderId;
    use engine_fs_local::provider::LocalFs;
    use engine_fs_local::testing::FakePlatform;
    use view_model::assistant::{Capability, StepId};
    use view_model::attachment::{AttachmentKind, ImageType};

    use super::*;

    #[test]
    fn a_pasted_image_becomes_a_png_attachment() {
        let (sink, mut replies) = tokio::sync::mpsc::unbounded_channel();
        let images = vec![view_host::frame::assistant::state::PastedImage {
            id: 1,
            width: 2,
            height: 2,
            rgba: vec![255; 16],
        }];
        let attachments = read_pasted_images(images, &sink);
        assert_eq!(attachments.len(), 1);
        assert_eq!(attachments[0].kind, AttachmentKind::Image(ImageType::Png));
        assert!(attachments[0].bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(replies.try_recv().is_ok(), "the privacy record is emitted");
    }

    /// A provider over the Fake_Provider, so the test touches no real disk.
    fn fake_provider() -> Arc<dyn Vfs> {
        provider_from(FakePlatform::builder().dir("home").build())
    }

    /// A provider over one Fake_Provider tree.
    fn provider_from(platform: FakePlatform) -> Arc<dyn Vfs> {
        Arc::new(LocalFs::new(
            ProviderId::new(crate::engine::PROVIDER_ID),
            Arc::new(platform),
        ))
    }

    /// A Vfs path inside the Fake_Provider tree.
    fn fake_path(relative: &str) -> VfsPath {
        VfsPath::new(
            ProviderId::new(crate::engine::PROVIDER_ID),
            FakePlatform::path(relative),
        )
        .expect("an absolute fake path")
    }

    /// A metadata result as the Shell would have kept it.
    fn kept_result(
        path: VfsPath,
        modified_ms: Option<i64>,
        show_hidden: bool,
    ) -> crate::assistant::memory::Remembered {
        crate::assistant::memory::Remembered {
            seq: 0,
            tool: "list_folder".to_owned(),
            args: "{}".to_owned(),
            path: path.as_path().to_path_buf(),
            show_hidden,
            modified_ms,
            at_ms: 100,
            text: "2 entries".to_owned(),
        }
    }

    /// A test runtime for the async seams.
    fn test_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("a test runtime")
    }

    /// A thumbnail read over the 20 MiB input cap is refused before decoding.
    #[test]
    fn a_thumbnail_over_twenty_mib_is_refused() {
        let size = crate::thumbs::MAX_INPUT_BYTES as usize + 1;
        let platform = FakePlatform::builder()
            .dir("p")
            .file("p/big.png", vec![0_u8; size])
            .build();
        let vfs = provider_from(platform);
        let result = test_runtime().block_on(decode_thumb(
            &vfs,
            &fake_path("p/big.png"),
            view_model::template::ThumbBucket::Px64,
            None,
        ));
        assert_eq!(result, Err(crate::thumbs::ThumbFailure::TooLarge));
    }

    /// A valid PNG decodes off the Async_Runtime into an RGBA thumbnail.
    #[test]
    fn a_valid_png_decodes_into_a_bounded_thumbnail() {
        use image::{ImageFormat, RgbaImage};
        let image = RgbaImage::from_pixel(300, 100, image::Rgba([1, 2, 3, 255]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, ImageFormat::Png).expect("png");
        let platform = FakePlatform::builder()
            .dir("p")
            .file("p/picture.png", bytes.into_inner())
            .build();
        let vfs = provider_from(platform);
        let rgba = test_runtime()
            .block_on(decode_thumb(
                &vfs,
                &fake_path("p/picture.png"),
                view_model::template::ThumbBucket::Px64,
                None,
            ))
            .expect("decode");
        assert!(rgba.width.max(rgba.height) <= 64, "{rgba:?}");
        assert_eq!(rgba.pixels.len(), (rgba.width * rgba.height * 4) as usize);
    }

    /// A watch task that subscribed before a newer generation replaced it must
    /// not stream: the receiver it holds starts at the version the newer
    /// `OpenWatch` or `CloseWatch` already left behind.
    #[test]
    fn a_generation_replaced_before_the_task_ran_is_superseded() {
        let (generations, watcher) = tokio::sync::watch::channel(0u64);
        let _ = generations.send_replace(2);

        assert!(
            superseded(&watcher, 1),
            "the older generation is superseded"
        );
        assert!(!superseded(&watcher, 2), "the current generation is not");
    }

    /// `Command::Roots` runs on the Async_Runtime and answers with the
    /// provider's roots.
    #[test]
    fn roots_runs_on_the_runtime_and_replies() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("a test runtime");
        let (sink, mut replies) = tokio::sync::mpsc::unbounded_channel();

        run(
            Command::Roots,
            RunnerCtx::new(fake_provider(), runtime.handle().clone()),
            sink,
        );

        let message = runtime
            .block_on(async { tokio::time::timeout(Duration::from_secs(5), replies.recv()).await })
            .expect("a reply within the timeout")
            .expect("one message");

        match message {
            Msg::Reply(Reply::Roots(Ok(roots))) => {
                assert!(!roots.is_empty(), "the fake provider reports no roots");
            }
            Msg::Reply(Reply::Roots(Err(error))) => panic!("roots failed: {error:?}"),
            Msg::Reply(Reply::CommandFailed { what }) => panic!("the task failed: {what}"),
            _ => panic!("the runner answered with an unexpected message"),
        }
    }

    /// A failed call and a content call leave nothing for the next turn; a
    /// metadata call keeps its text without the human-facing step label and
    /// with the folder's modified time taken when it was remembered.
    #[test]
    fn remembered_keeps_only_metadata_without_the_label_and_with_its_modified_time() {
        let vfs = provider_from(FakePlatform::builder().dir("home").dir("home/docs").build());
        let runtime = test_runtime();
        let scope = fake_path("home");
        let request = ai_host::ToolRequest {
            id: StepId::from_bytes([1; 16]),
            tool: "list_folder".to_owned(),
            arguments: r#"{"label":"Listing the folder"}"#.to_owned(),
            capability: Capability::ReadListing,
            last_edit: false,
        };
        let result = ai_host::ToolResult {
            id: request.id,
            content: "docs/".to_owned(),
            is_error: false,
            content_bytes: 0,
            path: None,
        };

        let skipped = runtime.block_on(async {
            let failed = ai_host::ToolResult {
                is_error: true,
                ..result.clone()
            };
            let content = ai_host::ToolRequest {
                tool: "read_file".to_owned(),
                ..request.clone()
            };
            (
                super::remembered(&vfs, &scope, false, &request, &failed).await,
                super::remembered(&vfs, &scope, false, &content, &result).await,
            )
        });
        assert!(skipped.0.is_none(), "a failed call is not kept");
        assert!(skipped.1.is_none(), "a content call is not kept");

        let modified_ms = runtime.block_on(async {
            vfs.stat(&scope)
                .await
                .expect("the folder can be statted")
                .modified_at
                .expect("the fake reports a modified time")
                .as_millis()
        });
        let kept = runtime.block_on(super::remembered(&vfs, &scope, true, &request, &result));
        let kept = kept.expect("the metadata result is kept");
        assert_eq!(kept.args, "{}", "the step label is not part of the call");
        assert_eq!(kept.path, scope.as_path());
        assert_eq!(kept.text, "docs/");
        assert!(kept.show_hidden, "the flag at the time is kept");
        assert_eq!(
            kept.modified_ms,
            Some(modified_ms),
            "the modified time was taken when the result was kept"
        );
    }

    /// An untouched result is shown in full; the journal clearing it drops the
    /// stale text, so the model cannot quote figures from it.
    #[test]
    fn check_earlier_keeps_an_unchanged_result_and_clears_a_journal_change() {
        let vfs = provider_from(FakePlatform::builder().dir("home").dir("home/docs").build());
        let runtime = test_runtime();
        let target = fake_path("home/docs");
        let modified_ms = runtime.block_on(async {
            vfs.stat(&target)
                .await
                .expect("the folder can be statted")
                .modified_at
                .expect("the fake reports a modified time")
                .as_millis()
        });

        let unchanged = runtime.block_on(async {
            check_earlier(
                &vfs,
                vec![EarlierCheck {
                    entry: kept_result(target.clone(), Some(modified_ms), false),
                    journal_changed: false,
                }],
                false,
            )
            .await
        });
        assert_eq!(unchanged.len(), 1);
        assert_eq!(unchanged[0].freshness, ai_host::Freshness::Unchanged);
        assert_eq!(unchanged[0].text, "2 entries");
        assert_eq!(unchanged[0].tool, "list_folder");
        assert_eq!(unchanged[0].args, "{}");

        let changed = runtime.block_on(async {
            check_earlier(
                &vfs,
                vec![EarlierCheck {
                    entry: kept_result(target, Some(modified_ms), false),
                    journal_changed: true,
                }],
                false,
            )
            .await
        });
        assert_eq!(changed[0].freshness, ai_host::Freshness::Changed);
        assert!(changed[0].text.is_empty(), "the stale text is withheld");
    }

    /// A moved modified time, a different hidden flag and a vanished path each
    /// mark a result changed even when the journal heard nothing.
    #[test]
    fn check_earlier_marks_changed_time_hidden_flag_and_missing_path() {
        let vfs = provider_from(FakePlatform::builder().dir("home").dir("home/docs").build());
        let runtime = test_runtime();
        let target = fake_path("home/docs");
        let modified_ms = runtime.block_on(async {
            vfs.stat(&target)
                .await
                .expect("the folder can be statted")
                .modified_at
                .expect("the fake reports a modified time")
                .as_millis()
        });
        let cases = vec![
            (
                "modified time",
                target.clone(),
                Some(modified_ms + 1),
                false,
                false,
            ),
            (
                "hidden flag",
                target.clone(),
                Some(modified_ms),
                false,
                true,
            ),
            (
                "missing path",
                fake_path("home/gone"),
                Some(modified_ms),
                false,
                false,
            ),
        ];

        for (why, path, modified, entry_hidden, now_hidden) in cases {
            let results = runtime.block_on(async {
                check_earlier(
                    &vfs,
                    vec![EarlierCheck {
                        entry: kept_result(path, modified, entry_hidden),
                        journal_changed: false,
                    }],
                    now_hidden,
                )
                .await
            });
            assert_eq!(results[0].freshness, ai_host::Freshness::Changed, "{why}");
            assert!(results[0].text.is_empty(), "{why} withholds the text");
        }
    }

    /// A selected file that grew, is not text, or cannot be read is left out
    /// with a warning; every file that goes out is one Privacy record, in
    /// selection order.
    #[test]
    fn read_attachments_warns_and_sends_only_readable_files_in_order() {
        let too_large = vec![b'x'; view_model::attachment::MAX_TEXT_ATTACHMENT_BYTES as usize + 1];
        let platform = FakePlatform::builder()
            .dir("home")
            .file("home/first.txt", b"hello")
            .file("home/large.txt", &too_large)
            .file("home/nul.txt", b"a\0b")
            .file("home/bad.txt", [0xff, 0xfe])
            .file("home/denied.txt", b"secret")
            .deny("home/denied.txt")
            .file("home/again.txt", b"world")
            .file("home/photo.png", b"png-bytes")
            .build();
        let vfs = provider_from(platform);
        let runtime = test_runtime();
        let (sink, mut replies) = tokio::sync::mpsc::unbounded_channel();
        let request = |name: &str, kind| AttachmentRequest {
            path: fake_path(&format!("home/{name}")),
            name: name.to_owned(),
            kind,
        };
        let requests = vec![
            request("first.txt", AttachmentKind::Text),
            request("large.txt", AttachmentKind::Text),
            request("nul.txt", AttachmentKind::Text),
            request("bad.txt", AttachmentKind::Text),
            request("denied.txt", AttachmentKind::Text),
            request("again.txt", AttachmentKind::Text),
            request("photo.png", AttachmentKind::Image(ImageType::Png)),
        ];

        let sent = runtime.block_on(read_attachments(&vfs, &requests, &sink));
        let names: Vec<&str> = sent.iter().map(|file| file.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["first.txt", "again.txt", "photo.png"],
            "the sent files keep the selection order"
        );
        assert_eq!(sent[0].bytes, b"hello");
        assert_eq!(sent[2].bytes, b"png-bytes");

        let mut warnings = Vec::new();
        let mut privacy = Vec::new();
        while let Ok(message) = replies.try_recv() {
            match message {
                Msg::Reply(Reply::AssistantWarning(text)) => warnings.push(text),
                Msg::Reply(Reply::AssistantPrivacy { path, bytes }) => {
                    privacy.push((path.unwrap_or_default(), bytes))
                }
                other => {
                    let _ = other;
                    panic!("unexpected reply while reading attachments")
                }
            }
        }
        warnings.sort();
        let read_error: Vec<&String> = warnings
            .iter()
            .filter(|warning| warning.starts_with("denied.txt could not be attached:"))
            .collect();
        assert_eq!(read_error.len(), 1, "the read error was reported");
        warnings.retain(|warning| !warning.starts_with("denied.txt could not be attached:"));
        assert_eq!(
            warnings,
            vec![
                "bad.txt is not a text file, and no model reads this type, so it was not sent."
                    .to_owned(),
                "large.txt is now too large to attach and was not sent.".to_owned(),
                "nul.txt is not a text file, and no model reads this type, so it was not sent."
                    .to_owned(),
            ],
            "each skipped file says why"
        );
        privacy.sort_by(|left, right| left.0.cmp(&right.0));
        let records: Vec<String> = privacy
            .iter()
            .map(|(path, bytes)| format!("{path}:{bytes}"))
            .collect();
        assert_eq!(records.len(), 3, "one Privacy record per sent file");
        // The record carries the host's path separator.
        let tail = |name: &str, bytes: u64| format!("{}{name}:{bytes}", std::path::MAIN_SEPARATOR);
        assert!(records[0].ends_with(&tail("again.txt", 5)), "{records:?}");
        assert!(records[1].ends_with(&tail("first.txt", 5)), "{records:?}");
        assert!(records[2].ends_with(&tail("photo.png", 9)), "{records:?}");
    }

    /// An approved Plan announces every path it touched before its outcomes
    /// reach the model, so the next turn can mark old results changed.
    #[test]
    fn an_approved_plan_announces_the_paths_it_touched() {
        let platform = FakePlatform::builder()
            .dir("home")
            .file("home/note.txt", b"note")
            .build();
        let vfs = provider_from(platform);
        let runtime = test_runtime();
        let (sink, mut replies) = tokio::sync::mpsc::unbounded_channel();
        let (reply, reply_rx) = tokio::sync::oneshot::channel();
        let scope = fake_path("home");
        let plan = ai_host::ApprovedPlan {
            id: view_model::assistant::PlanId::from_bytes([3; 16]),
            scope: scope.clone(),
            operations: vec![
                ai_host::tools::plan::PlanOperation::CreateFolder {
                    parent: scope.clone(),
                    name: "planned".to_owned(),
                },
                ai_host::tools::plan::PlanOperation::Rename {
                    source: fake_path("home/note.txt"),
                    new_name: "renamed.txt".to_owned(),
                },
            ],
            decision: view_model::assistant::ApprovalDecision::Approve,
        };

        run(
            Command::AssistantRunPlan {
                plan: Box::new(plan),
                reply,
            },
            RunnerCtx::new(vfs, runtime.handle().clone()),
            sink,
        );
        let mut changed = None;
        runtime.block_on(async {
            loop {
                let message = tokio::time::timeout(Duration::from_secs(5), replies.recv())
                    .await
                    .expect("a reply within the timeout")
                    .expect("one message");
                let done = matches!(&message, Msg::Reply(Reply::AssistantServed));
                if let Msg::Reply(Reply::AssistantChanged { paths }) = message {
                    changed = Some(paths);
                }
                if done {
                    break;
                }
            }
        });
        let outcomes = runtime
            .block_on(reply_rx)
            .expect("the plan answered before the turn continued");
        assert!(
            outcomes
                .iter()
                .all(|outcome| matches!(outcome, ai_host::tools::plan::PlanOutcome::Done(_))),
            "both operations ran: {outcomes:?}"
        );
        let mut paths: Vec<String> = changed
            .expect("the paths were announced")
            .into_iter()
            .map(|path| path.display().to_string())
            .collect();
        paths.sort();
        let mut expected = vec![
            scope.as_path().to_path_buf(),
            fake_path("home/note.txt").as_path().to_path_buf(),
        ]
        .into_iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>();
        expected.sort();
        assert_eq!(paths, expected);
    }
}
