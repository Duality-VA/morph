//! The messages the shell sends itself (design "Message flow").

use std::time::Instant;

use engine_core::{ChangeEvent, DirectoryPage, Entry, Result, Root, VfsPath};
use plugin_host::{Response, Responses, Runtime};
use view_host::FrameMessage;
use view_host::template::TemplateMessage;
use view_host::view_area::ViewAreaMessage;

use crate::command::StatIntent;
use crate::settings::Settings;

/// How a Settings_File read ended (Requirement 23.4, 23.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadOutcome {
    /// The file does not exist, so the defaults apply.
    Missing,
    /// The file parsed.
    Loaded(Settings),
    /// The file did not parse, so it was moved aside and the defaults apply.
    Damaged {
        /// The parse error, for the warning.
        message: String,
    },
    /// The file could not be read at all.
    Error {
        /// The read error, for the warning.
        message: String,
    },
}

/// Every message the `Update_Function` accepts.
#[allow(clippy::large_enum_variant)]
pub enum Msg {
    /// A message from the frame, already produced by the UI layer.
    Frame(FrameMessage),
    /// A message from the active template.
    Template(TemplateMessage),
    /// A message from the view area.
    ViewArea(ViewAreaMessage),
    /// A plugin `Response` delivered by the Response_Pump.
    Response(Response),
    /// One assistant event delivered by the Assistant_Pump.
    AssistantEvent(ai_host::AssistantEvent),
    /// One tool call the gated Turn asks the Shell to perform.
    AssistantToolRequest {
        /// The Turn that asked.
        turn: view_model::assistant::TurnId,
        /// The already-decided call.
        request: ai_host::ToolRequest,
        /// The reply the Turn waits on.
        reply: tokio::sync::oneshot::Sender<ai_host::ToolResult>,
    },
    /// One Approval_Card the gated Turn waits on.
    AssistantApprovalRequest {
        /// The Turn that asked.
        turn: view_model::assistant::TurnId,
        /// The card to show.
        card: view_model::assistant::ApprovalCard,
        /// The reply the Turn waits on.
        reply: tokio::sync::oneshot::Sender<view_model::assistant::ApprovalDecision>,
    },
    /// One approved Plan the gated Turn asks the Shell to run.
    AssistantPlanRequest {
        /// The Turn that asked.
        turn: view_model::assistant::TurnId,
        /// The immutable approved Plan.
        plan: Box<ai_host::ApprovedPlan>,
        /// The reply the Turn waits on.
        reply: tokio::sync::oneshot::Sender<Vec<ai_host::PlanOutcome>>,
    },
    /// One project Tool the gated Turn asks the Shell to run.
    AssistantProjectCall {
        /// The Turn that asked.
        turn: view_model::assistant::TurnId,
        /// The typed project call.
        call: ai_host::ProjectCall,
        /// The reply the Turn waits on.
        reply: tokio::sync::oneshot::Sender<ai_host::ProjectOutcome>,
    },
    /// The outcome of an asynchronous Command.
    Reply(Reply),
    /// An Iced lifecycle event.
    Lifecycle(Lifecycle),
}

/// Iced lifecycle events the shell acts on.
pub enum Lifecycle {
    /// One update tick; the caller sets the clock so `update` reads none.
    Tick(Instant),
    /// The window gained focus, so the Places are re-read (Requirement 6.2).
    Focused,
    /// The window asked to close (Requirements 3.1, 3.8).
    CloseRequested,
}

/// The outcome of an asynchronous Command.
#[allow(clippy::large_enum_variant)]
pub enum Reply {
    /// The Places the engine can start browsing from (Requirements 2.2, 6.1).
    Roots(Result<Vec<Root>>),
    /// The Plugin_Runtime started, with the Responses channel the
    /// Response_Pump reads (Requirements 10.2, 10.8).
    PluginsStarted {
        /// The runtime, moved out of the dedicated start thread.
        ///
        /// Boxed because it is the only large value the shell ever moves, and
        /// an unboxed `Runtime` would make every `Msg` 1.4 KiB.
        runtime: Box<Runtime>,
        /// The Responses channel behind the Response_Pump.
        responses: Responses,
    },
    /// A folder-size walk reported progress or finished.
    FolderSize {
        /// The walk's generation.
        generation: u64,
        /// The size so far, or the final size.
        size: view_host::frame::state::FolderSize,
    },
    /// One page of a Location listing.
    Listed {
        /// The generation the page belongs to.
        generation: u64,
        /// The listing epoch the page belongs to.
        epoch: u64,
        /// The folder that was listed.
        path: VfsPath,
        /// The page or the engine error.
        result: Result<DirectoryPage>,
    },
    /// The Watch of the open Location returned (Requirement 8.1).
    WatchOpened {
        /// The generation the watch belongs to.
        generation: u64,
        /// Whether a stream was opened.
        result: Result<()>,
    },
    /// One change the Watch reported (Requirement 8.4).
    WatchEvent {
        /// The generation the watch belongs to.
        generation: u64,
        /// The change.
        event: ChangeEvent,
    },
    /// The Watch stream ended without the Shell closing it (Requirement 8.11).
    WatchEnded {
        /// The generation the watch belonged to.
        generation: u64,
    },
    /// One `stat` the Shell asked for.
    Stat {
        /// The path that was examined.
        path: VfsPath,
        /// Why it was examined.
        intent: StatIntent,
        /// The entry or the engine error.
        result: Result<Entry>,
    },
    /// One thumbnail decode ended.
    ThumbDecoded {
        /// The Thumbnail_Cache generation the decode belongs to.
        generation: u64,
        /// The cache key.
        key: crate::thumbs::ThumbKey,
        /// The pixels or the failure.
        result: std::result::Result<crate::thumbs::Rgba, crate::thumbs::ThumbFailure>,
    },
    /// A `folders = "size"` walk answered.
    SvgThumbLoaded {
        /// The Thumbnail_Cache generation the load belongs to.
        generation: u64,
        /// The cache key.
        key: crate::thumbs::ThumbKey,
        /// The SVG bytes or the failure.
        result: std::result::Result<Vec<u8>, crate::thumbs::ThumbFailure>,
    },
    /// One page of an expanded folder's child listing (Requirement 13.1).
    ChildListed {
        /// The generation the page belongs to.
        generation: u64,
        /// The expanded folder's Session_Id.
        dir: plugin_host::SessionId,
        /// The folder that was listed.
        path: VfsPath,
        /// Whether this listing re-opens a renamed expanded folder.
        reopen: bool,
        /// The page or the engine error.
        result: Result<DirectoryPage>,
    },
    /// A folder's Child_Count answered.
    ChildrenCounted {
        /// The Child_Counts generation the request belongs to.
        generation: u64,
        /// The counted folder's Session_Id.
        id: plugin_host::SessionId,
        /// The count or the engine error.
        result: std::result::Result<view_model::value::ChildCount, engine_core::EngineError>,
    },
    /// A `folders = "size"` walk answered.
    FolderSizeMeasured {
        /// The Folder_Size generation the request belongs to.
        generation: u64,
        /// The measured folder's Session_Id.
        id: plugin_host::SessionId,
        /// The size or the engine error.
        result:
            std::result::Result<view_model::value::FolderSize, engine_core::EngineError>,
    },
    /// A `create_dir` answered (Requirement 18.2).
    Created {
        /// The load generation the request belongs to.
        generation: u64,
        /// The name exactly as submitted.
        name: String,
        /// The new entry or the engine error.
        result: Result<Entry>,
    },
    /// A `rename` answered (Requirement 18.8).
    Renamed {
        /// The load generation the request belongs to.
        generation: u64,
        /// The entry's old path.
        path: VfsPath,
        /// The new entry or the engine error.
        result: Result<Entry>,
    },
    /// `Vfs::start` answered for one operation (Requirement 17.2).
    OperationStarted {
        /// The load generation the request belongs to.
        generation: u64,
        /// Whether the operation started.
        result: Result<()>,
    },
    /// One event of the running operation (Requirements 17.6 to 17.12).
    OperationEvent {
        /// The load generation the request belongs to.
        generation: u64,
        /// The event.
        event: engine_core::OperationEvent,
    },
    /// The Opener answered (Requirements 22.1, 22.3).
    Opened {
        /// The path the Shell asked to open.
        path: VfsPath,
        /// Whether the platform opened it.
        result: std::result::Result<(), crate::opener_impl::OpenError>,
    },
    /// The user plugin directory was created if needed and handed to the
    /// Opener (Requirement 12.8).
    PluginDirectoryOpened {
        /// Whether the directory exists and the platform opened it.
        result: std::result::Result<(), crate::opener_impl::OpenError>,
    },
    /// The Grant_Store read ended (Requirement 47.2).
    GrantsLoaded {
        /// How the read ended.
        outcome: crate::grants::GrantsLoad,
    },
    /// The Grant_Store write ended.
    GrantsStored {
        /// `Err` carries the platform message.
        result: std::result::Result<(), String>,
    },
    /// The Settings_File read ended (Requirements 23.4, 23.5).
    SettingsLoaded {
        /// How the read ended.
        outcome: LoadOutcome,
    },
    /// The Settings_File write ended (Requirement 23.7).
    SettingsStored {
        /// `Err` carries the platform message.
        result: std::result::Result<(), String>,
    },
    /// The Assistant_Runtime started (Requirements 31.1, 31.2).
    AssistantStarted {
        /// The queue handle.
        handle: ai_host::AssistantHandle,
        /// The event stream the pump reads.
        events: ai_host::AssistantEvents,
    },
    /// A connection test ended.
    AssistantTested {
        /// The Setup generation.
        generation: u64,
        /// The discovery or a safe inline message.
        result: std::result::Result<ai_host::ModelDiscovery, String>,
    },
    /// A saved Connection's models were listed for the model picker.
    AssistantModels {
        /// The Connection.
        connection: view_model::assistant::ConnectionId,
        /// The models or a safe inline message.
        result: std::result::Result<Vec<ai_host::ModelOption>, String>,
        /// The active model's provider-supplied reasoning-effort variants.
        efforts: Vec<String>,
        /// The files the model reads besides text.
        inputs: view_model::attachment::InputSupport,
    },
    /// A connection save ended.
    AssistantConnectionSaved {
        /// The Setup generation.
        generation: u64,
        /// The saved connection.
        connection: view_model::assistant::Connection,
        /// `Err` carries a safe message.
        result: std::result::Result<(), String>,
    },
    /// A Turn was queued.
    AssistantTurnQueued {
        /// The Turn's identity.
        turn: view_model::assistant::TurnId,
    },
    /// A Stop request was queued.
    AssistantStopped,
    /// The active Connection has no saved key.
    AssistantMissingKey {
        /// The connection that needs a key.
        connection: view_model::assistant::Connection,
    },
    /// A Shell warning for the open transcript.
    AssistantWarning(String),
    /// The Chat_Store write ended.
    AssistantChatSaved {
        /// `Err` carries a safe message.
        result: std::result::Result<(), String>,
    },
    /// An inline-code file link was stat-ed.
    AssistantFileLink {
        /// The link text.
        path: String,
        /// The entry and its resolved path, absent when it no longer exists.
        result: std::result::Result<Option<(VfsPath, Entry)>, String>,
    },
    /// The inline code spans that resolve inside the scope.
    AssistantLinksResolved(Vec<String>),
    /// One project Tool's IO finished.
    AssistantProjectIoDone {
        /// The Turn that asked, or `None` for a Panel action.
        turn: Option<view_model::assistant::TurnId>,
        /// The typed request that ran.
        call: ai_host::ProjectCall,
        /// What the IO produced.
        outcome: crate::assistant::project::tools::IoOutcome,
        /// The reply the Turn waits on.
        reply: tokio::sync::oneshot::Sender<ai_host::ProjectOutcome>,
    },
    /// The Draft_Reload window ended; load the newest Draft.
    AssistantDraftReady {
        /// The Turn the edit belongs to.
        turn: view_model::assistant::TurnId,
        /// The prepared Draft.
        prepared: Box<plugin_host::PreparedPlugin>,
    },
    /// A Panel project action produced its answer.
    AssistantPanelOutcome(ai_host::ProjectOutcome),
    /// The Project_Store was read at start.
    AssistantProjectsLoaded(crate::assistant::project::store::LoadedRecords),
    /// A Revert finished and the Draft is ready to reload.
    AssistantReverted {
        /// The reloaded Draft, or why the revert failed.
        result: std::result::Result<Box<plugin_host::PreparedPlugin>, String>,
    },
    /// One Project_Store record was written.
    AssistantProjectRecordSaved,
    /// A plugin the user owns was deleted from the landing.
    AssistantPluginDeleted {
        /// The plugin id.
        plugin: String,
        /// Why part of the delete failed, when it did.
        error: Option<String>,
    },
    /// The History list the Chat_Store loaded.
    AssistantHistory(Vec<view_host::frame::assistant::HistoryRow>),
    /// A History mutation ended.
    AssistantHistoryChanged {
        /// The reloaded rows, or a safe message.
        result: std::result::Result<Vec<view_host::frame::assistant::HistoryRow>, String>,
    },
    /// A saved Conversation was loaded.
    AssistantChatOpened(Box<view_model::assistant::Conversation>),
    /// A Connection's key was deleted.
    AssistantConnectionRemoved {
        /// The Connection.
        id: view_model::assistant::ConnectionId,
        /// `Err` carries a safe message.
        result: std::result::Result<(), String>,
    },
    /// One content-bearing tool result was sent to the provider.
    AssistantPrivacy {
        /// The path it came from, when known.
        path: Option<String>,
        /// How many bytes were sent.
        bytes: u64,
    },
    /// A bridge request was served; it answers on its own channel.
    AssistantServed,
    /// A metadata tool result worth keeping for the next turns.
    AssistantRemember(Box<crate::assistant::memory::Remembered>),
    /// An approved plan touched these paths, whatever its operations came to.
    AssistantChanged {
        /// Every path the plan's operations name.
        paths: Vec<std::path::PathBuf>,
    },
    /// A URL was handed to the platform browser.
    UrlOpened {
        /// Whether the platform opened it.
        result: std::result::Result<(), crate::opener_impl::OpenError>,
    },
    /// A Uri_Action was handed to its platform handler.
    UriOpened {
        /// Whether the platform opened it.
        result: std::result::Result<(), crate::opener_impl::OpenError>,
    },
    /// The resolved application was started.
    OpenedWith {
        /// Whether it started.
        result: std::result::Result<(), crate::open_with::LaunchError>,
    },
    /// A Command task panicked or was cancelled.
    CommandFailed {
        /// What failed, for the diagnostic.
        what: String,
    },
}

impl Reply {
    /// Whether this reply completes the Command that produced it.
    ///
    /// The headless harness uses it to know when the shell is idle: a watch
    /// yields its `WatchOpened` and then any number of `WatchEvent` values and
    /// one `WatchEnded`, while every other Command yields exactly one terminal
    /// reply.
    ///
    /// So a Command that reports more than once must have exactly one terminal
    /// reply among them. `AssistantHistoryOpen` reports the opened conversation
    /// first and then the reloaded History list; only the list completes it. The
    /// counter is otherwise decremented twice for one Command, the harness stops
    /// waiting while a conversation save is still running, and that late save can
    /// recreate a chat file the user has just deleted.
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        !matches!(
            self,
            Self::WatchEvent { .. }
                | Self::WatchEnded { .. }
                | Self::OperationEvent { .. }
                | Self::AssistantChatOpened(_)
                | Self::AssistantRemember(_)
                | Self::AssistantChanged { .. }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use view_model::assistant::Conversation;

    #[test]
    fn a_command_has_exactly_one_terminal_reply() {
        // The history open reports twice; only the list completes the Command,
        // or the harness stops waiting while the conversation save still runs.
        assert!(
            !Reply::AssistantChatOpened(Box::new(Conversation {
                id: view_model::assistant::ConversationId::from_bytes([0; 16]),
                title: String::new(),
                mode: view_model::assistant::Mode::Assist,
                messages: Vec::new(),
                timeline: Vec::new(),
                project: None,
                created_at_ms: 0,
                changed_at_ms: 0,
            }))
            .is_terminal()
        );
        assert!(
            Reply::AssistantHistoryChanged {
                result: Ok(Vec::new())
            }
            .is_terminal(),
            "the reloaded list completes the open"
        );
        // A command that answers on its own channel still acks once.
        assert!(Reply::AssistantServed.is_terminal());
        // A stream yields one terminal reply at its end.
        assert!(!Reply::WatchEnded { generation: 1 }.is_terminal());
        assert!(Reply::Roots(Ok(Vec::new())).is_terminal());
    }

    #[test]
    fn assistant_memory_and_change_side_effects_are_not_terminal_replies() {
        // They report a side effect of a Turn, not the completion of the
        // Command that started it, so the headless harness keeps waiting.
        let remembered = crate::assistant::memory::Remembered {
            seq: 1,
            tool: "list".to_owned(),
            args: "{}".to_owned(),
            path: std::path::PathBuf::from("home"),
            show_hidden: false,
            modified_ms: None,
            at_ms: 0,
            text: "one entry".to_owned(),
        };
        assert!(!Reply::AssistantRemember(Box::new(remembered)).is_terminal());
        assert!(
            !Reply::AssistantChanged {
                paths: vec![std::path::PathBuf::from("home/note.txt")],
            }
            .is_terminal()
        );
        // A privacy notice is an ack, unlike the two side effects above.
        assert!(
            Reply::AssistantPrivacy {
                path: None,
                bytes: 1
            }
            .is_terminal()
        );
    }
}
