//! Navigation, breadcrumbs, typed paths and the Places (design "Navigation
//! and history").
//!
//! The Shell's own `PathHistory` is authoritative (Requirement 4.10); the
//! frame's copy is driven by the `Navigated` Host_Update, so the Shell never
//! calls its methods.

use std::borrow::Cow;

use engine_core::{EngineError, EntryKind, ProviderId, Root, RootKind, VfsPath};
use view_host::frame::notify::NotificationSpec;
use view_host::{
    HostUpdate, Location, LocationPath, NavKind, NavTarget, PathStyle, Place, PlaceKind,
    QuickAccess, Writability,
};
use view_model::tokens::Tone;

use crate::command::{Command, StatIntent};
use crate::state::AppState;
use crate::update::apply_host_update;
use crate::update::folder;

/// Answers one navigation request (Requirements 4.1 to 4.7, 5.1, 6.3).
pub fn navigate(state: &mut AppState, target: NavTarget) -> Vec<Command> {
    match target {
        NavTarget::Back => match state.history.back() {
            Some(target) => go(state, target, NavKind::Back),
            None => Vec::new(),
        },
        NavTarget::Forward => match state.history.forward() {
            Some(target) => go(state, target, NavKind::Forward),
            None => Vec::new(),
        },
        NavTarget::Up => match state.location.as_ref().and_then(VfsPath::parent) {
            Some(parent) => go(state, parent, NavKind::New),
            None => Vec::new(),
        },
        NavTarget::Crumb { depth } => crumb(state, depth),
        NavTarget::Place { index } => {
            let Some((place, path)) = state.places.get(index) else {
                return Vec::new();
            };
            let path = path.clone();
            // The Recycle Bin is a virtual shell folder, so it opens in
            // Explorer instead of navigating the VFS.
            if place.kind == PlaceKind::Trash && cfg!(windows) {
                return vec![Command::OpenWith {
                    program: std::path::PathBuf::from("explorer.exe"),
                    argument: std::ffi::OsString::from("shell:RecycleBinFolder"),
                }];
            }
            go(state, path, NavKind::New)
        }
        NavTarget::Typed(text) => typed(state, &text),
    }
}

/// Moves to `target` and records how the move happened.
///
/// A target equal to the open Location is a Refresh with no `Navigated`
/// (Requirement 4.6).
pub fn go(state: &mut AppState, target: VfsPath, how: NavKind) -> Vec<Command> {
    if state.location.as_ref() == Some(&target) {
        return folder::refresh(state);
    }

    if how == NavKind::New {
        state.history.visit(target.clone());
    }
    // A navigation elsewhere disarms the startup fallback of Requirement 2.3.
    if state
        .startup
        .as_ref()
        .is_some_and(|(home, _)| home != &target)
    {
        state.startup = None;
    }

    let mut commands = folder::leave_location(state);
    commands.extend(folder::open_location(state, target.clone()));

    let location = Location {
        path: LocationPath::from_vfs(&target, LocationPath::host_style()),
        writability: Writability::Unknown,
    };
    commands.extend(apply_host_update(
        state,
        HostUpdate::Navigated { location, how },
    ));
    // The open tab's title follows its folder.
    commands.extend(crate::update::tabs::publish(state));
    commands
}

/// A breadcrumb press: the ancestor at `depth` (Requirement 5.1).
fn crumb(state: &mut AppState, depth: usize) -> Vec<Command> {
    let Some(location) = state.location.clone() else {
        return Vec::new();
    };
    let current = LocationPath::from_vfs(&location, LocationPath::host_style()).depth();
    if depth >= current {
        return folder::refresh(state);
    }

    let mut target = location;
    for _ in depth..current {
        match target.parent() {
            Some(parent) => target = parent,
            None => break,
        }
    }
    go(state, target, NavKind::New)
}

/// A submitted typed path (Requirements 5.3, 5.4, 5.5).
fn typed(state: &mut AppState, text: &str) -> Vec<Command> {
    let text = text.trim();
    if text.is_empty() {
        return rejected(state, "Enter a path");
    }

    let text = drive_root(text);
    let text = text.as_ref();
    let provider = ProviderId::new(crate::engine::PROVIDER_ID);
    let resolved = if std::path::Path::new(text).is_absolute() {
        VfsPath::new(provider, text)
    } else {
        // A relative path is taken from the open Location, because without a
        // base there is nothing to resolve against.
        VfsPath::resolve(provider, text, state.location.as_ref())
    };
    match resolved {
        Ok(path) => vec![Command::Stat {
            path,
            intent: StatIntent::TypedPath,
        }],
        Err(error) => rejected(state, rejection(&error)),
    }
}

/// `C:` on its own is how a person names a drive, so it is read as that drive's
/// root.
///
/// The path model refuses drive-relative text on purpose: `C:foo` means "wherever
/// drive C last was", which is process state and not a location. A bare prefix
/// names no such relative place, so adding the separator says what was meant
/// instead of failing as an invalid path.
fn drive_root(text: &str) -> Cow<'_, str> {
    let bytes = text.as_bytes();
    let bare_drive =
        cfg!(windows) && bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if bare_drive {
        Cow::Owned(format!("{text}\\"))
    } else {
        Cow::Borrowed(text)
    }
}

/// Answers the `stat` of a typed path (Requirements 5.3, 5.4).
pub fn typed_replied(
    state: &mut AppState,
    path: VfsPath,
    result: engine_core::Result<engine_core::Entry>,
) -> Vec<Command> {
    match result {
        Ok(entry) if entry.kind == EntryKind::Directory => go(state, path, NavKind::New),
        Ok(_) => rejected(state, "not a folder"),
        Err(error) => rejected(state, rejection(&error)),
    }
}

/// Sends a `PathRejected` Host_Update and stays at the current Location.
fn rejected(state: &mut AppState, reason: &str) -> Vec<Command> {
    apply_host_update(
        state,
        HostUpdate::PathRejected {
            reason: reason.to_owned(),
        },
    )
}

/// The short reason a typed path was refused (Requirement 5.4).
fn rejection(error: &EngineError) -> &'static str {
    match error {
        EngineError::NotFound { .. } => "This folder no longer exists",
        EngineError::PermissionDenied { .. } => "You don't have permission to open this folder",
        EngineError::InvalidPath { .. } => "This path is not valid",
        other => view_host::wording::cannot_open(other),
    }
}

/// Builds the Places from `roots()` and re-sends them only when they changed
/// (Requirements 2.2, 6.1, 6.2, 6.4).
pub fn roots_replied(state: &mut AppState, result: engine_core::Result<Vec<Root>>) -> Vec<Command> {
    let style = LocationPath::host_style();

    let roots = match result {
        Ok(roots) => roots,
        Err(error) => {
            let spec = NotificationSpec {
                text: format!(
                    "The places could not be read: {}",
                    view_host::wording::short_reason(&error, style)
                ),
                tone: Tone::Warning,
                details: Vec::new(),
                raised_at: state.now,
            };
            return apply_host_update(state, HostUpdate::Notify(spec));
        }
    };

    let home = roots
        .iter()
        .find(|root| root.kind == RootKind::Home)
        .map(|root| root.path.clone());
    // The platform roots give Home, File System and drives. The XDG user
    // folders (or the Windows Known Folders) and Trash live under Places, so
    // insert them right after Home.
    let quick = quick_access_places(style);
    let trash = trash_place(style, home.as_ref());
    let mut places: Vec<(Place, VfsPath)> = Vec::new();
    let mut home_seen = false;
    for root in &roots {
        let path = root.path.clone();
        places.push((Place::from_root(root, style), path.clone()));
        if root.kind == RootKind::Home {
            home_seen = true;
            for (place, quick_path) in &quick {
                if quick_path != &path {
                    places.push((place.clone(), quick_path.clone()));
                }
            }
            if let Some((place, trash_path)) = &trash
                && trash_path != &path
            {
                places.push((place.clone(), trash_path.clone()));
            }
        }
    }
    if !home_seen {
        places.extend(quick);
        places.extend(trash);
    }
    let first_reply = !state.roots_ready;
    let changed = places != state.places;
    state.places = places;
    state.roots_ready = true;

    let mut commands = Vec::new();
    if first_reply || changed {
        let places: Vec<Place> = state
            .places
            .iter()
            .map(|(place, _)| place.clone())
            .collect();
        let home = home
            .as_ref()
            .map(|path| LocationPath::from_vfs(path, style));
        commands.extend(apply_host_update(
            state,
            HostUpdate::Places { places, home },
        ));
    }
    commands.extend(maybe_start(state));
    commands
}

/// The well-known user folders under Places: the XDG user directories on
/// Linux, the Known Folders on Windows, from the `dirs` crate. Missing folders
/// are left out.
fn quick_access_places(style: PathStyle) -> Vec<(Place, VfsPath)> {
    let provider = ProviderId::new(crate::engine::PROVIDER_ID);
    let items: [(QuickAccess, &'static str, Option<std::path::PathBuf>); 8] = [
        (QuickAccess::Desktop, "Desktop", dirs::desktop_dir()),
        (QuickAccess::Documents, "Documents", dirs::document_dir()),
        (QuickAccess::Downloads, "Downloads", dirs::download_dir()),
        (QuickAccess::Music, "Music", dirs::audio_dir()),
        (QuickAccess::Pictures, "Pictures", dirs::picture_dir()),
        (QuickAccess::Videos, "Videos", dirs::video_dir()),
        (QuickAccess::Public, "Public", dirs::public_dir()),
        (QuickAccess::Templates, "Templates", dirs::template_dir()),
    ];
    let mut seen: Vec<VfsPath> = Vec::new();
    items
        .into_iter()
        .filter_map(|(kind, label, directory)| {
            let directory = directory?;
            if !directory.is_dir() {
                return None;
            }
            let path = VfsPath::new(provider.clone(), directory).ok()?;
            if seen.iter().any(|seen| seen == &path) {
                return None;
            }
            let place = Place::from_parts(
                PlaceKind::QuickAccess(kind),
                LocationPath::from_vfs(&path, style),
                label,
            );
            seen.push(path.clone());
            Some((place, path))
        })
        .collect()
}

/// The Trash on Linux (the freedesktop `Trash/files` folder) or the Recycle
/// Bin on Windows, which is a virtual shell folder and opens in Explorer.
fn trash_place(style: PathStyle, home: Option<&VfsPath>) -> Option<(Place, VfsPath)> {
    #[cfg(windows)]
    {
        let path = home?.clone();
        let place = Place {
            kind: PlaceKind::Trash,
            path: LocationPath {
                style,
                root: "Recycle Bin".to_owned(),
                segments: Vec::new(),
            },
            primary: "Recycle Bin".to_owned(),
            secondary: None,
        };
        Some((place, path))
    }
    #[cfg(not(windows))]
    {
        let _ = home;
        let provider = ProviderId::new(crate::engine::PROVIDER_ID);
        let directory = dirs::data_local_dir()?.join("Trash").join("files");
        // The freedesktop Trash is created lazily by desktops; make sure the
        // place has a folder to open, without failing if it cannot.
        let _ = std::fs::create_dir_all(&directory);
        if !directory.is_dir() {
            return None;
        }
        let path = VfsPath::new(provider, directory).ok()?;
        let place = Place::from_parts(
            PlaceKind::Trash,
            LocationPath::from_vfs(&path, style),
            "Trash",
        );
        Some((place, path))
    }
}

/// Opens the first Location once both `roots()` and the Plugin_Runtime are
/// ready (Requirements 2.2, 2.3, 10.10).
pub fn maybe_start(state: &mut AppState) -> Vec<Command> {
    if state.location.is_some() || !state.roots_ready || !state.plugins_ready() {
        return Vec::new();
    }
    // A saved session opens its own tabs instead of Home.
    if state.pending_tabs.is_some() {
        return crate::update::tabs::restore_pending(state);
    }

    let home = state
        .places
        .iter()
        .find(|(place, _)| place.kind == PlaceKind::Home)
        .map(|(_, path)| path.clone());

    match home {
        Some(home) => {
            let fallback = state
                .places
                .iter()
                .find(|(place, _)| place.kind != PlaceKind::Home)
                .map(|(_, path)| path.clone());
            state.startup = Some((home.clone(), fallback));
            go(state, home, NavKind::New)
        }
        None => match state.places.first() {
            Some((_, path)) => {
                let path = path.clone();
                go(state, path, NavKind::New)
            }
            None => Vec::new(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigDir;
    use crate::state::{AppState, PluginPhase};
    use engine_core::{Entry, EntryId};
    use plugin_host::RuntimeConfig;
    use proptest::prelude::*;
    use view_host::PathEdit;

    fn base() -> VfsPath {
        VfsPath::new(
            ProviderId::new(crate::engine::PROVIDER_ID),
            std::env::temp_dir().join("morph-typed/base"),
        )
        .expect("an absolute path")
    }

    /// A Shell with an open Location and the path editor focused, so a
    /// rejection is observable.
    fn shell() -> AppState {
        let root = std::env::temp_dir().join("morph-typed");
        let config = ConfigDir {
            root: root.clone(),
            data_dir: root.join("data"),
            settings_file: root.join("settings.toml"),
            user_plugins: root.join("plugins"),
        };
        let mut state = AppState::new(Vec::new(), config);
        let (runtime, _responses) = plugin_host::Runtime::start(RuntimeConfig::default());
        state.plugin = Some(runtime);
        state.plugin_phase = PluginPhase::Ready;
        state.frame.pane.path_edit = Some(PathEdit {
            text: String::new(),
            error: None,
        });
        let _ = folder::open_location(&mut state, base());
        state
    }

    fn entry(path: &VfsPath, kind: EntryKind) -> Entry {
        Entry {
            id: EntryId::new(path.display()),
            path: path.clone(),
            display_name: "typed".to_owned(),
            kind,
            size: None,
            modified_at: None,
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
            details: Default::default(),
        }
    }

    fn rejection(state: &AppState) -> Option<String> {
        state
            .frame
            .pane
            .path_edit
            .as_ref()
            .and_then(|edit| edit.error.clone())
    }

    #[derive(Debug, Clone, Copy)]
    enum Outcome {
        Directory,
        File,
        Error,
    }

    fn outcome() -> impl Strategy<Value = Outcome> {
        prop_oneof![
            Just(Outcome::Directory),
            Just(Outcome::File),
            Just(Outcome::Error),
        ]
    }

    // Feature: app-shell, Property 2: Typed-path acceptance
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn typed_paths_are_accepted_exactly_for_directory_stats(
            text in prop_oneof![
                Just(String::new()),
                Just("   ".to_owned()),
                (0u16..50).prop_map(|index| format!("typed/{index}")),
                (0u16..50).prop_map(|index| format!("  {index}  ")),
            ],
            outcome in outcome(),
        ) {
            let mut state = shell();
            let before = state.location.clone();
            let trimmed = text.trim().is_empty();

            let commands = typed(&mut state, &text);
            if trimmed {
                prop_assert!(commands.is_empty(), "an empty path issues no Command");
                prop_assert_eq!(state.location.clone(), before);
                prop_assert!(rejection(&state).is_some(), "an empty path is rejected");
                return Ok(());
            }

            let Some(Command::Stat { path, .. }) = commands.into_iter().next() else {
                // A path that could not be built is rejected without a stat.
                prop_assert_eq!(state.location.clone(), before);
                prop_assert!(rejection(&state).is_some());
                return Ok(());
            };

            let result = match outcome {
                Outcome::Directory => Ok(entry(&path, EntryKind::Directory)),
                Outcome::File => Ok(entry(&path, EntryKind::File)),
                Outcome::Error => Err(EngineError::NotFound { path: path.clone() }),
            };
            let _ = typed_replied(&mut state, path.clone(), result);

            if matches!(outcome, Outcome::Directory) {
                prop_assert_eq!(
                    state.location.clone(),
                    Some(path),
                    "a directory stat navigates"
                );
                prop_assert_eq!(rejection(&state), None);
            } else {
                prop_assert_eq!(
                    state.location.clone(),
                    before,
                    "every other outcome stays at the current Location"
                );
                let reason = rejection(&state);
                prop_assert!(
                    reason.as_deref().is_some_and(|reason| !reason.is_empty()),
                    "the rejection carries a reason"
                );
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_bare_drive_letter_is_stat_ed_as_its_root() {
        let mut state = shell();

        let commands = typed(&mut state, "C:");

        let Some(Command::Stat { path, .. }) = commands.into_iter().next() else {
            panic!(
                "a bare drive is stat-ed, not rejected: {:?}",
                rejection(&state)
            );
        };
        assert_eq!(path.as_path(), std::path::Path::new("C:\\"));
        assert_eq!(rejection(&state), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_bare_lowercase_drive_letter_is_the_same_root() {
        let mut state = shell();

        let commands = typed(&mut state, " d: ");

        let Some(Command::Stat { path, .. }) = commands.into_iter().next() else {
            panic!(
                "a bare drive is stat-ed, not rejected: {:?}",
                rejection(&state)
            );
        };
        assert_eq!(path.as_path(), std::path::Path::new("d:\\"));
    }

    #[cfg(windows)]
    #[test]
    fn drive_relative_text_is_still_refused() {
        let mut state = shell();

        let commands = typed(&mut state, "C:foo");

        assert!(commands.is_empty());
        assert_eq!(rejection(&state).as_deref(), Some("This path is not valid"));
    }
}
