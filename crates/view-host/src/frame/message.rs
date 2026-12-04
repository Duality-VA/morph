//! Frame messages, host requests, host updates and effects.

use std::time::Instant;

use engine_core::error::EngineError;
use view_model::palette::{SystemMode, ThemeChoice};
use view_model::tokens::{Density, FontScale};

use crate::frame::assistant::PanelMessage;
use crate::frame::diagnostics::DiagnosticRow;
use crate::frame::dialog::{DialogMessage, DialogRequest};
use crate::frame::keymap::KeyChord;
use crate::frame::notify::{NotificationAction, NotificationId, NotificationSpec};
use crate::frame::state::{
    ClipboardState, FocusRegion, ListingSummary, Location, LocationPath, OperationStatus, Place,
    PluginRef, ScrapeStatus, SelectionSummary, ViewChoice, ViewChoiceId, WatchState,
};
use crate::frame::toolbar::ToolbarControl;

/// Everything that can change the frame.
#[derive(Debug, Clone, PartialEq)]
pub enum FrameMessage {
    /// A title-bar control was used.
    Window(WindowAction),
    /// The application reports whether the window is maximised.
    WindowMaximized(bool),
    /// A toolbar control was pressed.
    Toolbar(ToolbarControl),
    /// A breadcrumb was pressed.
    CrumbPressed {
        /// The crumb's target depth.
        depth: usize,
    },
    /// The blank part of the path bar was pressed.
    PathBarBlankPressed,
    /// A Settings page was chosen.
    SettingsSection(crate::frame::state::SettingsSection),
    /// The Settings window was closed.
    SettingsClosed,
    /// The "Reopen tabs on start" switch was changed.
    SetReopenTabs(bool),
    /// Square corners (`true`) or rounded ones were chosen.
    SetSquareCorners(bool),
    /// A tab was pressed: it becomes the open tab, and a drag may follow.
    TabPressed(usize),
    /// While a tab is dragged, the pointer moved onto this tab.
    TabEntered(usize),
    /// The mouse button was released after a tab drag.
    TabDragEnded,
    /// A tab's close button, or a middle-click on it.
    TabClosed(usize),
    /// The new-tab button.
    NewTab,
    /// A middle-click on an entry: open it in a new tab behind this one.
    OpenEntryInNewTab(view_model::action::SessionId),
    /// The Settings title bar was pressed; the card is at this corner now.
    SettingsDragStarted {
        /// The card's left edge.
        x: i32,
        /// The card's top edge.
        y: i32,
    },
    /// The pointer moved while the Settings window is open.
    SettingsPointer {
        /// Window x.
        x: i32,
        /// Window y.
        y: i32,
    },
    /// The mouse button was released after a Settings drag.
    SettingsDragEnded,
    /// A right-click asked for the context menu at this window position.
    OpenContextMenu(crate::frame::state::ContextMenu),
    /// A context-menu command was chosen.
    ContextChosen(crate::frame::state::ContextItem),
    /// The pointer entered a context-menu row: `true` for the "New" row,
    /// which opens its submenu, `false` for any other, which closes it.
    ContextSubmenu(bool),
    /// A mouse button was pressed anywhere while the path editor was open.
    PointerPressed,
    /// The pointer moved while a path bar was open.
    PointerMoved {
        /// The pointer's vertical position, in whole logical pixels.
        y: u16,
    },
    /// Whether the path bar's field (address or search) still has focus after
    /// a pointer press.
    PathEditorFocus(bool),
    /// Enter was pressed in the search field.
    SearchSubmitted,
    /// The path editor's text changed.
    PathEditChanged(String),
    /// The path editor was submitted.
    PathEditSubmitted,
    /// The filter text changed.
    FilterChanged(String),
    /// A place row was pressed.
    PlacePressed {
        /// The place's index.
        index: usize,
    },
    /// An uncaptured press landed in a region.
    RegionPressed(FocusRegion),
    /// A view was chosen from the switcher.
    ViewChosen(ViewChoiceId),
    /// A plugin was chosen in the view switcher's left column.
    ViewModalPluginChosen(String),
    /// The theme choice changed.
    SetTheme(ThemeChoice),
    /// The font scale changed.
    SetFontScale(FontScale),
    /// The density changed.
    SetDensity(Density),
    /// The interface font family changed.
    SetFontFamily(String),
    /// The editor program the Settings screen chose changed. Empty means
    /// auto-detect.
    SetEditor(String),
    /// The Code editor button was pressed: open or close its menu.
    ToggleEditorMenu,
    /// A press outside the Code editor menu closed it.
    CloseEditorMenu,
    /// The platform theme changed.
    SystemModeChanged(SystemMode),
    /// The divider was pressed.
    DividerPressed,
    /// The pointer moved while dragging.
    CursorMoved {
        /// The pointer's horizontal position.
        x: f32,
    },
    /// The pointer drag ended.
    DragEnded,
    /// A key event arrived.
    Key {
        /// The key chord.
        chord: KeyChord,
        /// Whether this is an auto-repeat.
        repeat: bool,
        /// Whether a widget captured the event.
        captured: bool,
    },
    /// A focus query was answered.
    TextFocusResolved {
        /// The chord that triggered the query.
        chord: KeyChord,
        /// Whether a text field has focus.
        focused: bool,
    },
    /// The outside-card layer was pressed.
    ClosePopover,
    /// A press on an open card's own background was consumed, so it must not
    /// reach the dismiss layer underneath.
    ConsumePress,
    /// Cancel the running operation.
    CancelOperation,
    /// Open the diagnostics panel.
    OpenDiagnostics,
    /// Close the diagnostics panel.
    CloseDiagnostics,
    /// Forget every recorded diagnostic.
    ClearDiagnostics,
    /// Retry a plugin from the diagnostics drawer.
    RetryPlugin(PluginRef),
    /// Clear the filter without moving focus.
    ClearFilter,
    /// A dialog's widget sent a message.
    Dialog(DialogMessage),
    /// A notification's widget sent a message.
    Notification(NotificationMessage),
    /// A timer tick, used to expire notifications.
    Tick(Instant),
    /// A host update arrived.
    Host(HostUpdate),
    /// The assistant panel sent a message.
    Assistant(PanelMessage),
}

/// A message from a notification card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationMessage {
    /// Close the notification.
    Dismiss(NotificationId),
    /// Expand or collapse its details.
    ToggleDetails(NotificationId),
    /// Press its control.
    Act(NotificationId),
}

/// What the frame asks the application to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostRequest {
    /// Navigate.
    Navigate(NavTarget),
    /// Refresh the location.
    Refresh,
    /// Create a folder.
    NewFolder,
    /// Create an empty file of this kind, after asking for its name.
    NewFile(crate::frame::state::NewFileKind),
    /// Create an empty file with this name.
    CreateFile {
        /// The trimmed name.
        name: String,
    },
    /// Cut the selection.
    Cut,
    /// Copy the selection.
    Copy,
    /// Paste the clipboard.
    Paste,
    /// Rename the selected entry.
    Rename,
    /// Move the selection to the trash.
    Trash,
    /// Delete the selection permanently.
    DeletePermanently,
    /// Select everything.
    SelectAll,
    /// Open the selection, as a double-click would.
    OpenSelection,
    /// Open a tab on the Home location and show it.
    NewTab,
    /// Show the tab at this index.
    SwitchTab(usize),
    /// Close the tab at this index.
    CloseTab(usize),
    /// Move a tab to a new place in the strip.
    MoveTab {
        /// Where it was.
        from: usize,
        /// Where it goes.
        to: usize,
    },
    /// Open a folder in a new tab: `entry`, or the selected folder when
    /// `None`. A background tab is added behind the open one.
    OpenInNewTab {
        /// The entry to open; the selection when `None`.
        entry: Option<view_model::action::SessionId>,
        /// Whether the new tab stays behind the open one.
        background: bool,
    },
    /// Clear the selection.
    ClearSelection,
    /// Switch to a view.
    SwitchView(ViewChoiceId),
    /// The filter changed.
    FilterChanged(String),
    /// Hidden files changed.
    ShowHiddenChanged(bool),
    /// Cancel the running operation.
    CancelOperation,
    /// Open diagnostics.
    OpenDiagnostics,
    /// Forget every recorded diagnostic.
    ClearDiagnostics,
    /// Create a folder with this name.
    CreateFolder {
        /// The trimmed name.
        name: String,
    },
    /// Rename the selected entry to this name.
    SubmitRename {
        /// The trimmed name.
        name: String,
    },
    /// Confirm the permanent delete.
    ConfirmDeletePermanently,
    /// Confirm the permanent delete because there is no Trash.
    ConfirmDeleteWithoutTrash,
    /// Open the link the open dialog showed.
    ConfirmOpenUri,
    /// Open the entry the open-with dialog showed.
    ConfirmOpenWith,
    /// Open the folder of the Settings_File, where `open_with.editor` is set.
    OpenSettingsFolder,
    /// Grant a plugin a Permission the user just confirmed.
    GrantPermission {
        /// The plugin id.
        plugin: String,
        /// The Permission's manifest name.
        permission: String,
    },
    /// Retry a plugin.
    RetryPlugin(PluginRef),
    /// Use the default explorer instead of the failed view.
    UseDefaultExplorer,
    /// Open the plugin directory.
    OpenPluginDirectory,
}

/// A navigation target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavTarget {
    /// Go back.
    Back,
    /// Go forward.
    Forward,
    /// Go up.
    Up,
    /// Go to a breadcrumb depth.
    Crumb {
        /// The target depth.
        depth: usize,
    },
    /// Go to a place.
    Place {
        /// The place's index.
        index: usize,
    },
    /// Go to a typed path.
    Typed(String),
}

/// What the application tells the frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostUpdate {
    /// A navigation completed.
    Navigated {
        /// The new location.
        location: Location,
        /// How navigation happened.
        how: NavKind,
    },
    /// A typed path was rejected.
    PathRejected {
        /// Why it was rejected.
        reason: String,
    },
    /// The places and home location changed.
    Places {
        /// The new places.
        places: Vec<Place>,
        /// The new home location.
        home: Option<LocationPath>,
    },
    /// The listing changed.
    Listing(ListingSummary),
    /// The selection changed.
    Selection(SelectionSummary),
    /// The measured size of the selected folders changed; `None` when the
    /// selection holds no folders.
    FolderSize(Option<crate::frame::state::FolderSize>),
    /// The offered views changed.
    Views(Vec<ViewChoice>),
    /// The watch state changed.
    Watch(WatchState),
    /// The clipboard changed.
    Clipboard(ClipboardState),
    /// The operation changed.
    Operation {
        /// The running operation.
        status: Option<OperationStatus>,
        /// Queued operations.
        queued: u32,
    },
    /// The plugin-issue count changed.
    Issues(u32),
    /// The scrape changed.
    Scrape(Option<ScrapeStatus>),
    /// Open a dialog.
    OpenDialog(DialogRequest),
    /// The dialog's request was rejected.
    DialogRejected(EngineError),
    /// The dialog's request succeeded.
    DialogClosed,
    /// Raise a notification.
    Notify(NotificationSpec),
    /// Show a notification with one control that raises a request.
    NotifyWithAction {
        /// The notification.
        spec: NotificationSpec,
        /// The control and what it asks.
        action: NotificationAction,
    },
    /// Show a short note in the status bar for a few seconds.
    StatusNote {
        /// The text.
        text: String,
        /// When it was raised.
        raised_at: std::time::Instant,
    },
    /// Replace the diagnostics rows.
    Diagnostics(Vec<DiagnosticRow>),
    /// The tabs changed: their titles in order and the open one's index.
    Tabs {
        /// Each tab's title.
        titles: Vec<String>,
        /// The open tab.
        active: usize,
    },
}

/// How a navigation happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavKind {
    /// A new location.
    New,
    /// Back.
    Back,
    /// Forward.
    Forward,
    /// Another tab was shown: the history is that tab's own, so nothing is
    /// recorded.
    Switch,
}

/// Side effects the Iced shell performs after `reduce`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Ask the application to perform a request.
    Request(HostRequest),
    /// Focus a text field.
    FocusField(FieldSlot),
    /// Select all text in a field.
    SelectAllInField(FieldSlot),
    /// Select a grapheme range in a field.
    SelectRangeInField {
        /// The field.
        slot: FieldSlot,
        /// The first grapheme.
        start: usize,
        /// The end grapheme, exclusive.
        end: usize,
    },
    /// Remove focus from every field.
    BlurFields,
    /// Scroll the assistant transcript to its newest item.
    SnapTranscript,
    /// Ask whether the path editor still has focus; the answer arrives as
    /// [`FrameMessage::PathEditorFocus`].
    QueryPathEditorFocus,
    /// Query whether a text field is focused.
    QueryTextFocus {
        /// The chord that triggered the query.
        chord: KeyChord,
        /// Whether to query the path editor as well as the filter.
        path_editor: bool,
    },
}

/// A window-management request from the custom title bar.
///
/// The frame cannot touch the window itself; the application performs these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowAction {
    /// Begin moving the window with the pointer.
    Drag,
    /// Minimise the window.
    Minimize,
    /// Maximise the window, or restore it when already maximised.
    ToggleMaximize,
    /// Close the window through the normal teardown path.
    Close,
}
/// A text-field slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldSlot {
    /// The path editor.
    PathEditor,
    /// The filter field.
    Filter,
    /// The open dialog's name field.
    DialogName,
    /// The assistant panel's composer.
    PanelComposer,
    /// The assistant panel's model search field.
    ModelSearch,
}

/// A command the keymap resolves to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FrameCommand {
    /// Go back.
    Back,
    /// Go forward.
    Forward,
    /// Go up.
    Up,
    /// Refresh.
    Refresh,
    /// Edit the path.
    EditPath,
    /// Focus the filter.
    FocusFilter,
    /// Toggle hidden files.
    ToggleHidden,
    /// Select all entries.
    SelectAll,
    /// Copy.
    Copy,
    /// Cut.
    Cut,
    /// Paste.
    Paste,
    /// Rename.
    Rename,
    /// Move to the trash.
    Trash,
    /// Delete permanently.
    DeletePermanently,
    /// Create a new folder.
    NewFolder,
    /// The Esc cascade.
    Escape,
    /// Focus the next region.
    FocusNext,
    /// Focus the previous region.
    FocusPrevious,
    /// Open a new tab.
    NewTab,
    /// Close the open tab.
    CloseTab,
    /// Show the next tab.
    NextTab,
    /// Show the previous tab.
    PreviousTab,
    /// Open or close the view switcher.
    ViewSwitcher,
}
