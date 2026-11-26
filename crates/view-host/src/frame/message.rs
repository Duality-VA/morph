//! Frame messages, host requests, host updates and effects.

use view_model::palette::{SystemMode, ThemeChoice};
use view_model::tokens::{Density, FontScale};

use crate::frame::keymap::KeyChord;
use crate::frame::state::{
    ClipboardState, FocusRegion, ListingSummary, Location, LocationPath, OperationStatus, Place,
    ScrapeStatus, SelectionSummary, ViewChoice, ViewChoiceId, WatchState,
};
use crate::frame::toolbar::ToolbarControl;

/// Everything that can change the frame.
#[derive(Debug, Clone, PartialEq)]
pub enum FrameMessage {
    /// A toolbar control was pressed.
    Toolbar(ToolbarControl),
    /// A breadcrumb was pressed.
    CrumbPressed {
        /// The crumb's target depth.
        depth: usize,
    },
    /// The blank part of the path bar was pressed.
    PathBarBlankPressed,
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
    /// The theme choice changed.
    SetTheme(ThemeChoice),
    /// The font scale changed.
    SetFontScale(FontScale),
    /// The density changed.
    SetDensity(Density),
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
    /// A host update arrived.
    Host(HostUpdate),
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
    /// Remove focus from every field.
    BlurFields,
    /// Query whether a text field is focused.
    QueryTextFocus {
        /// The chord that triggered the query.
        chord: KeyChord,
        /// Whether to query the path editor as well as the filter.
        path_editor: bool,
    },
}

/// A text-field slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldSlot {
    /// The path editor.
    PathEditor,
    /// The filter field.
    Filter,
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
}
