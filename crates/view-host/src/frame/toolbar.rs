//! Toolbar controls, grouping, enablement and labels.

use view_model::icon::IconName;
use view_model::tokens::{FontScale, TextSize, text_px};

use crate::frame::breadcrumbs::{Crumb, CrumbKind, estimate_crumb_width};
use crate::frame::keymap::{FrameCommand, KEYMAP};
use crate::frame::metrics;
use crate::frame::state::{ClipboardState, FrameState, Popover, Writability};

/// One toolbar control, in display order within its group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ToolbarControl {
    /// Go back.
    Back,
    /// Go forward.
    Forward,
    /// Go up.
    Up,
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
    Delete,
    /// Open the view switcher.
    ViewSwitcher,
    /// Toggle hidden files.
    ShowHidden,
    /// Open display settings.
    Settings,
}

impl ToolbarControl {
    /// Every control, in display order.
    pub const ALL: [Self; 13] = [
        Self::Back,
        Self::Forward,
        Self::Up,
        Self::Refresh,
        Self::NewFolder,
        Self::Cut,
        Self::Copy,
        Self::Paste,
        Self::Rename,
        Self::Delete,
        Self::ViewSwitcher,
        Self::ShowHidden,
        Self::Settings,
    ];

    /// The controls the toolbar draws: navigation only. The rest are still
    /// commands with no toolbar button: Settings and the view switcher sit in
    /// the status bar, and hidden files, editing and clipboard commands are
    /// in the context menu and on their shortcuts.
    pub const SHOWN: [Self; 4] = [Self::Back, Self::Forward, Self::Up, Self::Refresh];
    /// The control's group.
    pub fn group(self) -> ToolbarGroup {
        match self {
            Self::Back | Self::Forward | Self::Up | Self::Refresh => ToolbarGroup::Navigation,
            Self::NewFolder => ToolbarGroup::Create,
            Self::Cut | Self::Copy | Self::Paste => ToolbarGroup::Clipboard,
            Self::Rename | Self::Delete => ToolbarGroup::Organise,
            Self::ViewSwitcher | Self::ShowHidden | Self::Settings => ToolbarGroup::View,
        }
    }

    /// The control's icon.
    pub fn icon(self) -> IconName {
        match self {
            Self::Back => IconName::Back,
            Self::Forward => IconName::Forward,
            Self::Up => IconName::Up,
            Self::Refresh => IconName::Refresh,
            Self::NewFolder => IconName::NewFolder,
            Self::Cut => IconName::Cut,
            Self::Copy => IconName::Copy,
            Self::Paste => IconName::Paste,
            Self::Rename => IconName::Rename,
            Self::Delete => IconName::Trash,
            Self::ViewSwitcher => IconName::Views,
            Self::ShowHidden => IconName::Eye,
            Self::Settings => IconName::Settings,
        }
    }

    /// The visible label; `None` for icon-only controls.
    pub fn label(self) -> Option<&'static str> {
        match self {
            Self::NewFolder => Some("New folder"),
            Self::Cut => Some("Cut"),
            Self::Copy => Some("Copy"),
            Self::Paste => Some("Paste"),
            Self::Rename => Some("Rename"),
            Self::Delete => Some("Delete"),
            Self::ViewSwitcher => Some("View"),
            Self::Back
            | Self::Forward
            | Self::Up
            | Self::Refresh
            | Self::ShowHidden
            | Self::Settings => None,
        }
    }
}

/// The assistant toggle's visible label.
pub const ASSISTANT_LABEL: &str = "Assistant";

/// The assistant toggle's tooltip, including its shortcut.
pub fn assistant_tooltip() -> String {
    format!(
        "{ASSISTANT_LABEL} ({})",
        crate::frame::keymap::ASSISTANT_TOGGLE_LABEL
    )
}

/// Whether the assistant toggle is drawn pressed.
pub fn assistant_active(state: &FrameState) -> bool {
    state.assistant.open
}

/// The visual groups of the toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ToolbarGroup {
    /// Back, Forward, Up and Refresh.
    Navigation,
    /// New folder.
    Create,
    /// Cut, Copy and Paste.
    Clipboard,
    /// Rename and Delete.
    Organise,
    /// View switcher, Show hidden and Settings.
    View,
}

/// Whether a control can act.
pub fn is_enabled(control: ToolbarControl, state: &FrameState) -> bool {
    match control {
        ToolbarControl::Back => state.pane.history.can_go_back(),
        ToolbarControl::Forward => state.pane.history.can_go_forward(),
        ToolbarControl::Up => state
            .pane
            .location
            .as_ref()
            .is_some_and(|location| location.path.depth() > 0),
        ToolbarControl::Refresh => state.pane.location.is_some(),
        ToolbarControl::NewFolder => state
            .pane
            .location
            .as_ref()
            .is_some_and(|location| location.writability != Writability::ReadOnly),
        ToolbarControl::Cut | ToolbarControl::Copy | ToolbarControl::Delete => {
            state.pane.selection.count >= 1
        }
        ToolbarControl::Paste => !matches!(state.clipboard, ClipboardState::Empty),
        ToolbarControl::Rename => state.pane.selection.count == 1,
        ToolbarControl::ViewSwitcher | ToolbarControl::ShowHidden | ToolbarControl::Settings => {
            true
        }
    }
}

/// Whether a control is drawn in its active/current state.
pub fn is_active(control: ToolbarControl, state: &FrameState) -> bool {
    match control {
        ToolbarControl::ViewSwitcher => state.popover == Some(Popover::ViewSwitcher),
        ToolbarControl::ShowHidden => state.settings.show_hidden,
        ToolbarControl::Settings => state.settings_window.is_some(),
        _ => false,
    }
}

/// The control's tooltip, including its shortcut when one exists.
pub fn tooltip(control: ToolbarControl) -> String {
    let name = match control {
        ToolbarControl::Back => "Back",
        ToolbarControl::Forward => "Forward",
        ToolbarControl::Up => "Up",
        ToolbarControl::Refresh => "Refresh",
        ToolbarControl::NewFolder => "New folder",
        ToolbarControl::Cut => "Cut",
        ToolbarControl::Copy => "Copy",
        ToolbarControl::Paste => "Paste",
        ToolbarControl::Rename => "Rename",
        ToolbarControl::Delete => "Delete",
        ToolbarControl::ViewSwitcher => "View switcher",
        ToolbarControl::ShowHidden => "Show hidden",
        ToolbarControl::Settings => "Settings",
    };

    match shortcut(control) {
        Some(shortcut) => format!("{name} ({shortcut})"),
        None => name.to_owned(),
    }
}

/// The keyboard shortcut label of a control, when it has one.
pub(crate) fn shortcut(control: ToolbarControl) -> Option<&'static str> {
    let command = match control {
        ToolbarControl::Back => FrameCommand::Back,
        ToolbarControl::Forward => FrameCommand::Forward,
        ToolbarControl::Up => FrameCommand::Up,
        ToolbarControl::Refresh => FrameCommand::Refresh,
        ToolbarControl::NewFolder => FrameCommand::NewFolder,
        ToolbarControl::Cut => FrameCommand::Cut,
        ToolbarControl::Copy => FrameCommand::Copy,
        ToolbarControl::Paste => FrameCommand::Paste,
        ToolbarControl::Rename => FrameCommand::Rename,
        ToolbarControl::Delete => FrameCommand::Trash,
        ToolbarControl::ShowHidden => FrameCommand::ToggleHidden,
        ToolbarControl::ViewSwitcher => FrameCommand::ViewSwitcher,
        ToolbarControl::Settings => return None,
    };

    KEYMAP
        .iter()
        .find(|binding| binding.command == command)
        .map(|binding| binding.label)
}

/// Whether labels fit in the available width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelMode {
    /// Show icons and labels.
    IconAndLabel,
    /// Drop every label, keeping icons and tooltips.
    IconOnly,
}

/// Room the breadcrumbs keep before the labels give way, so a long path is
/// not squeezed to a stub just to show "View" and "Assistant" as words.
pub const PATH_RESERVE: f32 = 520.0;

/// Picks the label mode for the available width: labels show when the
/// drawn controls, with labels, still leave the breadcrumbs `PATH_RESERVE`.
pub fn label_mode(available_width: f32, scale: FontScale) -> LabelMode {
    let text = text_px(TextSize::Md, scale);
    let labelled = |label: &str| {
        let crumb = Crumb {
            label: label.to_owned(),
            kind: CrumbKind::Root,
            depth: 0,
        };
        estimate_crumb_width(&crumb, text) + 8.0
    };
    let mut width: f32 = ToolbarControl::SHOWN
        .iter()
        .map(|control| match control.label() {
            Some(label) => labelled(label),
            None => f32::from(metrics::TOOLBAR_BUTTON) + 8.0,
        })
        .sum();
    // The Assistant control is appended after Settings, in the View group.
    width += labelled(ASSISTANT_LABEL);
    width += PATH_RESERVE;
    if width > available_width {
        LabelMode::IconOnly
    } else {
        LabelMode::IconAndLabel
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::state::{
        ClipboardMode, DisplaySettings, Location, LocationPath, PathStyle, SettingsWindow,
    };

    fn path(segments: &[&str]) -> LocationPath {
        LocationPath {
            style: PathStyle::Unix,
            root: "/".to_owned(),
            segments: segments
                .iter()
                .map(|segment| (*segment).to_owned())
                .collect(),
        }
    }

    #[test]
    fn controls_have_the_documented_groups_and_icons() {
        assert_eq!(ToolbarControl::ALL.len(), 13);

        assert_eq!(ToolbarControl::Back.group(), ToolbarGroup::Navigation);
        assert_eq!(ToolbarControl::NewFolder.group(), ToolbarGroup::Create);
        assert_eq!(ToolbarControl::Paste.group(), ToolbarGroup::Clipboard);
        assert_eq!(ToolbarControl::Delete.group(), ToolbarGroup::Organise);
        assert_eq!(ToolbarControl::Settings.group(), ToolbarGroup::View);
        assert_eq!(ToolbarControl::Delete.icon(), IconName::Trash);
        assert_eq!(ToolbarControl::ViewSwitcher.icon(), IconName::Views);
    }

    #[test]
    fn navigation_enablement_follows_history_and_location() {
        let mut state = FrameState::new(DisplaySettings::default());
        assert!(!is_enabled(ToolbarControl::Back, &state));
        assert!(!is_enabled(ToolbarControl::Forward, &state));
        assert!(!is_enabled(ToolbarControl::Up, &state));
        assert!(!is_enabled(ToolbarControl::Refresh, &state));
        assert!(!is_enabled(ToolbarControl::NewFolder, &state));

        state.pane.location = Some(Location {
            path: path(&[]),
            writability: Writability::Writable,
        });
        assert!(!is_enabled(ToolbarControl::Up, &state));
        assert!(is_enabled(ToolbarControl::Refresh, &state));
        assert!(is_enabled(ToolbarControl::NewFolder, &state));

        state.pane.location = Some(Location {
            path: path(&["home"]),
            writability: Writability::ReadOnly,
        });
        assert!(is_enabled(ToolbarControl::Up, &state));
        assert!(!is_enabled(ToolbarControl::NewFolder, &state));

        state.pane.history.visit(path(&["old"]));
        assert!(is_enabled(ToolbarControl::Back, &state));
    }

    #[test]
    fn selection_clipboard_and_active_states() {
        let mut state = FrameState::new(DisplaySettings::default());

        assert!(!is_enabled(ToolbarControl::Cut, &state));
        assert!(!is_enabled(ToolbarControl::Copy, &state));
        assert!(!is_enabled(ToolbarControl::Delete, &state));
        assert!(!is_enabled(ToolbarControl::Rename, &state));
        assert!(!is_enabled(ToolbarControl::Paste, &state));

        state.pane.selection.count = 1;
        assert!(is_enabled(ToolbarControl::Cut, &state));
        assert!(is_enabled(ToolbarControl::Copy, &state));
        assert!(is_enabled(ToolbarControl::Delete, &state));
        assert!(is_enabled(ToolbarControl::Rename, &state));

        state.pane.selection.count = 2;
        assert!(!is_enabled(ToolbarControl::Rename, &state));

        state.clipboard = ClipboardState::Holds {
            count: 1,
            mode: ClipboardMode::Copy,
        };
        assert!(is_enabled(ToolbarControl::Paste, &state));

        assert!(is_enabled(ToolbarControl::ViewSwitcher, &state));
        assert!(is_enabled(ToolbarControl::ShowHidden, &state));
        assert!(is_enabled(ToolbarControl::Settings, &state));

        assert!(!is_active(ToolbarControl::Settings, &state));
        // Settings now opens as a floating card; the button reads as pressed
        // while that card is up.
        state.settings_window = Some(SettingsWindow::default());
        assert!(is_active(ToolbarControl::Settings, &state));
        state.settings_window = None;
        state.popover = Some(Popover::ViewSwitcher);
        assert!(is_active(ToolbarControl::ViewSwitcher, &state));
        state.settings.show_hidden = true;
        assert!(is_active(ToolbarControl::ShowHidden, &state));
    }

    #[test]
    fn tooltips_include_shortcuts() {
        assert_eq!(tooltip(ToolbarControl::Back), "Back (Alt+Left)");
        assert_eq!(tooltip(ToolbarControl::Up), "Up (Alt+Up)");
        assert_eq!(tooltip(ToolbarControl::ShowHidden), "Show hidden (Ctrl+H)");
        assert_eq!(
            tooltip(ToolbarControl::NewFolder),
            "New folder (Ctrl+Shift+N)"
        );
        assert_eq!(tooltip(ToolbarControl::Settings), "Settings");
        assert_eq!(
            tooltip(ToolbarControl::ViewSwitcher),
            "View switcher (Ctrl+Shift+V)"
        );
    }

    #[test]
    fn the_toolbar_draws_navigation_icons_only() {
        // Creating, clipboard and organising commands moved to the context
        // menu and their shortcuts; the view switcher and Settings live in the
        // status bar. What is left is navigation, drawn without labels.
        assert_eq!(
            ToolbarControl::SHOWN,
            [
                ToolbarControl::Back,
                ToolbarControl::Forward,
                ToolbarControl::Up,
                ToolbarControl::Refresh
            ]
        );
        for control in ToolbarControl::SHOWN {
            assert_eq!(control.label(), None, "{control:?} must be icon-only");
        }
    }
}
