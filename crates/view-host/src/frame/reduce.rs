//! The pure frame reducer and Esc cascade.

use crate::frame::dialog::{self, Dialog, DialogMessage};
use crate::frame::keymap::{self, FrameCommand, InTextField};
use crate::frame::message::{
    Effect, FieldSlot, FrameMessage, HostRequest, HostUpdate, NavKind, NavTarget,
    NotificationMessage,
};
use crate::frame::metrics;
use crate::frame::settings::sidebar_width_for_cursor;
use crate::frame::state::{
    FocusRegion, FrameState, PathEdit, Popover, SelectionSummary, StatusNote,
};
use crate::frame::toolbar::{self, ToolbarControl};

/// The first matching action of the Esc cascade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscapeAction {
    /// Close the open dialog.
    CloseDialog,
    /// Close an open popover.
    ClosePopover,
    /// Close the Settings window.
    CloseSettings,
    /// Close the diagnostics drawer.
    CloseDiagnostics,
    /// Leave the path editor and restore the breadcrumbs.
    CancelPathEdit,
    /// Clear the filter.
    ClearFilter,
    /// Ask the host to clear the selection.
    ClearSelection,
    /// Nothing to do.
    Nothing,
}

/// The Esc cascade, first match wins.
pub fn resolve_escape(state: &FrameState) -> EscapeAction {
    if state.dialog.is_some() {
        EscapeAction::CloseDialog
    } else if state.popover.is_some() || state.context_menu.is_some() {
        EscapeAction::ClosePopover
    } else if state.settings_window.is_some() {
        EscapeAction::CloseSettings
    } else if state.diagnostics.open {
        EscapeAction::CloseDiagnostics
    } else if state.pane.path_edit.is_some() {
        EscapeAction::CancelPathEdit
    } else if !state.pane.filter.is_empty() || state.pane.search.is_some() {
        EscapeAction::ClearFilter
    } else if state.pane.selection.count > 0 {
        EscapeAction::ClearSelection
    } else {
        EscapeAction::Nothing
    }
}

/// Applies one message. Total: never panics for any state and message.
pub fn reduce(state: &mut FrameState, message: FrameMessage) -> Vec<Effect> {
    match message {
        FrameMessage::Toolbar(control) => reduce_toolbar(state, control),
        FrameMessage::CrumbPressed { depth } => {
            state.focus = FocusRegion::PathBar;
            vec![Effect::Request(HostRequest::Navigate(NavTarget::Crumb {
                depth,
            }))]
        }
        FrameMessage::PathBarBlankPressed => {
            state.focus = FocusRegion::PathBar;
            // Pressing beside the editor while it is open must not discard the
            // text being typed by re-entering edit mode.
            if state.pane.path_edit.is_some() || state.pane.search.is_some() {
                Vec::new()
            } else {
                enter_path_edit(state)
            }
        }
        FrameMessage::PathEditChanged(text) => {
            state.focus = FocusRegion::PathBar;
            let Some(edit) = state.pane.path_edit.as_mut() else {
                return Vec::new();
            };
            edit.text = text.clone();
            edit.error = None;
            // The bar is multi-purpose: typed words filter the listing, and a
            // typed address does not.
            bar_filter_effects(state, &text)
        }
        FrameMessage::PathEditSubmitted => {
            let Some(edit) = state.pane.path_edit.as_ref() else {
                return Vec::new();
            };
            let text = edit.text.clone();
            if !text.trim().is_empty() && !looks_like_path(&text) {
                // Words are not an address: keep them as the search query so the
                // active filter stays on screen instead of vanishing with the bar.
                state.pane.path_edit = None;
                state.pane.search = Some(text);
                return Vec::new();
            }
            // An empty or blank address is still submitted, so the bar can say
            // "Enter a path" and keep what was typed.
            vec![Effect::Request(HostRequest::Navigate(NavTarget::Typed(
                text,
            )))]
        }
        FrameMessage::FilterChanged(text) => {
            if state.pane.search.is_some() {
                return search_changed(state, text);
            }
            // A direct filter (the host or a test) without the search field.
            state.focus = FocusRegion::PathBar;
            state.pane.filter = text.clone();
            vec![Effect::Request(HostRequest::FilterChanged(text))]
        }
        FrameMessage::SearchSubmitted => search_submitted(state),
        FrameMessage::PlacePressed { index } => {
            state.focus = FocusRegion::Sidebar;
            vec![Effect::Request(HostRequest::Navigate(NavTarget::Place {
                index,
            }))]
        }
        // The application performs window actions; the frame keeps no state for them.
        FrameMessage::Window(_) => Vec::new(),
        FrameMessage::WindowMaximized(maximized) => {
            state.window_maximized = maximized;
            Vec::new()
        }
        // Iced has no blur event, so a press anywhere asks whether the editor
        // kept focus; the press has already moved focus by the time the
        // query runs.
        FrameMessage::PointerMoved { y } => {
            state.pointer_y = Some(y);
            Vec::new()
        }
        // A press anywhere ends the bar unless it landed on the bar itself.
        //
        // The frame cannot ask iced whether the field kept focus: a text input
        // stays focused until another widget takes focus, and a press on a
        // plain area takes focus from nobody. So the strip the bar occupies
        // decides it instead.
        FrameMessage::PointerPressed => {
            if bar_open(state) && !press_inside_bar(state) {
                close_bar(state)
            } else {
                Vec::new()
            }
        }
        // Losing focus puts the breadcrumbs back, whichever bar was showing:
        // the address editor, or the Ctrl+F search field even with text in it.
        // The filter goes too, because with the input gone nothing on screen
        // would explain a filtered listing.
        FrameMessage::PathEditorFocus(focused) => {
            if focused {
                Vec::new()
            } else {
                close_bar(state)
            }
        }
        FrameMessage::RegionPressed(region) => {
            state.focus = region;
            Vec::new()
        }
        FrameMessage::ViewChosen(view) => {
            state.popover = None;
            vec![Effect::Request(HostRequest::SwitchView(view))]
        }
        FrameMessage::ViewModalPluginChosen(plugin) => {
            state.view_modal_plugin = Some(plugin);
            Vec::new()
        }
        FrameMessage::SetTheme(theme) => {
            state.settings.theme = theme;
            Vec::new()
        }
        FrameMessage::SetFontScale(scale) => {
            state.settings.font_scale = scale;
            Vec::new()
        }
        FrameMessage::SetDensity(density) => {
            state.settings.density = density;
            Vec::new()
        }
        FrameMessage::SetFontFamily(family) => {
            state.settings.font_family = Box::leak(family.into_boxed_str());
            Vec::new()
        }
        FrameMessage::SetEditor(editor) => {
            state.settings.editor = Box::leak(editor.into_boxed_str());
            if let Some(window) = state.settings_window.as_mut() {
                window.editor_menu = false;
            }
            Vec::new()
        }
        FrameMessage::ToggleEditorMenu => {
            if let Some(window) = state.settings_window.as_mut() {
                window.editor_menu = !window.editor_menu;
            }
            Vec::new()
        }
        FrameMessage::CloseEditorMenu => {
            if let Some(window) = state.settings_window.as_mut() {
                window.editor_menu = false;
            }
            Vec::new()
        }
        FrameMessage::SystemModeChanged(mode) => {
            state.system_mode = mode;
            Vec::new()
        }
        FrameMessage::DividerPressed => {
            state.sidebar_dragging = true;
            Vec::new()
        }
        // Dragging the divider past the snap point collapses the sidebar to
        // its rail; dragging back out expands it. The stored width only
        // changes while expanded, so expanding restores the last width.
        FrameMessage::CursorMoved { x } => {
            if state.sidebar_dragging {
                state.sidebar_collapsed = x < sidebar_snap_point();
                if !state.sidebar_collapsed {
                    state.settings.sidebar_width =
                        sidebar_width_for_cursor(x, state.settings.sidebar_width);
                }
            }
            Vec::new()
        }
        FrameMessage::DragEnded => {
            state.sidebar_dragging = false;
            Vec::new()
        }
        FrameMessage::Key {
            chord,
            repeat,
            captured,
        } => reduce_key(state, chord, repeat, captured),
        FrameMessage::TextFocusResolved { chord, focused } => {
            if state.dialog.is_some() {
                return Vec::new();
            }
            keymap::resolve(chord, false, focused)
                .map_or_else(Vec::new, |command| apply_command(state, command))
        }
        FrameMessage::ClosePopover => {
            state.popover = None;
            state.context_menu = None;
            Vec::new()
        }
        FrameMessage::SettingsSection(section) => {
            if let Some(window) = state.settings_window.as_mut() {
                window.section = section;
                window.editor_menu = false;
            }
            Vec::new()
        }
        FrameMessage::SettingsClosed => {
            state.settings_window = None;
            Vec::new()
        }
        FrameMessage::SetReopenTabs(on) => {
            state.settings.reopen_tabs = on;
            Vec::new()
        }
        FrameMessage::SetSquareCorners(square) => {
            state.settings.square_corners = square;
            Vec::new()
        }
        // A press shows the tab at once and arms a drag; the tab only moves
        // once the pointer reaches another tab.
        FrameMessage::TabPressed(index) => {
            state.tab_drag = Some(index);
            if index != state.active_tab && index < state.tabs.len() {
                vec![Effect::Request(HostRequest::SwitchTab(index))]
            } else {
                Vec::new()
            }
        }
        // The application owns the order and sends it back as `Tabs`, so the
        // dragged tab is followed to the index it now has.
        FrameMessage::TabEntered(index) => match state.tab_drag {
            Some(from) if from != index && index < state.tabs.len() => {
                state.tab_drag = Some(index);
                vec![Effect::Request(HostRequest::MoveTab { from, to: index })]
            }
            _ => Vec::new(),
        },
        FrameMessage::TabDragEnded => {
            state.tab_drag = None;
            Vec::new()
        }
        FrameMessage::TabClosed(index) => {
            if state.tabs.len() > 1 && index < state.tabs.len() {
                vec![Effect::Request(HostRequest::CloseTab(index))]
            } else {
                Vec::new()
            }
        }
        FrameMessage::NewTab => vec![Effect::Request(HostRequest::NewTab)],
        FrameMessage::OpenEntryInNewTab(id) => vec![Effect::Request(HostRequest::OpenInNewTab {
            entry: Some(id),
            background: true,
        })],
        // A drag keeps the pointer's offset from the card's corner, so the
        // card moves with the pointer instead of jumping to it.
        FrameMessage::SettingsDragStarted { x, y } => {
            if let Some(window) = state.settings_window.as_mut() {
                window.origin = Some((x, y));
                window.grab = Some((window.pointer.0 - x, window.pointer.1 - y));
            }
            Vec::new()
        }
        FrameMessage::SettingsPointer { x, y } => {
            if let Some(window) = state.settings_window.as_mut() {
                window.pointer = (x, y);
                if let Some((dx, dy)) = window.grab {
                    window.origin = Some((x - dx, y - dy));
                }
            }
            Vec::new()
        }
        FrameMessage::SettingsDragEnded => {
            if let Some(window) = state.settings_window.as_mut() {
                window.grab = None;
            }
            Vec::new()
        }
        FrameMessage::OpenContextMenu(menu) => {
            state.popover = None;
            state.context_menu = Some(menu);
            Vec::new()
        }
        // "New" only opens its submenu; every other item runs and closes.
        // A click on "New" opens its submenu at once, without the delay.
        FrameMessage::ContextChosen(crate::frame::state::ContextItem::New) => {
            if let Some(menu) = state.context_menu.as_mut() {
                menu.new_open = true;
                menu.pending = None;
            }
            Vec::new()
        }
        FrameMessage::ContextChosen(item) => {
            state.context_menu = None;
            context_command(state, item)
        }
        // Hovering only schedules the change; `Tick` carries it out, and a
        // hover that returns to the current state cancels it.
        FrameMessage::ContextSubmenu(open) => {
            if let Some(menu) = state.context_menu.as_mut() {
                menu.pending = (open != menu.new_open)
                    .then_some(crate::frame::state::SubmenuChange { open, since: None });
            }
            Vec::new()
        }
        FrameMessage::ConsumePress => Vec::new(),
        FrameMessage::CancelOperation => {
            vec![Effect::Request(HostRequest::CancelOperation)]
        }
        FrameMessage::OpenDiagnostics => {
            state.diagnostics.open = true;
            vec![Effect::Request(HostRequest::OpenDiagnostics)]
        }
        FrameMessage::CloseDiagnostics => {
            state.diagnostics.open = false;
            Vec::new()
        }
        FrameMessage::ClearDiagnostics => {
            vec![Effect::Request(HostRequest::ClearDiagnostics)]
        }
        FrameMessage::RetryPlugin(plugin) => {
            vec![Effect::Request(HostRequest::RetryPlugin(plugin))]
        }
        FrameMessage::ClearFilter => clear_search(state),
        FrameMessage::Dialog(message) => reduce_dialog(state, message),
        FrameMessage::Notification(message) => {
            match message {
                NotificationMessage::Dismiss(id) => state.notifications.dismiss(id),
                NotificationMessage::ToggleDetails(id) => state.notifications.toggle(id),
                NotificationMessage::Act(id) => {
                    let request = state
                        .notifications
                        .action_of(id)
                        .map(|action| action.request.clone());
                    state.notifications.dismiss(id);
                    return request.map(Effect::Request).into_iter().collect();
                }
            }
            Vec::new()
        }
        FrameMessage::Tick(now) => {
            state.notifications.expire(now);
            if let Some(note) = &state.status_note
                && now.saturating_duration_since(note.raised_at) >= StatusNote::LIFETIME
            {
                state.status_note = None;
            }
            if state.assistant.chat.running {
                let chat = &mut state.assistant.chat;
                chat.anim = chat.anim.wrapping_add(1);
            }
            if let Some(menu) = state.context_menu.as_mut()
                && let Some(change) = menu.pending.as_mut()
            {
                use crate::frame::state::SubmenuChange;
                match change.since {
                    None => change.since = Some(now),
                    Some(since) => {
                        let delay = if change.open {
                            SubmenuChange::OPEN_DELAY
                        } else {
                            SubmenuChange::CLOSE_DELAY
                        };
                        if now.saturating_duration_since(since) >= delay {
                            menu.new_open = change.open;
                            menu.pending = None;
                        }
                    }
                }
            }
            Vec::new()
        }
        FrameMessage::Host(update) => apply_host_update(state, update),
        // The Shell intercepts assistant messages before this reducer; the arm
        // keeps the frame's message match total (Requirement 32.1).
        FrameMessage::Assistant(_) => Vec::new(),
    }
}

fn reduce_dialog(state: &mut FrameState, message: DialogMessage) -> Vec<Effect> {
    let Some(dialog) = state.dialog.as_mut() else {
        return Vec::new();
    };

    match message {
        DialogMessage::NameChanged(text) => {
            if let Some(name) = dialog.name_mut() {
                name.text = text;
                name.error = None;
            }
            Vec::new()
        }
        DialogMessage::Cancel => {
            state.dialog = None;
            Vec::new()
        }
        DialogMessage::Submit => {
            if !dialog::confirm_enabled(dialog) {
                return Vec::new();
            }

            let same_name = match &*dialog {
                Dialog::Rename(name) => name.original.as_deref() == Some(name.text.trim()),
                _ => false,
            };
            if same_name {
                state.dialog = None;
                return Vec::new();
            }

            let request = match dialog {
                Dialog::NewFolder(name) => {
                    name.pending = true;
                    HostRequest::CreateFolder {
                        name: name.text.trim().to_owned(),
                    }
                }
                Dialog::NewFile(name) => {
                    name.pending = true;
                    HostRequest::CreateFile {
                        name: name.text.trim().to_owned(),
                    }
                }
                Dialog::Rename(name) => {
                    name.pending = true;
                    HostRequest::SubmitRename {
                        name: name.text.trim().to_owned(),
                    }
                }
                Dialog::DeletePermanently(confirm) => {
                    confirm.pending = true;
                    HostRequest::ConfirmDeletePermanently
                }
                Dialog::NoTrash(confirm) => {
                    confirm.pending = true;
                    HostRequest::ConfirmDeleteWithoutTrash
                }
                Dialog::OpenUri(open) => {
                    open.pending = true;
                    HostRequest::ConfirmOpenUri
                }
                Dialog::OpenWith(open) => {
                    open.pending = true;
                    HostRequest::ConfirmOpenWith
                }
                Dialog::GrantPermission(grant) => {
                    grant.pending = true;
                    HostRequest::GrantPermission {
                        plugin: grant.plugin.clone(),
                        permission: grant.permission.clone(),
                    }
                }
            };

            vec![Effect::Request(request)]
        }
    }
}

fn open_dialog(state: &mut FrameState, request: dialog::DialogRequest) -> Vec<Effect> {
    let selection = match &request {
        dialog::DialogRequest::NewFolder { name } => {
            Some(dialog::grapheme_range(name, 0..name.len()))
        }
        // Like a rename: the name is selected, the extension is kept.
        dialog::DialogRequest::NewFile { name } => {
            let range = dialog::stem_range(name, false);
            Some(dialog::grapheme_range(name, range))
        }
        dialog::DialogRequest::Rename { name, is_folder } => {
            let range = dialog::stem_range(name, *is_folder);
            Some(dialog::grapheme_range(name, range))
        }
        dialog::DialogRequest::DeletePermanently { .. }
        | dialog::DialogRequest::NoTrash { .. }
        | dialog::DialogRequest::OpenUri { .. }
        | dialog::DialogRequest::OpenWith { .. }
        | dialog::DialogRequest::GrantPermission { .. } => None,
    };

    state.popover = None;
    state.dialog = Some(Dialog::from_request(request));

    let mut effects = vec![Effect::BlurFields];
    if let Some((start, end)) = selection {
        effects.push(Effect::FocusField(FieldSlot::DialogName));
        effects.push(Effect::SelectRangeInField {
            slot: FieldSlot::DialogName,
            start,
            end,
        });
    }

    effects
}

fn reduce_toolbar(state: &mut FrameState, control: ToolbarControl) -> Vec<Effect> {
    match control {
        ToolbarControl::Back => navigate(state, ToolbarControl::Back, NavTarget::Back),
        ToolbarControl::Forward => navigate(state, ToolbarControl::Forward, NavTarget::Forward),
        ToolbarControl::Up => navigate(state, ToolbarControl::Up, NavTarget::Up),
        ToolbarControl::Refresh => action(state, ToolbarControl::Refresh, HostRequest::Refresh),
        ToolbarControl::NewFolder => {
            action(state, ToolbarControl::NewFolder, HostRequest::NewFolder)
        }
        ToolbarControl::Cut => action(state, ToolbarControl::Cut, HostRequest::Cut),
        ToolbarControl::Copy => action(state, ToolbarControl::Copy, HostRequest::Copy),
        ToolbarControl::Paste => action(state, ToolbarControl::Paste, HostRequest::Paste),
        ToolbarControl::Rename => action(state, ToolbarControl::Rename, HostRequest::Rename),
        ToolbarControl::Delete => action(state, ToolbarControl::Delete, HostRequest::Trash),
        // Pressing the control of the open menu closes it, as a menu button does.
        ToolbarControl::ViewSwitcher => toggle_view_switcher(state),
        ToolbarControl::ShowHidden => toggle_hidden(state),
        // The Settings button opens or closes the Settings window.
        ToolbarControl::Settings => {
            state.popover = None;
            state.context_menu = None;
            state.settings_window = match state.settings_window {
                Some(_) => None,
                None => Some(crate::frame::state::SettingsWindow::default()),
            };
            Vec::new()
        }
    }
}

/// Opens or closes the view switcher and picks the plugin to start on.
fn toggle_view_switcher(state: &mut FrameState) -> Vec<Effect> {
    state.popover = toggle_popover(state.popover, Popover::ViewSwitcher);
    if state.popover == Some(Popover::ViewSwitcher) {
        state.view_modal_plugin = state
            .pane
            .views
            .iter()
            .find(|view| view.active)
            .or_else(|| state.pane.views.first())
            .map(|view| view.plugin.clone());
    }
    Vec::new()
}

fn toggle_popover(open: Option<Popover>, pressed: Popover) -> Option<Popover> {
    if open == Some(pressed) {
        None
    } else {
        Some(pressed)
    }
}

fn reduce_key(
    state: &mut FrameState,
    chord: keymap::KeyChord,
    repeat: bool,
    captured: bool,
) -> Vec<Effect> {
    if state.dialog.is_some() {
        return match chord.key {
            keymap::KeyName::Escape => {
                state.dialog = None;
                Vec::new()
            }
            keymap::KeyName::Enter if !captured => reduce_dialog(state, DialogMessage::Submit),
            _ => Vec::new(),
        };
    }

    let Some(binding) = keymap::lookup(chord) else {
        return Vec::new();
    };
    if repeat && !binding.repeats {
        return Vec::new();
    }
    if binding.in_text_field == InTextField::Fires {
        return apply_command(state, binding.command);
    }
    if captured {
        return Vec::new();
    }

    vec![Effect::QueryTextFocus {
        chord,
        path_editor: state.pane.path_edit.is_some(),
    }]
}

fn apply_command(state: &mut FrameState, command: FrameCommand) -> Vec<Effect> {
    match command {
        FrameCommand::Back => navigate(state, ToolbarControl::Back, NavTarget::Back),
        FrameCommand::Forward => navigate(state, ToolbarControl::Forward, NavTarget::Forward),
        FrameCommand::Up => navigate(state, ToolbarControl::Up, NavTarget::Up),
        FrameCommand::Refresh => action(state, ToolbarControl::Refresh, HostRequest::Refresh),
        FrameCommand::EditPath => enter_path_edit(state),
        FrameCommand::FocusFilter => enter_search(state),
        FrameCommand::ToggleHidden => toggle_hidden(state),
        FrameCommand::SelectAll => vec![Effect::Request(HostRequest::SelectAll)],
        FrameCommand::Copy => action(state, ToolbarControl::Copy, HostRequest::Copy),
        FrameCommand::Cut => action(state, ToolbarControl::Cut, HostRequest::Cut),
        FrameCommand::Paste => action(state, ToolbarControl::Paste, HostRequest::Paste),
        FrameCommand::Rename => action(state, ToolbarControl::Rename, HostRequest::Rename),
        FrameCommand::Trash => action(state, ToolbarControl::Delete, HostRequest::Trash),
        FrameCommand::DeletePermanently => {
            if state.pane.selection.count >= 1 {
                vec![Effect::Request(HostRequest::DeletePermanently)]
            } else {
                Vec::new()
            }
        }
        FrameCommand::NewFolder => action(state, ToolbarControl::NewFolder, HostRequest::NewFolder),
        FrameCommand::Escape => apply_escape(state),
        FrameCommand::FocusNext => {
            state.focus = next_region(state.focus);
            vec![Effect::BlurFields]
        }
        FrameCommand::FocusPrevious => {
            state.focus = previous_region(state.focus);
            vec![Effect::BlurFields]
        }
        FrameCommand::NewTab => vec![Effect::Request(HostRequest::NewTab)],
        FrameCommand::CloseTab => {
            if state.tabs.len() > 1 {
                vec![Effect::Request(HostRequest::CloseTab(state.active_tab))]
            } else {
                Vec::new()
            }
        }
        FrameCommand::ViewSwitcher => toggle_view_switcher(state),
        FrameCommand::NextTab | FrameCommand::PreviousTab => {
            let count = state.tabs.len();
            if count < 2 {
                return Vec::new();
            }
            let next = if command == FrameCommand::NextTab {
                (state.active_tab + 1) % count
            } else {
                (state.active_tab + count - 1) % count
            };
            vec![Effect::Request(HostRequest::SwitchTab(next))]
        }
    }
}

fn apply_escape(state: &mut FrameState) -> Vec<Effect> {
    match resolve_escape(state) {
        EscapeAction::CloseDialog => {
            state.dialog = None;
            Vec::new()
        }
        EscapeAction::ClosePopover => {
            state.popover = None;
            state.context_menu = None;
            Vec::new()
        }
        EscapeAction::CloseSettings => {
            state.settings_window = None;
            Vec::new()
        }
        EscapeAction::CloseDiagnostics => {
            state.diagnostics.open = false;
            Vec::new()
        }
        EscapeAction::CancelPathEdit => {
            state.pane.path_edit = None;
            // Typed words were filtering; Escape puts the listing back.
            clear_filter(state)
        }
        EscapeAction::ClearFilter => clear_search(state),
        EscapeAction::ClearSelection => {
            vec![Effect::Request(HostRequest::ClearSelection)]
        }
        EscapeAction::Nothing => Vec::new(),
    }
}

/// The divider position below which the sidebar collapses: halfway between
/// the rail and the narrowest expanded sidebar, so the snap goes to whichever
/// width the pointer is nearer.
pub fn sidebar_snap_point() -> f32 {
    (f32::from(crate::frame::metrics::SIDEBAR_COLLAPSED)
        + f32::from(crate::frame::metrics::SIDEBAR_MIN))
        / 2.0
}

/// Whether search text should be treated as an address rather than a filter.
///
/// File names do not contain separators, so any separator, a leading `~`, or
/// a drive prefix such as `C:` means the user is typing a location.
pub fn looks_like_path(text: &str) -> bool {
    let text = text.trim();
    let bytes = text.as_bytes();
    text.starts_with('~')
        || text.contains('/')
        || text.contains('\\')
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
}

/// Ctrl+F: an empty, focused search field in place of the breadcrumbs.
fn enter_search(state: &mut FrameState) -> Vec<Effect> {
    state.focus = FocusRegion::PathBar;
    state.pane.path_edit = None;
    state.pane.search = Some(String::new());
    let mut effects = vec![Effect::FocusField(FieldSlot::Filter)];
    if !state.pane.filter.is_empty() {
        state.pane.filter.clear();
        effects.push(Effect::Request(HostRequest::FilterChanged(String::new())));
    }
    effects
}

/// Leaves search mode and drops the filter.
fn clear_search(state: &mut FrameState) -> Vec<Effect> {
    state.pane.search = None;
    state.pane.filter.clear();
    vec![Effect::Request(HostRequest::FilterChanged(String::new()))]
}

/// New search text: a path waits for Enter, anything else filters live.
fn search_changed(state: &mut FrameState, text: String) -> Vec<Effect> {
    state.focus = FocusRegion::PathBar;
    state.pane.search = Some(text.clone());
    bar_filter_effects(state, &text)
}

/// Applies the name filter the address bar's text stands for, when it changed.
///
/// One input, two readings: words filter the listing and an address (see
/// [`looks_like_path`]) filters nothing, so editing a path does not blank the
/// listing while it is typed.
fn bar_filter_effects(state: &mut FrameState, text: &str) -> Vec<Effect> {
    let trimmed = text.trim();
    // Blank text is not a search for nothing: it is the colour of an empty bar.
    let filter = if trimmed.is_empty() || looks_like_path(trimmed) {
        String::new()
    } else {
        trimmed.to_owned()
    };
    if filter == state.pane.filter {
        return Vec::new();
    }
    state.pane.filter = filter.clone();
    vec![Effect::Request(HostRequest::FilterChanged(filter))]
}

/// Whether one of the bar's inputs is showing.
fn bar_open(state: &FrameState) -> bool {
    state.pane.path_edit.is_some() || state.pane.search.is_some()
}

/// Whether the pointer was last seen over the path bar's strip.
///
/// Without a position yet (a press before any movement) the bar is assumed to
/// be the target, so a first click in the field still places the caret.
fn press_inside_bar(state: &FrameState) -> bool {
    let top = metrics::TITLE_BAR_HEIGHT + metrics::TOOLBAR_HEIGHT;
    let bottom = top + metrics::PATH_BAR_HEIGHT;
    match state.pointer_y {
        None => true,
        Some(y) => (top..bottom).contains(&y),
    }
}

/// Puts the breadcrumbs back and drops the filter the bar was applying.
fn close_bar(state: &mut FrameState) -> Vec<Effect> {
    let editing = state.pane.path_edit.take().is_some();
    let searching = state.pane.search.take().is_some();
    if editing || searching {
        clear_filter(state)
    } else {
        Vec::new()
    }
}

/// Drops the filter, asking the host only when one was active.
fn clear_filter(state: &mut FrameState) -> Vec<Effect> {
    if state.pane.filter.is_empty() {
        return Vec::new();
    }
    state.pane.filter.clear();
    vec![Effect::Request(HostRequest::FilterChanged(String::new()))]
}

/// Enter in search mode: a path is handed to the address editor and opened,
/// so a rejected path shows its error there as a typed address would.
fn search_submitted(state: &mut FrameState) -> Vec<Effect> {
    let Some(text) = state.pane.search.clone() else {
        return Vec::new();
    };
    if !looks_like_path(&text) {
        return Vec::new();
    }
    state.pane.search = None;
    state.pane.path_edit = Some(PathEdit {
        text: text.clone(),
        error: None,
    });
    vec![
        Effect::FocusField(FieldSlot::PathEditor),
        Effect::Request(HostRequest::Navigate(NavTarget::Typed(text))),
    ]
}

fn enter_path_edit(state: &mut FrameState) -> Vec<Effect> {
    let Some(location) = state.pane.location.as_ref() else {
        return Vec::new();
    };

    let text = location.path.display_string();
    state.focus = FocusRegion::PathBar;
    state.pane.path_edit = Some(PathEdit { text, error: None });

    let mut effects = vec![
        Effect::FocusField(FieldSlot::PathEditor),
        Effect::SelectAllInField(FieldSlot::PathEditor),
    ];
    // The address replaces the search field, so a filter left behind would
    // be active with nothing on screen showing it.
    if state.pane.search.take().is_some() && !state.pane.filter.is_empty() {
        state.pane.filter.clear();
        effects.push(Effect::Request(HostRequest::FilterChanged(String::new())));
    }
    effects
}

fn toggle_hidden(state: &mut FrameState) -> Vec<Effect> {
    let show_hidden = !state.settings.show_hidden;
    state.settings.show_hidden = show_hidden;
    vec![Effect::Request(HostRequest::ShowHiddenChanged(show_hidden))]
}

fn navigate(state: &FrameState, control: ToolbarControl, target: NavTarget) -> Vec<Effect> {
    if toolbar::is_enabled(control, state) {
        vec![Effect::Request(HostRequest::Navigate(target))]
    } else {
        Vec::new()
    }
}

/// Runs one context-menu command through the same checks as its toolbar
/// button or shortcut, so the menu can never do what the toolbar refuses.
fn context_command(state: &mut FrameState, item: crate::frame::state::ContextItem) -> Vec<Effect> {
    use crate::frame::state::ContextItem;
    match item {
        ContextItem::Open => {
            if state.pane.selection.count >= 1 {
                vec![Effect::Request(HostRequest::OpenSelection)]
            } else {
                Vec::new()
            }
        }
        ContextItem::OpenInNewTab => {
            if state.pane.selection.count == 1 && state.pane.selection.folders == 1 {
                vec![Effect::Request(HostRequest::OpenInNewTab {
                    entry: None,
                    background: false,
                })]
            } else {
                Vec::new()
            }
        }
        ContextItem::Cut => action(state, ToolbarControl::Cut, HostRequest::Cut),
        ContextItem::Copy => action(state, ToolbarControl::Copy, HostRequest::Copy),
        ContextItem::Paste => action(state, ToolbarControl::Paste, HostRequest::Paste),
        ContextItem::Rename => action(state, ToolbarControl::Rename, HostRequest::Rename),
        ContextItem::Delete => action(state, ToolbarControl::Delete, HostRequest::Trash),
        ContextItem::New => Vec::new(),
        ContextItem::NewFolder => action(state, ToolbarControl::NewFolder, HostRequest::NewFolder),
        // A file needs the same writable folder a new folder does.
        ContextItem::NewFile(kind) => {
            action(state, ToolbarControl::NewFolder, HostRequest::NewFile(kind))
        }
        ContextItem::Refresh => action(state, ToolbarControl::Refresh, HostRequest::Refresh),
        ContextItem::ToggleHidden => toggle_hidden(state),
        ContextItem::SelectAll => vec![Effect::Request(HostRequest::SelectAll)],
    }
}

fn action(state: &FrameState, control: ToolbarControl, request: HostRequest) -> Vec<Effect> {
    if toolbar::is_enabled(control, state) {
        vec![Effect::Request(request)]
    } else {
        Vec::new()
    }
}

fn next_region(region: FocusRegion) -> FocusRegion {
    match region {
        FocusRegion::Sidebar => FocusRegion::PathBar,
        FocusRegion::PathBar => FocusRegion::ViewArea,
        FocusRegion::ViewArea => FocusRegion::Sidebar,
    }
}

fn previous_region(region: FocusRegion) -> FocusRegion {
    match region {
        FocusRegion::Sidebar => FocusRegion::ViewArea,
        FocusRegion::PathBar => FocusRegion::Sidebar,
        FocusRegion::ViewArea => FocusRegion::PathBar,
    }
}

fn apply_host_update(state: &mut FrameState, update: HostUpdate) -> Vec<Effect> {
    let mut effects = Vec::new();
    match update {
        HostUpdate::Navigated { location, how } => {
            if let Some(previous) = state.pane.location.as_ref().map(|old| old.path.clone()) {
                match how {
                    NavKind::New => state.pane.history.visit(previous),
                    NavKind::Back => {
                        state.pane.history.back(previous);
                    }
                    NavKind::Forward => {
                        state.pane.history.forward(previous);
                    }
                    // The application already put this tab's own history in
                    // place, so the switch records nothing.
                    NavKind::Switch => {}
                }
            }

            state.pane.location = Some(location);
            state.pane.filter.clear();
            state.pane.path_edit = None;
            state.pane.search = None;
            state.pane.selection = SelectionSummary::default();
            state.pane.folder_size = None;
        }
        HostUpdate::PathRejected { reason } => {
            if let Some(edit) = state.pane.path_edit.as_mut() {
                edit.error = Some(reason);
            }
        }
        HostUpdate::Places { places, home } => {
            state.places = places;
            state.home = home;
        }
        HostUpdate::Listing(listing) => state.pane.listing = listing,
        HostUpdate::Selection(selection) => state.pane.selection = selection,
        HostUpdate::FolderSize(size) => state.pane.folder_size = size,
        HostUpdate::Views(views) => state.pane.views = views,
        HostUpdate::Watch(watch) => state.pane.watch = watch,
        HostUpdate::Clipboard(clipboard) => state.clipboard = clipboard,
        HostUpdate::Operation { status, queued } => {
            state.operation = status;
            state.queued_operations = queued;
        }
        HostUpdate::Issues(issues) => state.plugin_issues = issues,
        HostUpdate::Scrape(scrape) => state.scrape = scrape,
        HostUpdate::OpenDialog(request) => {
            effects = open_dialog(state, request);
        }
        HostUpdate::DialogRejected(error) => {
            // Requirement 12.7 scopes the rejection to a pending dialog: a
            // late rejection after a cancel, or after a new dialog replaced
            // the old one, must not clear the new dialog's state.
            let style = crate::frame::state::LocationPath::host_style();
            let message = rejection_message(&error, style);
            if let Some(dialog) = state.dialog.as_mut()
                && dialog.pending()
            {
                dialog.set_pending(false);
                dialog.set_error(Some(message));
            }
        }
        HostUpdate::DialogClosed => state.dialog = None,
        HostUpdate::Notify(spec) => {
            state.notifications.push(spec);
        }
        HostUpdate::NotifyWithAction { spec, action } => {
            state.notifications.push_with(spec, Some(action));
        }
        HostUpdate::StatusNote { text, raised_at } => {
            state.status_note = Some(StatusNote { text, raised_at });
        }
        HostUpdate::Diagnostics(rows) => state.diagnostics.set_rows(rows),
        HostUpdate::Tabs { titles, active } => {
            state.active_tab = active.min(titles.len().saturating_sub(1));
            state.tabs = titles;
        }
    }

    effects
}

fn rejection_message(
    error: &engine_core::error::EngineError,
    style: crate::frame::state::PathStyle,
) -> String {
    match error {
        engine_core::error::EngineError::InvalidName { reason, .. } => {
            crate::wording::name_rule(*reason, style)
        }
        engine_core::error::EngineError::AlreadyExists { .. } => {
            "An item with this name already exists".to_owned()
        }
        other => crate::wording::short_reason(other, style),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::message::WindowAction;
    use crate::frame::state::{
        ClipboardState, DisplaySettings, ListingSummary, Location, LocationPath, PathStyle,
        SelectionSummary, SidebarWidth, ViewChoiceId, WatchState,
    };
    use proptest::prelude::*;
    use view_model::palette::{SystemMode, ThemeChoice};
    use view_model::tokens::{Density, FontScale};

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

    fn location(segments: &[&str]) -> Location {
        Location {
            path: path(segments),
            writability: crate::frame::state::Writability::Writable,
        }
    }

    #[test]
    fn window_actions_leave_the_frame_unchanged() {
        for action in [
            WindowAction::Drag,
            WindowAction::Minimize,
            WindowAction::ToggleMaximize,
            WindowAction::Close,
        ] {
            let mut state = state();
            let before = state.clone();
            assert!(reduce(&mut state, FrameMessage::Window(action)).is_empty());
            assert_eq!(state, before);
        }
    }

    #[test]
    fn a_press_outside_the_bar_puts_the_breadcrumbs_back() {
        let mut state = state();
        state.pane.path_edit = Some(PathEdit {
            text: "/tmp".to_owned(),
            error: None,
        });
        // Somewhere in the view area, far below the bar's strip.
        state.pointer_y = Some(400);

        assert!(reduce(&mut state, FrameMessage::PointerPressed).is_empty());
        assert!(state.pane.path_edit.is_none());
    }

    #[test]
    fn a_press_on_the_bar_keeps_it_open() {
        let mut state = state();
        state.pane.path_edit = Some(PathEdit {
            text: "/tmp".to_owned(),
            error: None,
        });
        let middle =
            metrics::TITLE_BAR_HEIGHT + metrics::TOOLBAR_HEIGHT + metrics::PATH_BAR_HEIGHT / 2;
        state.pointer_y = Some(middle);

        assert!(reduce(&mut state, FrameMessage::PointerPressed).is_empty());
        assert!(
            state.pane.path_edit.is_some(),
            "a click in the field edits it"
        );
    }

    #[test]
    fn the_pointer_position_is_remembered() {
        let mut state = state();
        assert!(reduce(&mut state, FrameMessage::PointerMoved { y: 123 }).is_empty());
        assert_eq!(state.pointer_y, Some(123));
    }

    #[test]
    fn losing_focus_closes_the_path_editor_and_keeping_it_does_not() {
        let mut state = state();
        state.pane.path_edit = Some(PathEdit {
            text: "/tmp".to_owned(),
            error: None,
        });
        assert!(reduce(&mut state, FrameMessage::PathEditorFocus(true)).is_empty());
        assert!(state.pane.path_edit.is_some());
        assert!(reduce(&mut state, FrameMessage::PathEditorFocus(false)).is_empty());
        assert!(state.pane.path_edit.is_none());
    }

    #[test]
    fn losing_focus_returns_to_the_breadcrumbs_from_search_too() {
        let mut state = state();
        state.pane.search = Some("Doc".to_owned());
        state.pane.filter = "Doc".to_owned();

        let effects = reduce(&mut state, FrameMessage::PathEditorFocus(false));

        assert!(
            state.pane.search.is_none(),
            "the bar shows breadcrumbs again"
        );
        assert!(state.pane.filter.is_empty(), "the filter went with it");
        assert_eq!(
            effects,
            vec![Effect::Request(HostRequest::FilterChanged(String::new()))]
        );
    }

    #[test]
    fn a_press_with_the_breadcrumbs_showing_asks_nothing() {
        let mut state = state();
        state.pane.filter = "Doc".to_owned();
        state.pane.search = None;
        state.pane.path_edit = None;

        assert!(reduce(&mut state, FrameMessage::PathEditorFocus(false)).is_empty());
        assert_eq!(state.pane.filter, "Doc", "a stale filter is not cleared");
    }

    #[test]
    fn the_maximised_report_is_stored() {
        let mut state = state();
        assert!(reduce(&mut state, FrameMessage::WindowMaximized(true)).is_empty());
        assert!(state.window_maximized);
        assert!(reduce(&mut state, FrameMessage::WindowMaximized(false)).is_empty());
        assert!(!state.window_maximized);
    }
    fn state() -> FrameState {
        let mut state = FrameState::new(DisplaySettings::default());
        state.pane.location = Some(location(&["home"]));
        state
    }

    #[test]
    fn escape_cascade_order() {
        let mut state = state();
        state.popover = Some(Popover::Settings);
        state.pane.path_edit = Some(PathEdit {
            text: "x".to_owned(),
            error: None,
        });
        state.pane.filter = "abc".to_owned();
        state.pane.selection.count = 1;
        assert_eq!(resolve_escape(&state), EscapeAction::ClosePopover);

        state.popover = None;
        assert_eq!(resolve_escape(&state), EscapeAction::CancelPathEdit);

        state.pane.path_edit = None;
        assert_eq!(resolve_escape(&state), EscapeAction::ClearFilter);

        state.pane.filter.clear();
        assert_eq!(resolve_escape(&state), EscapeAction::ClearSelection);

        state.pane.selection = SelectionSummary::default();
        assert_eq!(resolve_escape(&state), EscapeAction::Nothing);
    }

    // Feature: view-primitives, Property 14: Esc closes the newest overlay first
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn esc_closes_the_newest_overlay_first(
            dialog in any::<bool>(),
            popover in any::<bool>(),
            diagnostics in any::<bool>(),
            path_edit in any::<bool>(),
            filter in any::<bool>(),
            selection in any::<bool>(),
        ) {
            let mut state = state();
            if dialog {
                open_rename(&mut state);
            }
            if popover {
                state.popover = Some(Popover::Settings);
            }
            state.diagnostics.open = diagnostics;
            if path_edit {
                state.pane.path_edit = Some(PathEdit { text: "x".to_owned(), error: None });
            }
            if filter {
                state.pane.filter = "x".to_owned();
            }
            if selection {
                state.pane.selection.count = 1;
            }

            let expected = if dialog {
                EscapeAction::CloseDialog
            } else if popover {
                EscapeAction::ClosePopover
            } else if diagnostics {
                EscapeAction::CloseDiagnostics
            } else if path_edit {
                EscapeAction::CancelPathEdit
            } else if filter {
                EscapeAction::ClearFilter
            } else if selection {
                EscapeAction::ClearSelection
            } else {
                EscapeAction::Nothing
            };
            prop_assert_eq!(resolve_escape(&state), expected);
        }
    }

    // Feature: view-primitives, Property 13: Reducer totality with the new
    // messages and overlays
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn reducer_stays_total_with_every_new_message(
            dialog in any::<bool>(),
            popover in any::<bool>(),
            diagnostics in any::<bool>(),
            notification in any::<bool>(),
            sequence in proptest::collection::vec(0usize..14, 0..10),
        ) {
            let mut state = state();
            if dialog {
                open_rename(&mut state);
            }
            if popover {
                state.popover = Some(Popover::Settings);
            }
            state.diagnostics.open = diagnostics;

            let now = std::time::Instant::now();
            let notified = state.notifications.push(crate::frame::notify::NotificationSpec {
                text: "Copied 2 items".to_owned(),
                tone: view_model::tokens::Tone::Success,
                details: if notification {
                    vec![crate::frame::notify::DetailLine {
                        path: "docs/a.txt".to_owned(),
                        reason: "Permission denied".to_owned(),
                    }]
                } else {
                    Vec::new()
                },
                raised_at: now,
            });

            for choice in sequence {
                let message = match choice {
                    0 => FrameMessage::Dialog(DialogMessage::NameChanged("x".to_owned())),
                    1 => FrameMessage::Dialog(DialogMessage::Submit),
                    2 => FrameMessage::Dialog(DialogMessage::Cancel),
                    3 => FrameMessage::Notification(NotificationMessage::Dismiss(notified)),
                    4 => FrameMessage::Notification(NotificationMessage::ToggleDetails(notified)),
                    5 => FrameMessage::OpenDiagnostics,
                    6 => FrameMessage::CloseDiagnostics,
                    7 => FrameMessage::RetryPlugin(
                        crate::frame::state::PluginRef::new("demo"),
                    ),
                    8 => FrameMessage::ClearFilter,
                    9 => FrameMessage::Tick(now),
                    10 => FrameMessage::Host(HostUpdate::OpenDialog(
                        crate::frame::dialog::DialogRequest::DeletePermanently {
                            count: 2,
                            names: vec!["a".to_owned(), "b".to_owned()],
                        },
                    )),
                    11 => FrameMessage::Host(HostUpdate::DialogRejected(
                        engine_core::error::EngineError::Cancelled,
                    )),
                    12 => FrameMessage::Host(HostUpdate::DialogClosed),
                    _ => FrameMessage::Host(HostUpdate::Diagnostics(Vec::new())),
                };

                // The property is the absence of a panic across every
                // overlay state and message mix.
                let _ = reduce(&mut state, message);
            }
        }
    }

    #[test]
    fn escape_actions_change_the_expected_state() {
        let mut state = state();
        state.pane.filter = "abc".to_owned();
        let effects = reduce(
            &mut state,
            FrameMessage::Key {
                chord: keymap::KeyChord {
                    key: keymap::KeyName::Escape,
                    mods: keymap::Mods::default(),
                },
                repeat: false,
                captured: false,
            },
        );
        assert!(state.pane.filter.is_empty());
        assert_eq!(
            effects,
            vec![Effect::Request(HostRequest::FilterChanged(String::new()))]
        );

        state.pane.selection.count = 1;
        let effects = reduce(
            &mut state,
            FrameMessage::Key {
                chord: keymap::KeyChord {
                    key: keymap::KeyName::Escape,
                    mods: keymap::Mods::default(),
                },
                repeat: false,
                captured: false,
            },
        );
        assert_eq!(effects, vec![Effect::Request(HostRequest::ClearSelection)]);
    }

    #[test]
    fn escape_closes_popover_and_cancels_path_edit() {
        let mut state = state();
        state.popover = Some(Popover::Settings);
        reduce(&mut state, FrameMessage::PathBarBlankPressed);
        let effects = reduce(
            &mut state,
            FrameMessage::Key {
                chord: keymap::KeyChord {
                    key: keymap::KeyName::Escape,
                    mods: keymap::Mods::default(),
                },
                repeat: false,
                captured: false,
            },
        );
        assert!(effects.is_empty());
        assert!(state.popover.is_none());

        state.pane.path_edit = Some(PathEdit {
            text: "x".to_owned(),
            error: None,
        });
        reduce(
            &mut state,
            FrameMessage::Key {
                chord: keymap::KeyChord {
                    key: keymap::KeyName::Escape,
                    mods: keymap::Mods::default(),
                },
                repeat: false,
                captured: false,
            },
        );
        assert!(state.pane.path_edit.is_none());
    }

    #[test]
    fn path_bar_and_region_presses_move_focus() {
        let mut state = state();

        reduce(&mut state, FrameMessage::CrumbPressed { depth: 0 });
        assert_eq!(state.focus, FocusRegion::PathBar);

        state.focus = FocusRegion::Sidebar;
        reduce(&mut state, FrameMessage::PlacePressed { index: 0 });
        assert_eq!(state.focus, FocusRegion::Sidebar);

        reduce(
            &mut state,
            FrameMessage::RegionPressed(FocusRegion::ViewArea),
        );
        assert_eq!(state.focus, FocusRegion::ViewArea);

        reduce(&mut state, FrameMessage::FilterChanged("x".to_owned()));
        assert_eq!(state.focus, FocusRegion::PathBar);

        reduce(&mut state, FrameMessage::PathEditChanged("y".to_owned()));
        assert_eq!(state.focus, FocusRegion::PathBar);
    }

    #[test]
    fn path_edit_enters_updates_rejects_and_leaves() {
        let mut state = state();
        state.pane.location = Some(location(&["home", "ana"]));
        let effects = reduce(&mut state, FrameMessage::PathBarBlankPressed);
        assert_eq!(state.focus, FocusRegion::PathBar);
        assert_eq!(
            state.pane.path_edit.as_ref().map(|edit| edit.text.as_str()),
            Some("/home/ana")
        );
        assert_eq!(
            effects,
            vec![
                Effect::FocusField(FieldSlot::PathEditor),
                Effect::SelectAllInField(FieldSlot::PathEditor)
            ]
        );

        reduce(&mut state, FrameMessage::PathEditChanged("/tmp".to_owned()));
        assert_eq!(
            state.pane.path_edit.as_ref().map(|edit| edit.text.as_str()),
            Some("/tmp")
        );
        let effects = reduce(&mut state, FrameMessage::PathEditSubmitted);
        assert_eq!(
            effects,
            vec![Effect::Request(HostRequest::Navigate(NavTarget::Typed(
                "/tmp".to_owned()
            )))]
        );

        reduce(
            &mut state,
            FrameMessage::Host(HostUpdate::PathRejected {
                reason: "not a folder".to_owned(),
            }),
        );
        assert_eq!(
            state
                .pane
                .path_edit
                .as_ref()
                .and_then(|edit| edit.error.as_deref()),
            Some("not a folder")
        );
        assert_eq!(
            state.pane.path_edit.as_ref().map(|edit| edit.text.as_str()),
            Some("/tmp")
        );

        reduce(
            &mut state,
            FrameMessage::Host(HostUpdate::Navigated {
                location: location(&["tmp"]),
                how: NavKind::New,
            }),
        );
        assert!(state.pane.path_edit.is_none());
    }

    #[test]
    fn typing_words_in_the_address_bar_filters_and_a_path_does_not() {
        let mut state = state();
        state.pane.location = Some(location(&["home", "ana"]));
        reduce(&mut state, FrameMessage::PathBarBlankPressed);

        let effects = reduce(&mut state, FrameMessage::PathEditChanged("Doc".to_owned()));
        assert_eq!(state.pane.filter, "Doc");
        assert_eq!(
            effects,
            vec![Effect::Request(HostRequest::FilterChanged(
                "Doc".to_owned()
            ))]
        );

        // An address is not a name, so the filter it replaced goes away.
        reduce(&mut state, FrameMessage::PathEditChanged("/tmp".to_owned()));
        assert!(state.pane.filter.is_empty());

        // The same text twice asks the host once.
        reduce(&mut state, FrameMessage::PathEditChanged("/tmp".to_owned()));
        let effects = reduce(&mut state, FrameMessage::PathEditChanged("/tmp".to_owned()));
        assert!(effects.is_empty());
    }

    #[test]
    fn enter_on_words_keeps_the_filter_and_leaves_the_query_on_screen() {
        let mut state = state();
        state.pane.location = Some(location(&["home", "ana"]));
        reduce(&mut state, FrameMessage::PathBarBlankPressed);
        reduce(&mut state, FrameMessage::PathEditChanged("Doc".to_owned()));

        let effects = reduce(&mut state, FrameMessage::PathEditSubmitted);

        assert!(effects.is_empty(), "words are not navigated to");
        assert!(state.pane.path_edit.is_none());
        assert_eq!(state.pane.search.as_deref(), Some("Doc"));
        assert_eq!(state.pane.filter, "Doc");
    }

    #[test]
    fn leaving_the_address_bar_drops_the_filter_it_was_applying() {
        let mut state = state();
        state.pane.location = Some(location(&["home", "ana"]));
        reduce(&mut state, FrameMessage::PathBarBlankPressed);
        reduce(&mut state, FrameMessage::PathEditChanged("Doc".to_owned()));

        let effects = reduce(&mut state, FrameMessage::PathEditorFocus(false));

        assert!(state.pane.path_edit.is_none());
        assert!(state.pane.filter.is_empty());
        assert_eq!(
            effects,
            vec![Effect::Request(HostRequest::FilterChanged(String::new()))]
        );
    }

    #[test]
    fn escape_while_editing_a_filter_clears_it() {
        let mut state = state();
        state.pane.location = Some(location(&["home", "ana"]));
        reduce(&mut state, FrameMessage::PathBarBlankPressed);
        reduce(&mut state, FrameMessage::PathEditChanged("Doc".to_owned()));

        let effects = apply_escape(&mut state);

        assert!(state.pane.path_edit.is_none());
        assert!(state.pane.filter.is_empty());
        assert_eq!(
            effects,
            vec![Effect::Request(HostRequest::FilterChanged(String::new()))]
        );
    }

    #[test]
    fn blank_press_while_editing_keeps_the_typed_text() {
        let mut state = state();
        state.pane.path_edit = Some(PathEdit {
            text: "half typed".to_owned(),
            error: Some("not a folder".to_owned()),
        });

        let effects = reduce(&mut state, FrameMessage::PathBarBlankPressed);

        assert!(effects.is_empty());
        assert_eq!(state.focus, FocusRegion::PathBar);
        let edit = state.pane.path_edit.as_ref().expect("still editing");
        assert_eq!(edit.text, "half typed");
        assert_eq!(edit.error.as_deref(), Some("not a folder"));
    }

    #[test]
    fn edit_path_command_focuses_the_path_bar() {
        let mut state = state();
        state.focus = FocusRegion::ViewArea;

        let effects = reduce(
            &mut state,
            FrameMessage::Key {
                chord: keymap::KeyChord {
                    key: keymap::KeyName::Char('l'),
                    mods: keymap::Mods {
                        ctrl: true,
                        ..keymap::Mods::default()
                    },
                },
                repeat: false,
                captured: false,
            },
        );

        assert_eq!(state.focus, FocusRegion::PathBar);
        assert!(state.pane.path_edit.is_some());
        assert_eq!(
            effects,
            vec![
                Effect::FocusField(FieldSlot::PathEditor),
                Effect::SelectAllInField(FieldSlot::PathEditor)
            ]
        );
    }

    #[test]
    fn navigated_updates_history_and_clears_transients() {
        let mut state = state();
        state.pane.filter = "abc".to_owned();
        state.pane.selection.count = 2;

        reduce(
            &mut state,
            FrameMessage::Host(HostUpdate::Navigated {
                location: location(&["b"]),
                how: NavKind::New,
            }),
        );
        assert!(state.pane.history.can_go_back());
        assert!(state.pane.filter.is_empty());
        assert_eq!(state.pane.selection, SelectionSummary::default());

        reduce(
            &mut state,
            FrameMessage::Host(HostUpdate::Navigated {
                location: location(&["a"]),
                how: NavKind::Back,
            }),
        );
        assert!(!state.pane.history.can_go_back());
        assert!(state.pane.history.can_go_forward());

        reduce(
            &mut state,
            FrameMessage::Host(HostUpdate::Navigated {
                location: location(&["b"]),
                how: NavKind::Forward,
            }),
        );
        assert!(state.pane.history.can_go_back());
        assert!(!state.pane.history.can_go_forward());
    }

    #[test]
    fn settings_messages_change_only_their_field() {
        let cases: Vec<FrameMessage> = vec![
            FrameMessage::SetTheme(ThemeChoice::Dark),
            FrameMessage::SetFontScale(FontScale::new(130).expect("step")),
            FrameMessage::SetDensity(Density::Compact),
            FrameMessage::SystemModeChanged(SystemMode::Dark),
        ];

        for message in cases {
            let mut state = state();
            state.pane.filter = "unchanged".to_owned();
            let before = state.clone();
            let effects = reduce(&mut state, message);
            assert!(effects.is_empty());

            let mut expected = state.clone();
            expected.settings = before.settings;
            expected.system_mode = before.system_mode;
            assert_eq!(expected, before);
        }
    }

    #[test]
    fn disabled_toolbar_and_keyboard_commands_do_nothing() {
        let mut state = FrameState::new(DisplaySettings::default());
        assert!(reduce(&mut state, FrameMessage::Toolbar(ToolbarControl::Cut)).is_empty());
        assert!(
            reduce(
                &mut state,
                FrameMessage::Key {
                    chord: keymap::KeyChord {
                        key: keymap::KeyName::Char('c'),
                        mods: keymap::Mods {
                            ctrl: true,
                            ..keymap::Mods::default()
                        },
                    },
                    repeat: false,
                    captured: false,
                }
            )
            .iter()
            .all(|effect| matches!(effect, Effect::QueryTextFocus { .. }))
        );
    }

    #[test]
    fn focus_queries_and_resolved_commands() {
        let mut state = state();
        state.pane.selection.count = 1;
        let chord = keymap::KeyChord {
            key: keymap::KeyName::Char('c'),
            mods: keymap::Mods {
                ctrl: true,
                ..keymap::Mods::default()
            },
        };

        assert_eq!(
            reduce(
                &mut state,
                FrameMessage::Key {
                    chord,
                    repeat: false,
                    captured: false,
                }
            ),
            vec![Effect::QueryTextFocus {
                chord,
                path_editor: false
            }]
        );

        state.pane.path_edit = Some(PathEdit {
            text: "x".to_owned(),
            error: None,
        });
        assert_eq!(
            reduce(
                &mut state,
                FrameMessage::Key {
                    chord,
                    repeat: false,
                    captured: false,
                }
            ),
            vec![Effect::QueryTextFocus {
                chord,
                path_editor: true
            }]
        );
        state.pane.path_edit = None;

        assert!(
            reduce(
                &mut state,
                FrameMessage::Key {
                    chord,
                    repeat: false,
                    captured: true,
                }
            )
            .is_empty()
        );
        assert_eq!(
            reduce(
                &mut state,
                FrameMessage::TextFocusResolved {
                    chord,
                    focused: false,
                }
            ),
            vec![Effect::Request(HostRequest::Copy)]
        );
        assert!(
            reduce(
                &mut state,
                FrameMessage::TextFocusResolved {
                    chord,
                    focused: true,
                }
            )
            .is_empty()
        );
    }

    #[test]
    fn tab_cycles_regions_and_blurs_fields() {
        let mut state = state();
        let chord = keymap::KeyChord {
            key: keymap::KeyName::Tab,
            mods: keymap::Mods::default(),
        };
        let effects = reduce(
            &mut state,
            FrameMessage::Key {
                chord,
                repeat: false,
                captured: false,
            },
        );
        assert_eq!(state.focus, FocusRegion::PathBar);
        assert_eq!(effects, vec![Effect::BlurFields]);

        state.focus = FocusRegion::ViewArea;
        reduce(
            &mut state,
            FrameMessage::Key {
                chord,
                repeat: false,
                captured: false,
            },
        );
        assert_eq!(state.focus, FocusRegion::Sidebar);
    }

    fn open_rename(state: &mut FrameState) -> Vec<Effect> {
        reduce(
            state,
            FrameMessage::Host(HostUpdate::OpenDialog(
                crate::frame::dialog::DialogRequest::Rename {
                    name: "report.pdf".to_owned(),
                    is_folder: false,
                },
            )),
        )
    }

    fn key(state: &mut FrameState, key: keymap::KeyName, captured: bool) -> Vec<Effect> {
        reduce(
            state,
            FrameMessage::Key {
                chord: keymap::KeyChord {
                    key,
                    mods: keymap::Mods::default(),
                },
                repeat: false,
                captured,
            },
        )
    }

    #[test]
    fn opening_a_dialog_blurs_and_selects_the_stem() {
        let mut state = state();
        let effects = open_rename(&mut state);

        assert!(state.dialog.is_some());
        assert!(state.captures_input());
        assert!(effects.contains(&Effect::BlurFields));
        assert!(effects.contains(&Effect::FocusField(FieldSlot::DialogName)));
        assert!(effects.contains(&Effect::SelectRangeInField {
            slot: FieldSlot::DialogName,
            start: 0,
            end: 6
        }));
    }

    #[test]
    fn dialog_captures_every_key_except_esc_and_uncaptured_enter() {
        let mut state = state();
        open_rename(&mut state);

        let effects = key(&mut state, keymap::KeyName::Char('c'), false);
        assert!(effects.is_empty());
        assert!(state.dialog.is_some());

        reduce(
            &mut state,
            FrameMessage::Dialog(DialogMessage::NameChanged("archive.pdf".to_owned())),
        );

        // A captured Enter belongs to the name field's `on_submit`.
        assert!(key(&mut state, keymap::KeyName::Enter, true).is_empty());
        assert!(state.dialog.is_some());

        let effects = key(&mut state, keymap::KeyName::Enter, false);
        assert!(matches!(
            effects.as_slice(),
            [Effect::Request(HostRequest::SubmitRename { .. })]
        ));
        assert!(state.dialog.as_ref().is_some_and(|dialog| dialog.pending()));

        // A second submit while pending emits no request.
        assert!(key(&mut state, keymap::KeyName::Enter, false).is_empty());

        key(&mut state, keymap::KeyName::Escape, false);
        assert!(state.dialog.is_none());
    }

    #[test]
    fn same_name_rename_closes_without_a_request() {
        let mut state = state();
        open_rename(&mut state);
        let effects = reduce(
            &mut state,
            FrameMessage::Dialog(DialogMessage::NameChanged("report.pdf".to_owned())),
        );
        assert!(effects.is_empty());
        let effects = reduce(&mut state, FrameMessage::Dialog(DialogMessage::Submit));
        assert!(effects.is_empty());
        assert!(state.dialog.is_none());
    }

    #[test]
    fn cancelled_and_rejected_dialogs() {
        let mut state = state();
        open_rename(&mut state);
        let effects = reduce(&mut state, FrameMessage::Dialog(DialogMessage::Cancel));
        assert!(effects.is_empty());
        assert!(state.dialog.is_none());

        open_rename(&mut state);
        reduce(
            &mut state,
            FrameMessage::Dialog(DialogMessage::NameChanged("archive.pdf".to_owned())),
        );
        reduce(&mut state, FrameMessage::Dialog(DialogMessage::Submit));
        reduce(
            &mut state,
            FrameMessage::Host(HostUpdate::DialogRejected(
                engine_core::error::EngineError::InvalidName {
                    name: "/".to_owned(),
                    reason: engine_core::error::NameRule::Separator,
                },
            )),
        );
        let dialog = state.dialog.as_ref().expect("dialog stays open");
        assert!(!dialog.pending());
        let expected = crate::wording::name_rule(
            engine_core::error::NameRule::Separator,
            crate::frame::state::LocationPath::host_style(),
        );
        assert_eq!(
            dialog.name().and_then(|name| name.error.as_deref()),
            Some(expected.as_str())
        );

        reduce(&mut state, FrameMessage::Host(HostUpdate::DialogClosed));
        assert!(state.dialog.is_none());
    }

    #[test]
    fn a_rejection_for_a_dialog_that_is_not_pending_is_ignored() {
        let mut state = state();
        open_rename(&mut state);
        reduce(&mut state, FrameMessage::Dialog(DialogMessage::Submit));

        // The dialog is cancelled and replaced while its request is in
        // flight; the late rejection must not touch the new dialog.
        reduce(&mut state, FrameMessage::Host(HostUpdate::DialogClosed));
        open_rename(&mut state);
        reduce(
            &mut state,
            FrameMessage::Dialog(DialogMessage::NameChanged("draft.pdf".to_owned())),
        );

        reduce(
            &mut state,
            FrameMessage::Host(HostUpdate::DialogRejected(
                engine_core::error::EngineError::AlreadyExists {
                    path: engine_core::path::VfsPath::new(
                        engine_core::dto::ProviderId::new("local"),
                        std::env::temp_dir(),
                    )
                    .expect("absolute path"),
                },
            )),
        );

        let dialog = state.dialog.as_ref().expect("the new dialog stays open");
        assert!(!dialog.pending());
        assert!(
            dialog
                .name()
                .and_then(|name| name.error.as_deref())
                .is_none()
        );
        assert_eq!(
            dialog.name().map(|name| name.text.as_str()),
            Some("draft.pdf")
        );
    }

    #[test]
    fn diagnostics_messages_open_close_and_retry() {
        let mut state = state();
        let effects = reduce(&mut state, FrameMessage::OpenDiagnostics);
        assert!(state.diagnostics.open);
        assert_eq!(effects, vec![Effect::Request(HostRequest::OpenDiagnostics)]);

        reduce(&mut state, FrameMessage::CloseDiagnostics);
        assert!(!state.diagnostics.open);

        let plugin = crate::frame::state::PluginRef::new("notes");
        assert_eq!(
            reduce(&mut state, FrameMessage::RetryPlugin(plugin.clone())),
            vec![Effect::Request(HostRequest::RetryPlugin(plugin))]
        );
    }

    #[test]
    fn clear_filter_keeps_focus_and_emits_an_empty_filter() {
        let mut state = state();
        state.focus = FocusRegion::ViewArea;
        state.pane.filter = "txt".to_owned();
        let effects = reduce(&mut state, FrameMessage::ClearFilter);
        assert!(state.pane.filter.is_empty());
        assert_eq!(state.focus, FocusRegion::ViewArea);
        assert_eq!(
            effects,
            vec![Effect::Request(HostRequest::FilterChanged(String::new()))]
        );
    }

    #[test]
    fn notifications_push_expire_dismiss_and_toggle() {
        let mut state = state();
        let now = std::time::Instant::now();
        let spec = crate::frame::notify::NotificationSpec {
            text: "Copied".to_owned(),
            tone: view_model::tokens::Tone::Success,
            details: Vec::new(),
            raised_at: now,
        };
        reduce(&mut state, FrameMessage::Host(HostUpdate::Notify(spec)));
        let id = state.notifications.iter().next().expect("one").id;

        reduce(
            &mut state,
            FrameMessage::Notification(NotificationMessage::ToggleDetails(id)),
        );
        assert!(state.notifications.iter().next().expect("one").expanded);

        reduce(
            &mut state,
            FrameMessage::Notification(NotificationMessage::Dismiss(id)),
        );
        assert!(state.notifications.is_empty());

        reduce(
            &mut state,
            FrameMessage::Host(HostUpdate::Notify(crate::frame::notify::NotificationSpec {
                text: "Timed".to_owned(),
                tone: view_model::tokens::Tone::Success,
                details: Vec::new(),
                raised_at: now,
            })),
        );
        reduce(
            &mut state,
            FrameMessage::Tick(now + std::time::Duration::from_secs(5)),
        );
        assert!(state.notifications.is_empty());
    }

    #[test]
    fn escape_order_with_every_overlay() {
        let mut state = state();
        open_rename(&mut state);
        state.popover = Some(Popover::Settings);
        state.diagnostics.open = true;
        state.pane.path_edit = Some(PathEdit {
            text: "x".to_owned(),
            error: None,
        });
        state.pane.filter = "abc".to_owned();
        state.pane.selection.count = 1;

        assert_eq!(resolve_escape(&state), EscapeAction::CloseDialog);
        state.dialog = None;
        assert_eq!(resolve_escape(&state), EscapeAction::ClosePopover);
        state.popover = None;
        assert_eq!(resolve_escape(&state), EscapeAction::CloseDiagnostics);
        state.diagnostics.open = false;
        assert_eq!(resolve_escape(&state), EscapeAction::CancelPathEdit);
        state.pane.path_edit = None;
        assert_eq!(resolve_escape(&state), EscapeAction::ClearFilter);
        state.pane.filter.clear();
        assert_eq!(resolve_escape(&state), EscapeAction::ClearSelection);
        state.pane.selection = SelectionSummary::default();
        assert_eq!(resolve_escape(&state), EscapeAction::Nothing);
    }

    #[test]
    fn divider_drag_clamps_and_ignores_non_finite_positions() {
        let mut state = state();
        reduce(&mut state, FrameMessage::DividerPressed);
        assert!(state.sidebar_dragging);
        reduce(&mut state, FrameMessage::CursorMoved { x: 200.6 });
        assert_eq!(state.settings.sidebar_width.px(), 201);
        let before = state.settings.sidebar_width;
        reduce(&mut state, FrameMessage::CursorMoved { x: f32::NAN });
        assert_eq!(state.settings.sidebar_width, before);
        reduce(&mut state, FrameMessage::DragEnded);
        assert!(!state.sidebar_dragging);
    }

    #[test]
    fn host_updates_feed_the_state() {
        let mut state = state();
        reduce(
            &mut state,
            FrameMessage::Host(HostUpdate::Listing(ListingSummary {
                item_count: 7,
                ..Default::default()
            })),
        );
        assert_eq!(state.pane.listing.item_count, 7);

        reduce(
            &mut state,
            FrameMessage::Host(HostUpdate::Selection(SelectionSummary {
                count: 2,
                ..SelectionSummary::default()
            })),
        );
        assert_eq!(state.pane.selection.count, 2);

        reduce(
            &mut state,
            FrameMessage::Host(HostUpdate::Watch(WatchState::Live)),
        );
        assert_eq!(state.pane.watch, WatchState::Live);

        reduce(
            &mut state,
            FrameMessage::Host(HostUpdate::Clipboard(ClipboardState::Empty)),
        );
        assert_eq!(state.clipboard, ClipboardState::Empty);

        reduce(
            &mut state,
            FrameMessage::Host(HostUpdate::Operation {
                status: None,
                queued: 3,
            }),
        );
        assert_eq!(state.queued_operations, 3);
    }

    #[test]
    fn sidebar_width_stays_in_range() {
        for x in [
            f32::NEG_INFINITY,
            -1.0,
            0.0,
            160.0,
            220.0,
            360.0,
            1_000.0,
            f32::INFINITY,
        ] {
            let width = sidebar_width_for_cursor(x, SidebarWidth::default());
            assert!((SidebarWidth::MIN..=SidebarWidth::MAX).contains(&width.px()));
        }
    }

    fn theme_choice_strategy() -> impl Strategy<Value = ThemeChoice> {
        prop_oneof![
            Just(ThemeChoice::System),
            Just(ThemeChoice::Light),
            Just(ThemeChoice::Dark)
        ]
    }

    fn font_scale_strategy() -> impl Strategy<Value = FontScale> {
        prop_oneof![
            Just(FontScale::new(90).expect("step")),
            Just(FontScale::new(100).expect("step")),
            Just(FontScale::new(110).expect("step")),
            Just(FontScale::new(120).expect("step")),
            Just(FontScale::new(130).expect("step")),
        ]
    }

    fn density_strategy() -> impl Strategy<Value = Density> {
        prop_oneof![Just(Density::Compact), Just(Density::Comfortable)]
    }

    fn system_mode_strategy() -> impl Strategy<Value = SystemMode> {
        prop_oneof![
            Just(SystemMode::Light),
            Just(SystemMode::Dark),
            Just(SystemMode::Unknown)
        ]
    }

    fn representative_messages() -> Vec<FrameMessage> {
        let tab = keymap::KeyChord {
            key: keymap::KeyName::Tab,
            mods: keymap::Mods::default(),
        };
        let copy = keymap::KeyChord {
            key: keymap::KeyName::Char('c'),
            mods: keymap::Mods {
                ctrl: true,
                ..keymap::Mods::default()
            },
        };

        let mut messages = ToolbarControl::ALL
            .into_iter()
            .map(FrameMessage::Toolbar)
            .collect::<Vec<_>>();

        messages.extend([
            FrameMessage::CrumbPressed { depth: 0 },
            FrameMessage::PathBarBlankPressed,
            FrameMessage::PathEditChanged("x".to_owned()),
            FrameMessage::PathEditSubmitted,
            FrameMessage::FilterChanged("x".to_owned()),
            FrameMessage::PlacePressed { index: 0 },
            FrameMessage::RegionPressed(FocusRegion::ViewArea),
            FrameMessage::ViewChosen(ViewChoiceId::new("v")),
            FrameMessage::SetTheme(ThemeChoice::Dark),
            FrameMessage::SetFontScale(FontScale::DEFAULT),
            FrameMessage::SetDensity(Density::Compact),
            FrameMessage::SystemModeChanged(SystemMode::Unknown),
            FrameMessage::DividerPressed,
            FrameMessage::CursorMoved { x: 220.5 },
            FrameMessage::DragEnded,
            FrameMessage::Key {
                chord: tab,
                repeat: false,
                captured: false,
            },
            FrameMessage::Key {
                chord: copy,
                repeat: false,
                captured: false,
            },
            FrameMessage::TextFocusResolved {
                chord: copy,
                focused: false,
            },
            FrameMessage::ClosePopover,
            FrameMessage::ConsumePress,
            FrameMessage::CancelOperation,
            FrameMessage::OpenDiagnostics,
            FrameMessage::CloseDiagnostics,
            FrameMessage::RetryPlugin(crate::frame::state::PluginRef::new("notes")),
            FrameMessage::ClearFilter,
            FrameMessage::Dialog(DialogMessage::NameChanged("x".to_owned())),
            FrameMessage::Dialog(DialogMessage::Submit),
            FrameMessage::Dialog(DialogMessage::Cancel),
            FrameMessage::Tick(std::time::Instant::now()),
            FrameMessage::Host(HostUpdate::OpenDialog(
                crate::frame::dialog::DialogRequest::NewFolder {
                    name: "New folder".to_owned(),
                },
            )),
            FrameMessage::Host(HostUpdate::DialogRejected(
                engine_core::error::EngineError::Cancelled,
            )),
            FrameMessage::Host(HostUpdate::DialogClosed),
            FrameMessage::Host(HostUpdate::Notify(crate::frame::notify::NotificationSpec {
                text: "n".to_owned(),
                tone: view_model::tokens::Tone::Success,
                details: Vec::new(),
                raised_at: std::time::Instant::now(),
            })),
            FrameMessage::Host(HostUpdate::Diagnostics(Vec::new())),
            FrameMessage::Host(HostUpdate::Navigated {
                location: location(&["home"]),
                how: NavKind::New,
            }),
            FrameMessage::Host(HostUpdate::PathRejected {
                reason: "no".to_owned(),
            }),
            FrameMessage::Host(HostUpdate::Places {
                places: Vec::new(),
                home: None,
            }),
            FrameMessage::Host(HostUpdate::Listing(ListingSummary::default())),
            FrameMessage::Host(HostUpdate::Selection(SelectionSummary::default())),
            FrameMessage::Host(HostUpdate::Views(Vec::new())),
            FrameMessage::Host(HostUpdate::Watch(WatchState::Inactive)),
            FrameMessage::Host(HostUpdate::Clipboard(ClipboardState::Empty)),
            FrameMessage::Host(HostUpdate::Operation {
                status: None,
                queued: 0,
            }),
            FrameMessage::Host(HostUpdate::Issues(0)),
            FrameMessage::Host(HostUpdate::Scrape(None)),
        ]);

        messages
    }

    // Feature: view-frame, Property 16: Reduce is total
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn settings_messages_are_isolated(
            theme in theme_choice_strategy(),
            font in font_scale_strategy(),
            density in density_strategy(),
            system in system_mode_strategy(),
        ) {
            let mut state = FrameState::new(DisplaySettings::default());

            for message in [
                FrameMessage::SetTheme(theme),
                FrameMessage::SetFontScale(font),
                FrameMessage::SetDensity(density),
                FrameMessage::SystemModeChanged(system),
            ] {
                let before = state.clone();
                let effects = reduce(&mut state, message);
                prop_assert!(effects.is_empty());

                let mut expected = state.clone();
                expected.settings = before.settings;
                expected.system_mode = before.system_mode;
                prop_assert_eq!(expected, before);

                prop_assert!(FontScale::new(state.settings.font_scale.percent()).is_some());
                prop_assert!(
                    (SidebarWidth::MIN..=SidebarWidth::MAX)
                        .contains(&state.settings.sidebar_width.px())
                );
            }
        }

        #[test]
        fn reduce_is_total_for_representative_messages(
            message in prop::sample::select(representative_messages()),
        ) {
            let mut state = state();
            let _ = reduce(&mut state, message);

            prop_assert!(FontScale::new(state.settings.font_scale.percent()).is_some());
            prop_assert!(
                (SidebarWidth::MIN..=SidebarWidth::MAX)
                    .contains(&state.settings.sidebar_width.px())
            );
        }
    }
}
