//! The plain state the frame draws from.

use engine_core::dto::{EntryKind, RootKind};
use engine_core::path::VfsPath;
use view_model::palette::{SystemMode, ThemeChoice};
use view_model::tokens::{Density, FontScale};

use crate::frame::assistant::PanelState;
use crate::frame::diagnostics::DiagnosticsPanel;
use crate::frame::dialog::Dialog;
use crate::frame::metrics;
use crate::frame::notify::NotificationStack;

/// A short note in the status bar, shown for a few seconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusNote {
    /// The text.
    pub text: String,
    /// When it was raised.
    pub raised_at: std::time::Instant,
}

impl StatusNote {
    /// How long a note stays.
    pub const LIFETIME: std::time::Duration = std::time::Duration::from_secs(5);
}

/// Everything the frame draws. One window, exactly one pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameState {
    /// Display settings.
    pub settings: DisplaySettings,
    /// The platform theme.
    pub system_mode: SystemMode,
    /// The places shown in the sidebar.
    pub places: Vec<Place>,
    /// Installed font families for the Settings picker.
    pub font_families: Vec<String>,
    /// The home location, when known.
    pub home: Option<LocationPath>,
    /// The one pane.
    pub pane: PaneState,
    /// The focused region.
    pub focus: FocusRegion,
    /// The open popover, if any.
    pub popover: Option<Popover>,
    /// The plugin the view switcher modal is showing.
    pub view_modal_plugin: Option<String>,
    /// Whether the divider is being dragged.
    pub sidebar_dragging: bool,
    /// The clipboard state.
    pub clipboard: ClipboardState,
    /// The running operation, if any.
    pub operation: Option<OperationStatus>,
    /// The number of queued operations.
    pub queued_operations: u32,
    /// The number of plugin issues.
    pub plugin_issues: u32,
    /// The current scrape, if any.
    pub scrape: Option<ScrapeStatus>,
    /// The open dialog, if any.
    pub dialog: Option<Dialog>,
    /// The notification stack.
    pub notifications: NotificationStack,
    /// A short note in the status bar, such as `Opening <uri>`.
    pub status_note: Option<StatusNote>,
    /// The diagnostics drawer.
    pub diagnostics: DiagnosticsPanel,
    /// The assistant panel, retained while it is closed.
    pub assistant: PanelState,
    /// Whether the window is maximised, so the title bar shows the right glyph.
    pub window_maximized: bool,
    /// The pointer's last known vertical position, while a bar is open.
    pub pointer_y: Option<u16>,
    /// Whether the sidebar is collapsed to its icon rail.
    pub sidebar_collapsed: bool,
    /// The open right-click menu, if any.
    pub context_menu: Option<ContextMenu>,
    /// The Settings window, while it is open.
    pub settings_window: Option<SettingsWindow>,
    /// The open tabs' titles, in order; the application sends them.
    pub tabs: Vec<String>,
    /// The index of the tab on screen.
    pub active_tab: usize,
    /// The tab being dragged to a new place, while the button is held.
    pub tab_drag: Option<usize>,
}

impl FrameState {
    /// Builds the startup state: no location, no places and default settings.
    pub fn new(settings: DisplaySettings) -> Self {
        Self {
            settings,
            system_mode: SystemMode::Unknown,
            places: Vec::new(),
            font_families: Vec::new(),
            home: None,
            pane: PaneState::default(),
            focus: FocusRegion::Sidebar,
            popover: None,
            view_modal_plugin: None,
            sidebar_dragging: false,
            clipboard: ClipboardState::Empty,
            operation: None,
            queued_operations: 0,
            plugin_issues: 0,
            scrape: None,
            dialog: None,
            notifications: NotificationStack::default(),
            status_note: None,
            diagnostics: DiagnosticsPanel::default(),
            assistant: PanelState::default(),
            window_maximized: false,
            pointer_y: None,
            sidebar_collapsed: false,
            context_menu: None,
            settings_window: None,
            tabs: vec!["New tab".to_owned()],
            active_tab: 0,
            tab_drag: None,
        }
    }

    /// The sidebar's drawn width: the rail when collapsed, else the setting.
    ///
    /// Layout code uses this, not `settings.sidebar_width`, so the view area
    /// and the assistant panel follow the collapse.
    pub fn sidebar_px(&self) -> u16 {
        if self.sidebar_collapsed {
            crate::frame::metrics::SIDEBAR_COLLAPSED
        } else {
            self.settings.sidebar_width.px()
        }
    }

    /// Whether the frame is capturing input for a modal dialog.
    pub fn captures_input(&self) -> bool {
        self.dialog.is_some()
    }
}

/// Per-pane state: what tabs or split panes would duplicate.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PaneState {
    /// The current location.
    pub location: Option<Location>,
    /// Navigable history.
    pub history: History,
    /// The listing summary.
    pub listing: ListingSummary,
    /// The selection summary.
    pub selection: SelectionSummary,
    /// The offered views.
    pub views: Vec<ViewChoice>,
    /// The filter text.
    pub filter: String,
    /// The path editor, when editing.
    pub path_edit: Option<PathEdit>,
    /// The size of the selected folders, when the selection holds any.
    pub folder_size: Option<FolderSize>,
    /// The path bar's search mode (Ctrl+F), when on.
    ///
    /// The bar shows one field instead of the breadcrumbs. Text that looks like
    /// a path is held here and navigates on Enter; any other text is the
    /// filter. The mode stays on while unfocused if there is text, so an
    /// active filter is always visible.
    pub search: Option<String>,
    /// The watch state.
    pub watch: WatchState,
}

/// Display settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplaySettings {
    /// The theme choice.
    pub theme: ThemeChoice,
    /// The font scale.
    pub font_scale: FontScale,
    /// The row density.
    pub density: Density,
    /// The sidebar width.
    pub sidebar_width: SidebarWidth,
    /// Whether hidden files are shown.
    pub show_hidden: bool,
    /// Whether the last session's tabs reopen on the next start.
    pub reopen_tabs: bool,
    /// Whether the interface draws square corners instead of rounded ones.
    pub square_corners: bool,
    /// The interface's sans-serif font family.
    pub font_family: &'static str,
    /// The program the Settings screen chose for the editor role. Empty
    /// means auto-detect.
    pub editor: &'static str,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::System,
            font_scale: FontScale::DEFAULT,
            density: Density::Comfortable,
            sidebar_width: SidebarWidth::default(),
            show_hidden: false,
            reopen_tabs: false,
            square_corners: false,
            font_family: "Inter",
            editor: "",
        }
    }
}

/// A clamped sidebar width.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SidebarWidth(u16);

impl SidebarWidth {
    /// The minimum width.
    pub const MIN: u16 = metrics::SIDEBAR_MIN;
    /// The maximum width.
    pub const MAX: u16 = metrics::SIDEBAR_MAX;
    /// The default width.
    pub const DEFAULT: u16 = metrics::SIDEBAR_DEFAULT;

    /// Clamps a width into the accepted range.
    pub const fn clamped(px: u16) -> Self {
        let px = if px < Self::MIN {
            Self::MIN
        } else if px > Self::MAX {
            Self::MAX
        } else {
            px
        };
        Self(px)
    }

    /// The width in logical pixels.
    pub const fn px(self) -> u16 {
        self.0
    }
}

impl Default for SidebarWidth {
    fn default() -> Self {
        Self::clamped(Self::DEFAULT)
    }
}

/// The current location and what may be done there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    /// The display model.
    pub path: LocationPath,
    /// Whether the location may be written to.
    pub writability: Writability,
}

/// Whether a location may be modified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Writability {
    /// Not known yet.
    Unknown,
    /// Writable.
    Writable,
    /// Read-only.
    ReadOnly,
}

/// A location as the frame shows it: a root label and display segments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocationPath {
    /// The host path style.
    pub style: PathStyle,
    /// The root label.
    pub root: String,
    /// The display segments below the root.
    pub segments: Vec<String>,
}

/// The host path style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PathStyle {
    /// Unix-style paths.
    Unix,
    /// Windows-style paths.
    Windows,
}

impl LocationPath {
    /// Builds a display path from an engine path.
    pub fn from_vfs(path: &VfsPath, style: PathStyle) -> Self {
        let mut current = path.clone();
        let mut segments = Vec::new();

        while let Some(parent) = current.parent() {
            if let Some(name) = current.display_name() {
                segments.push(name);
            }
            current = parent;
        }

        segments.reverse();
        Self {
            style,
            root: Self::root_label(&current.display()),
            segments,
        }
    }

    /// Applies the root-label rule to a root's display string.
    pub fn root_label(top_display: &str) -> String {
        let text = if let Some(rest) = top_display.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{rest}")
        } else if let Some(rest) = top_display.strip_prefix(r"\\?\") {
            rest.to_owned()
        } else {
            top_display.to_owned()
        };

        if text == "/" {
            return text;
        }
        if text.len() >= 2 && text.as_bytes()[1] == b':' {
            return text[..2].to_owned();
        }

        text.trim_end_matches(['\\', '/']).to_owned()
    }

    /// The host's path style.
    pub fn host_style() -> PathStyle {
        if cfg!(windows) {
            PathStyle::Windows
        } else {
            PathStyle::Unix
        }
    }

    /// The full path for the path editor.
    pub fn display_string(&self) -> String {
        let separator = if self.style == PathStyle::Windows {
            '\\'
        } else {
            '/'
        };

        if self.segments.is_empty() {
            return if self.style == PathStyle::Windows {
                format!("{}{separator}", self.root)
            } else {
                self.root.clone()
            };
        }

        let suffix = self.segments.join(&separator.to_string());
        if self.root.ends_with(separator) {
            format!("{}{suffix}", self.root)
        } else {
            format!("{}{separator}{suffix}", self.root)
        }
    }

    /// Whether this location starts with `prefix`.
    pub fn starts_with(&self, prefix: &LocationPath) -> bool {
        if self.style != prefix.style || self.segments.len() < prefix.segments.len() {
            return false;
        }
        if !text_eq(&self.root, &prefix.root, self.style) {
            return false;
        }

        self.segments
            .iter()
            .zip(&prefix.segments)
            .all(|(left, right)| text_eq(left, right, self.style))
    }

    /// The number of segments below the root.
    pub fn depth(&self) -> usize {
        self.segments.len()
    }
}

fn text_eq(left: &str, right: &str, style: PathStyle) -> bool {
    if style == PathStyle::Unix {
        left == right
    } else {
        left.chars()
            .flat_map(char::to_lowercase)
            .eq(right.chars().flat_map(char::to_lowercase))
    }
}

/// Navigable history, capped at 256 entries per stack.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct History {
    back: Vec<LocationPath>,
    forward: Vec<LocationPath>,
}

const HISTORY_LIMIT: usize = 256;

impl History {
    /// Whether a back entry exists.
    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    /// Whether a forward entry exists.
    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Records a new location; `from` becomes the back entry and forward is cleared.
    pub fn visit(&mut self, from: LocationPath) {
        push_capped(&mut self.back, from);
        self.forward.clear();
    }

    /// Pops a back entry, pushing `current` onto the forward stack.
    pub fn back(&mut self, current: LocationPath) -> Option<LocationPath> {
        let target = self.back.pop()?;
        push_capped(&mut self.forward, current);
        Some(target)
    }

    /// Pops a forward entry, pushing `current` onto the back stack.
    pub fn forward(&mut self, current: LocationPath) -> Option<LocationPath> {
        let target = self.forward.pop()?;
        push_capped(&mut self.back, current);
        Some(target)
    }
}

fn push_capped(stack: &mut Vec<LocationPath>, location: LocationPath) {
    if stack.len() == HISTORY_LIMIT {
        stack.remove(0);
    }
    stack.push(location);
}

/// A listing count after the hidden and filter rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ListingSummary {
    /// The number of visible entries.
    pub item_count: u64,
    /// Entries in the location before the hidden rule and the filter.
    pub total: u64,
    /// Entries left out because they are hidden and hidden files are off.
    pub hidden: u64,
}

/// The total size of the files inside the selected folders, measured in the
/// background.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderSize {
    /// Still walking; the bytes counted so far.
    Measuring(u64),
    /// Every folder was walked.
    Done(u64),
    /// The walk stopped early (too many entries, or folders it could not
    /// read), so the real size is at least this.
    AtLeast(u64),
}

/// A summary of the current selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SelectionSummary {
    /// The number of selected entries.
    pub count: u64,
    /// The number of selected files.
    pub files: u64,
    /// The number of selected folders.
    pub folders: u64,
    /// The total size of selected files.
    pub file_bytes: u64,
}

impl SelectionSummary {
    /// Summarises `(kind, size)` pairs.
    pub fn from_entries(entries: impl IntoIterator<Item = (EntryKind, Option<u64>)>) -> Self {
        let mut summary = Self::default();

        for (kind, size) in entries {
            summary.count += 1;
            match kind {
                EntryKind::File => {
                    summary.files += 1;
                    summary.file_bytes += size.unwrap_or(0);
                }
                EntryKind::Directory => summary.folders += 1,
                EntryKind::Symlink | EntryKind::Other => {}
                _ => {}
            }
        }

        summary
    }
}

/// One offered view in the view switcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewChoice {
    /// The view's stable id.
    pub id: ViewChoiceId,
    /// The plugin that owns the view.
    pub plugin: String,
    /// The owning plugin's display name.
    pub plugin_name: String,
    /// The owning plugin's description, when it declares one.
    pub plugin_description: Option<String>,
    /// The view's title.
    pub title: String,
    /// The view's icon, a host icon or the plugin's own SVG.
    pub icon: view_model::icon::ViewIcon,
    /// Whether this is the active view.
    pub active: bool,
    /// Whether the view belongs to a plugin project's Draft_Plugin, so the
    /// switcher shows `Draft` after the title (Requirement 17.3).
    pub draft: bool,
}

/// An opaque plugin id as text.
///
/// The frame and the view area exchange plugin ids without depending on
/// `plugin-host`: the application converts its own id into this newtype and
/// back.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PluginRef(String);

impl PluginRef {
    /// Wraps an opaque plugin id.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// The id as a string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A view's stable id.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ViewChoiceId(String);

impl ViewChoiceId {
    /// Wraps an opaque view id.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// The id as a string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The path editor's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathEdit {
    /// The text being edited.
    pub text: String,
    /// The rejection message, when the last submission failed.
    pub error: Option<String>,
}

/// The watch state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum WatchState {
    /// Watching is not available here.
    #[default]
    Inactive,
    /// Changes are live.
    Live,
    /// Changes are not shown until a refresh.
    NotLive {
        /// Why changes are not shown.
        reason: String,
    },
}

/// The clipboard state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ClipboardState {
    /// Nothing is held.
    #[default]
    Empty,
    /// Entries are held.
    Holds {
        /// How many entries are held.
        count: u64,
        /// Whether they are copied or cut.
        mode: ClipboardMode,
    },
}

/// The clipboard mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardMode {
    /// Copy.
    Copy,
    /// Cut.
    Cut,
}

/// A running file operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationStatus {
    /// The operation's verb.
    pub kind: OperationLabel,
    /// Total items.
    pub items_total: u64,
    /// Completed items.
    pub items_done: u64,
    /// Total bytes.
    pub bytes_total: u64,
    /// Completed bytes.
    pub bytes_done: u64,
}

/// The operation's verb.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationLabel {
    /// Copying.
    Copy,
    /// Moving.
    Move,
    /// Moving to the trash.
    Trash,
    /// Deleting permanently.
    DeletePermanently,
}

/// A scrape in progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrapeStatus {
    /// The view's title.
    pub view_title: String,
    /// Entries scraped.
    pub done: u64,
    /// Entries to scrape.
    pub total: u64,
}

/// The focused frame region.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusRegion {
    /// The sidebar.
    #[default]
    Sidebar,
    /// The path bar.
    PathBar,
    /// The view area.
    ViewArea,
}

/// One page of the Settings window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsSection {
    /// Theme, text size and density.
    #[default]
    Appearance,
    /// Hidden files.
    Files,
    /// The keyboard shortcuts.
    Shortcuts,
    /// What Morph is.
    About,
}

impl SettingsSection {
    /// Every section, in the order the window lists them.
    pub const ALL: [Self; 4] = [Self::Appearance, Self::Files, Self::Shortcuts, Self::About];

    /// The section's name.
    pub fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Files => "Files",
            Self::Shortcuts => "Keyboard shortcuts",
            Self::About => "About",
        }
    }
}

/// The Settings window: a floating card the user can drag by its title bar.
///
/// Positions are whole window pixels so the frame state stays `Eq`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SettingsWindow {
    /// The page shown.
    pub section: SettingsSection,
    /// The card's top-left corner once it has been moved; centred until then.
    pub origin: Option<(i32, i32)>,
    /// While dragging: the pointer's offset from the card's corner.
    pub grab: Option<(i32, i32)>,
    /// The pointer's last position, so a drag knows where it was grabbed.
    pub pointer: (i32, i32),
    /// Whether the Code editor menu is open.
    pub editor_menu: bool,
}

/// A right-click menu: where it opened and what it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextMenu {
    /// The pointer position in window coordinates.
    pub x: u16,
    /// The pointer position in window coordinates.
    pub y: u16,
    /// Whether it opened on an entry (open, cut, copy, rename, delete) or on
    /// empty space (new, paste, refresh, view options).
    pub on_entry: bool,
    /// Whether the "New" submenu is showing.
    pub new_open: bool,
    /// A hover asked to open or close the submenu; it happens once the
    /// pointer has rested long enough (see `SubmenuChange`).
    pub pending: Option<SubmenuChange>,
}

/// A submenu change waiting out its hover delay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubmenuChange {
    /// Whether the submenu should open.
    pub open: bool,
    /// The first tick after the hover. The reducer reads no clock, so the
    /// wait starts there; the timer ticks every 30 ms, so that is close.
    pub since: Option<std::time::Instant>,
}

impl SubmenuChange {
    /// How long the pointer must rest on "New" before the submenu opens, so
    /// passing over it does not flash the submenu.
    pub const OPEN_DELAY: std::time::Duration = std::time::Duration::from_millis(150);
    /// How long the pointer may rest elsewhere before the submenu closes, so
    /// a diagonal move from "New" into the submenu can cross another row.
    pub const CLOSE_DELAY: std::time::Duration = std::time::Duration::from_millis(350);
}

/// A kind of empty file the "New" menu can create.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewFileKind {
    /// A file with no extension.
    Blank,
    /// A `.txt` text document.
    Text,
    /// A `.md` Markdown document.
    Markdown,
}

impl NewFileKind {
    /// Every kind, in menu order.
    pub const ALL: [Self; 3] = [Self::Blank, Self::Text, Self::Markdown];

    /// The menu label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Blank => "File",
            Self::Text => "Text document",
            Self::Markdown => "Markdown document",
        }
    }

    /// The name the dialog suggests, before any numbering.
    pub fn stem(self) -> &'static str {
        match self {
            Self::Blank => "New file",
            Self::Text => "New text document",
            Self::Markdown => "New document",
        }
    }

    /// The extension, with its dot, or empty.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Blank => "",
            Self::Text => ".txt",
            Self::Markdown => ".md",
        }
    }
}

/// One right-click menu command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextItem {
    /// Open the selection.
    Open,
    /// Open the selected folder in a new tab.
    OpenInNewTab,
    /// Cut the selection.
    Cut,
    /// Copy the selection.
    Copy,
    /// Paste the clipboard here.
    Paste,
    /// Rename the selected entry.
    Rename,
    /// Move the selection to the trash.
    Delete,
    /// Show or hide the "New" submenu.
    New,
    /// Create a folder here.
    NewFolder,
    /// Create an empty file of this kind here.
    NewFile(NewFileKind),
    /// Re-read the folder.
    Refresh,
    /// Show or hide hidden files.
    ToggleHidden,
    /// Select every entry.
    SelectAll,
}

/// The open popover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Popover {
    /// The view switcher.
    ViewSwitcher,
    /// Display settings.
    Settings,
}

/// One sidebar place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The place kind.
    pub kind: PlaceKind,
    /// The place path.
    pub path: LocationPath,
    /// The primary label.
    pub primary: String,
    /// An optional secondary label.
    pub secondary: Option<String>,
}

/// The kind of a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlaceKind {
    /// The home folder.
    Home,
    /// The filesystem root.
    Filesystem,
    /// A drive.
    Drive,
    /// Removable media.
    Removable,
    /// A network share.
    Network,
    /// A well-known user folder from the platform's XDG or Known Folder set.
    QuickAccess(QuickAccess),
    /// The Trash on Linux or the Recycle Bin on Windows.
    Trash,
}

/// A well-known user folder shown under Places.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QuickAccess {
    /// The desktop folder.
    Desktop,
    /// The documents folder.
    Documents,
    /// The downloads folder.
    Downloads,
    /// The music folder.
    Music,
    /// The pictures folder.
    Pictures,
    /// The videos folder.
    Videos,
    /// The public folder.
    Public,
    /// The templates folder.
    Templates,
}

impl PlaceKind {
    /// Maps an engine root kind; unknown kinds become drives.
    pub fn from_root_kind(kind: RootKind) -> Self {
        match kind {
            RootKind::Home => Self::Home,
            RootKind::Filesystem => Self::Filesystem,
            RootKind::Drive => Self::Drive,
            RootKind::Removable => Self::Removable,
            RootKind::Network => Self::Network,
            _ => Self::Drive,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn location(name: &str) -> LocationPath {
        LocationPath {
            style: PathStyle::Unix,
            root: "/".to_owned(),
            segments: vec![name.to_owned()],
        }
    }

    #[test]
    fn root_labels_match_the_contract() {
        assert_eq!(LocationPath::root_label("/"), "/");
        assert_eq!(LocationPath::root_label("C:\\"), "C:");
        assert_eq!(LocationPath::root_label("\\\\?\\C:\\"), "C:");
        assert_eq!(
            LocationPath::root_label("\\\\server\\share\\"),
            "\\\\server\\share"
        );
        assert_eq!(
            LocationPath::root_label("\\\\?\\UNC\\server\\share"),
            "\\\\server\\share"
        );
    }

    #[test]
    fn display_strings_include_the_root_separator() {
        let root = LocationPath {
            style: PathStyle::Windows,
            root: "C:".to_owned(),
            segments: Vec::new(),
        };
        assert_eq!(root.display_string(), "C:\\");

        let unix_root = LocationPath {
            style: PathStyle::Unix,
            root: "/".to_owned(),
            segments: Vec::new(),
        };
        assert_eq!(unix_root.display_string(), "/");

        let nested = LocationPath {
            style: PathStyle::Unix,
            root: "/".to_owned(),
            segments: vec!["home".to_owned(), "ana".to_owned()],
        };
        assert_eq!(nested.display_string(), "/home/ana");
    }

    #[test]
    fn starts_with_is_style_aware() {
        let home = LocationPath {
            style: PathStyle::Unix,
            root: "/".to_owned(),
            segments: vec!["home".to_owned(), "ana".to_owned()],
        };
        let nested = LocationPath {
            style: PathStyle::Unix,
            root: "/".to_owned(),
            segments: vec!["home".to_owned(), "ana".to_owned(), "docs".to_owned()],
        };
        assert!(nested.starts_with(&home));
        assert!(!home.starts_with(&nested));

        let windows_home = LocationPath {
            style: PathStyle::Windows,
            root: "C:".to_owned(),
            segments: vec!["Users".to_owned(), "Ana".to_owned()],
        };
        let windows_nested = LocationPath {
            style: PathStyle::Windows,
            root: "c:".to_owned(),
            segments: vec!["users".to_owned(), "ana".to_owned(), "docs".to_owned()],
        };
        assert!(windows_nested.starts_with(&windows_home));
    }

    #[test]
    fn history_walks_back_and_forward() {
        let a = location("a");
        let b = location("b");
        let c = location("c");
        let mut history = History::default();

        assert!(!history.can_go_back());
        history.visit(a.clone());
        assert!(history.can_go_back());

        assert_eq!(history.back(b.clone()), Some(a));
        assert!(history.can_go_forward());
        assert_eq!(history.forward(c), Some(b));
        assert!(history.can_go_back());
    }

    #[test]
    fn selection_summary_counts_files_and_folders() {
        let summary = SelectionSummary::from_entries([
            (EntryKind::File, Some(100)),
            (EntryKind::File, None),
            (EntryKind::Directory, Some(999)),
            (EntryKind::Symlink, Some(7)),
            (EntryKind::Other, None),
        ]);

        assert_eq!(summary.count, 5);
        assert_eq!(summary.files, 2);
        assert_eq!(summary.folders, 1);
        assert_eq!(summary.file_bytes, 100);
    }

    #[test]
    fn place_labels_and_secondaries() {
        let drive = Place::from_parts(
            PlaceKind::Drive,
            LocationPath {
                style: PathStyle::Windows,
                root: "C:".to_owned(),
                segments: Vec::new(),
            },
            "Data",
        );
        assert_eq!(drive.primary, "Data");
        assert_eq!(drive.secondary.as_deref(), Some("C:"));

        let plain = Place::from_parts(
            PlaceKind::Drive,
            LocationPath {
                style: PathStyle::Windows,
                root: "E:".to_owned(),
                segments: Vec::new(),
            },
            "E:\\",
        );
        assert_eq!(plain.primary, "Local Disk");
        assert_eq!(plain.secondary.as_deref(), Some("E:"));
    }

    #[cfg(unix)]
    #[test]
    fn from_vfs_builds_a_unix_location() {
        let path = VfsPath::new(engine_core::dto::ProviderId::new("local"), "/home/ana/docs")
            .expect("absolute path");
        let location = LocationPath::from_vfs(&path, PathStyle::Unix);

        assert_eq!(location.root, "/");
        assert_eq!(location.segments, ["home", "ana", "docs"]);
        assert_eq!(location.display_string(), "/home/ana/docs");
    }

    #[cfg(windows)]
    #[test]
    fn from_vfs_builds_a_windows_location() {
        let path = VfsPath::new(
            engine_core::dto::ProviderId::new("local"),
            std::env::temp_dir(),
        )
        .expect("absolute path");
        let location = LocationPath::from_vfs(&path, PathStyle::Windows);

        assert!(location.root.ends_with(':'));
        assert!(location.display_string().contains('\\'));
    }
}
