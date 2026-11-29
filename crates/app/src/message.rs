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
pub enum Msg {
    /// A message from the frame, already produced by the UI layer.
    Frame(FrameMessage),
    /// A message from the active template.
    Template(TemplateMessage),
    /// A message from the view area.
    ViewArea(ViewAreaMessage),
    /// A plugin `Response` delivered by the Response_Pump.
    Response(Response),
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
    /// one `WatchEnded`, while every other Command yields exactly one reply.
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        !matches!(
            self,
            Self::WatchEvent { .. } | Self::WatchEnded { .. } | Self::OperationEvent { .. }
        )
    }
}
