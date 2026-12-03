//! The closed set of icon names a plugin or the frame may use.

/// Every icon a plugin or the frame may name (`view.md` §5.3 plus the frame's UI icons).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IconName {
    /// A folder.
    Folder,
    /// An open folder.
    FolderOpen,
    /// A file.
    File,
    /// A symbolic link.
    Link,
    /// An image file.
    Image,
    /// A video file.
    Video,
    /// An audio file.
    Audio,
    /// An archive.
    Archive,
    /// A source file.
    Code,
    /// A document.
    Document,
    /// A spreadsheet.
    Spreadsheet,
    /// A presentation.
    Presentation,
    /// A PDF.
    Pdf,
    /// A note.
    Note,
    /// A text file.
    Text,
    /// A drive.
    Drive,
    /// Removable media.
    Removable,
    /// A network location.
    Network,
    /// The home folder.
    Home,
    /// Go back.
    Back,
    /// Go forward.
    Forward,
    /// Go up.
    Up,
    /// Refresh.
    Refresh,
    /// Create a new folder.
    NewFolder,
    /// Cut.
    Cut,
    /// Copy.
    Copy,
    /// Paste.
    Paste,
    /// Rename.
    Rename,
    /// Move to the trash.
    Trash,
    /// Show hidden files.
    Eye,
    /// Hide hidden files.
    EyeOff,
    /// Settings.
    Settings,
    /// The assistant panel.
    Assistant,
    /// The view switcher.
    Views,
    /// A list of rows.
    Rows,
    /// A desktop monitor.
    Desktop,
    /// A download arrow.
    Download,
    /// A save/disk.
    Save,
    /// A plugin, as a puzzle piece.
    Plugin,
    /// Stop the running work.
    Stop,
    /// Search.
    Search,
    /// A starred item.
    Star,
    /// A tag.
    Tag,
    /// A calendar.
    Calendar,
    /// A downward chevron.
    ChevronDown,
    /// A rightward chevron.
    ChevronRight,
    /// A leftward chevron.
    ChevronLeft,
    /// An upward chevron.
    ChevronUp,
    /// Close.
    Close,
    /// More actions.
    More,
    /// A warning.
    Warning,
    /// A check mark.
    Check,
    /// A plus sign.
    Plus,
    /// A clock face with a counter-clockwise arrow.
    History,
    /// A speech bubble with a plus sign.
    NewChat,
}

impl IconName {
    /// Every icon name.
    pub const ALL: [Self; 55] = [
        Self::Folder,
        Self::FolderOpen,
        Self::File,
        Self::Link,
        Self::Image,
        Self::Video,
        Self::Audio,
        Self::Archive,
        Self::Code,
        Self::Document,
        Self::Spreadsheet,
        Self::Presentation,
        Self::Pdf,
        Self::Note,
        Self::Text,
        Self::Drive,
        Self::Removable,
        Self::Network,
        Self::Home,
        Self::Back,
        Self::Forward,
        Self::Up,
        Self::Refresh,
        Self::NewFolder,
        Self::Cut,
        Self::Copy,
        Self::Paste,
        Self::Rename,
        Self::Trash,
        Self::Eye,
        Self::EyeOff,
        Self::Settings,
        Self::Assistant,
        Self::Views,
        Self::Rows,
        Self::Desktop,
        Self::Download,
        Self::Save,
        Self::Plugin,
        Self::Stop,
        Self::Search,
        Self::Star,
        Self::Tag,
        Self::Calendar,
        Self::ChevronDown,
        Self::ChevronRight,
        Self::ChevronLeft,
        Self::ChevronUp,
        Self::Close,
        Self::More,
        Self::Warning,
        Self::Check,
        Self::Plus,
        Self::History,
        Self::NewChat,
    ];

    /// The icon's kebab-case Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Folder => "folder",
            Self::FolderOpen => "folder-open",
            Self::File => "file",
            Self::Link => "link",
            Self::Image => "image",
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Archive => "archive",
            Self::Code => "code",
            Self::Document => "document",
            Self::Spreadsheet => "spreadsheet",
            Self::Presentation => "presentation",
            Self::Pdf => "pdf",
            Self::Note => "note",
            Self::Text => "text",
            Self::Drive => "drive",
            Self::Removable => "removable",
            Self::Network => "network",
            Self::Home => "home",
            Self::Back => "back",
            Self::Forward => "forward",
            Self::Up => "up",
            Self::Refresh => "refresh",
            Self::NewFolder => "new-folder",
            Self::Cut => "cut",
            Self::Copy => "copy",
            Self::Paste => "paste",
            Self::Rename => "rename",
            Self::Trash => "trash",
            Self::Eye => "eye",
            Self::EyeOff => "eye-off",
            Self::Settings => "settings",
            Self::Assistant => "assistant",
            Self::Views => "views",
            Self::Rows => "rows",
            Self::Desktop => "desktop",
            Self::Download => "download",
            Self::Save => "save",
            Self::Plugin => "plugin",
            Self::Stop => "stop",
            Self::Search => "search",
            Self::Star => "star",
            Self::Tag => "tag",
            Self::Calendar => "calendar",
            Self::ChevronDown => "chevron-down",
            Self::ChevronRight => "chevron-right",
            Self::ChevronLeft => "chevron-left",
            Self::ChevronUp => "chevron-up",
            Self::Close => "close",
            Self::More => "more",
            Self::Warning => "warning",
            Self::Check => "check",
            Self::Plus => "plus",
            Self::History => "history",
            Self::NewChat => "new-chat",
        }
    }

    /// Parses an icon's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "folder" => Some(Self::Folder),
            "folder-open" => Some(Self::FolderOpen),
            "file" => Some(Self::File),
            "link" => Some(Self::Link),
            "image" => Some(Self::Image),
            "video" => Some(Self::Video),
            "audio" => Some(Self::Audio),
            "archive" => Some(Self::Archive),
            "code" => Some(Self::Code),
            "document" => Some(Self::Document),
            "spreadsheet" => Some(Self::Spreadsheet),
            "presentation" => Some(Self::Presentation),
            "pdf" => Some(Self::Pdf),
            "note" => Some(Self::Note),
            "text" => Some(Self::Text),
            "drive" => Some(Self::Drive),
            "removable" => Some(Self::Removable),
            "network" => Some(Self::Network),
            "home" => Some(Self::Home),
            "back" => Some(Self::Back),
            "forward" => Some(Self::Forward),
            "up" => Some(Self::Up),
            "refresh" => Some(Self::Refresh),
            "new-folder" => Some(Self::NewFolder),
            "cut" => Some(Self::Cut),
            "copy" => Some(Self::Copy),
            "paste" => Some(Self::Paste),
            "rename" => Some(Self::Rename),
            "trash" => Some(Self::Trash),
            "eye" => Some(Self::Eye),
            "eye-off" => Some(Self::EyeOff),
            "settings" => Some(Self::Settings),
            "assistant" => Some(Self::Assistant),
            "views" => Some(Self::Views),
            "rows" => Some(Self::Rows),
            "desktop" => Some(Self::Desktop),
            "download" => Some(Self::Download),
            "save" => Some(Self::Save),
            "plugin" => Some(Self::Plugin),
            "stop" => Some(Self::Stop),
            "search" => Some(Self::Search),
            "star" => Some(Self::Star),
            "tag" => Some(Self::Tag),
            "calendar" => Some(Self::Calendar),
            "chevron-down" => Some(Self::ChevronDown),
            "chevron-right" => Some(Self::ChevronRight),
            "chevron-left" => Some(Self::ChevronLeft),
            "chevron-up" => Some(Self::ChevronUp),
            "close" => Some(Self::Close),
            "more" => Some(Self::More),
            "warning" => Some(Self::Warning),
            "check" => Some(Self::Check),
            "plus" => Some(Self::Plus),
            "history" => Some(Self::History),
            "new-chat" => Some(Self::NewChat),
            _ => None,
        }
    }
}

/// The icon one view wears in the switcher and its toolbar button.
///
/// A plugin usually names a host icon, but it may also ship an SVG in its
/// `assets/` folder. The bytes travel with the view so the frame never has to
/// reach into the plugin's directory.
#[derive(Clone, Debug)]
pub enum ViewIcon {
    /// One of the closed host icons.
    Host(IconName),
    /// A plugin-relative SVG, already read and bounded by the host.
    Asset {
        /// The plugin-relative path, used in diagnostics.
        path: String,
        /// The SVG bytes.
        bytes: std::sync::Arc<[u8]>,
    },
}

impl Default for ViewIcon {
    fn default() -> Self {
        Self::Host(IconName::Views)
    }
}

/// Two asset icons are the same when they name the same plugin-relative path;
/// the bytes are loaded fresh with the plugin and need not be compared.
impl PartialEq for ViewIcon {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Host(left), Self::Host(right)) => left == right,
            (Self::Asset { path: left, .. }, Self::Asset { path: right, .. }) => left == right,
            _ => false,
        }
    }
}

impl Eq for ViewIcon {}

impl ViewIcon {
    /// Whether the host should tint this icon with a tone colour.
    ///
    /// Host icons are outlines drawn in the current colour, so they are always
    /// tinted. A plugin SVG keeps its own colours (a multi-colour file-type
    /// icon pack stays recognisable) unless it is written in `currentColor` or
    /// names no colour at all, which marks it as a monochrome outline.
    pub fn tinted(&self) -> bool {
        match self {
            Self::Host(_) => true,
            Self::Asset { bytes, .. } => svg_is_monochrome(bytes),
        }
    }
}

/// Whether SVG bytes use `currentColor` or name no explicit colour.
fn svg_is_monochrome(bytes: &[u8]) -> bool {
    let contains = |needle: &[u8]| bytes.windows(needle.len()).any(|window| window == needle);
    if contains(b"currentColor") {
        return true;
    }
    // An explicit colour shows as a hex value or an rgb() call in a fill,
    // stroke or style attribute. `url(#id)` references are not colours.
    !(contains(b"=\"#")
        || contains(b"='#")
        || contains(b":#")
        || contains(b": #")
        || contains(b"rgb("))
}

impl ViewIcon {
    /// The host icon, or the fallback when this is an asset.
    pub fn host(self) -> IconName {
        match self {
            Self::Host(icon) => icon,
            Self::Asset { .. } => IconName::Views,
        }
    }

    /// The name to write back into Lua: a host name or an asset path.
    pub fn source(&self) -> &str {
        match self {
            Self::Host(icon) => icon.as_str(),
            Self::Asset { path, .. } => path,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::BTreeSet;

    #[test]
    fn all_icon_names_are_present_and_unique() {
        assert_eq!(IconName::ALL.len(), 55);

        let names = IconName::ALL
            .into_iter()
            .map(IconName::as_str)
            .collect::<BTreeSet<_>>();
        assert_eq!(names.len(), IconName::ALL.len());

        for icon in IconName::ALL {
            assert_eq!(IconName::from_name(icon.as_str()), Some(icon));
        }
    }

    #[test]
    fn unknown_icon_names_are_rejected() {
        assert_eq!(IconName::from_name(""), None);
        assert_eq!(IconName::from_name("Folder"), None);
        assert_eq!(IconName::from_name("folder_open"), None);
    }

    // Feature: view-frame, Property 1: Named enums round-trip
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn icon_names_round_trip(icon in prop::sample::select(IconName::ALL.to_vec())) {
            prop_assert_eq!(IconName::from_name(icon.as_str()), Some(icon));
        }
    }
}
