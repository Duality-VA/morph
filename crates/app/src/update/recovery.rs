//! Deleted-Location recovery (Requirement 7).
//!
//! When a listing of the Location fails with `NotFound`, the Shell walks up
//! with `stat` on the Async_Runtime to the nearest ancestor that is a folder,
//! moves there as a new History entry and raises one notification naming the
//! folder that disappeared.

use engine_core::{EngineError, Entry, EntryKind, VfsPath};
use view_host::frame::notify::NotificationSpec;
use view_host::{HostUpdate, NavKind};
use view_model::tokens::Tone;

use crate::command::{Command, StatIntent};
use crate::state::AppState;
use crate::update::apply_host_update;
use crate::update::navigation;

/// The ancestors of `path`, deepest first, excluding `path` itself.
#[must_use]
pub fn ancestors(path: &VfsPath) -> Vec<VfsPath> {
    let mut result = Vec::new();
    let mut current = path.parent();
    while let Some(candidate) = current {
        current = candidate.parent();
        result.push(candidate);
    }
    result
}

/// The deepest ancestor of `path` for which `is_directory` holds.
///
/// The Shell applies the same order with `stat` on the Async_Runtime: the
/// first candidate the engine reports as a folder is the recovery target
/// (Requirement 7.2).
#[must_use]
pub fn nearest_directory(
    path: &VfsPath,
    mut is_directory: impl FnMut(&VfsPath) -> bool,
) -> Option<VfsPath> {
    ancestors(path)
        .into_iter()
        .find(|candidate| is_directory(candidate))
}

/// Starts recovery from `missing`: the notification, then the first `stat`.
pub fn start(state: &mut AppState, missing: VfsPath) -> Vec<Command> {
    state.listing.loading = false;

    let spec = NotificationSpec {
        text: format!("{} no longer exists", missing.display()),
        tone: Tone::Warning,
        details: Vec::new(),
        raised_at: state.now,
    };
    let mut commands = apply_host_update(state, HostUpdate::Notify(spec));

    match ancestors(&missing).into_iter().next() {
        Some(parent) => commands.push(Command::Stat {
            path: parent,
            intent: StatIntent::Recovery { missing },
        }),
        None => {
            // A root has no ancestor to move to, so the cannot-open state is
            // all that is left.
            state
                .view_area
                .set_listing(view_host::view_area::model::ListingPhase::Failed(
                    EngineError::NotFound { path: missing },
                ));
        }
    }
    commands
}

/// Answers one recovery `stat`: either move to the candidate or keep walking
/// up (Requirement 7.2).
pub fn stat_replied(
    state: &mut AppState,
    candidate: VfsPath,
    missing: VfsPath,
    result: engine_core::Result<Entry>,
) -> Vec<Command> {
    match result {
        Ok(entry) if entry.kind == EntryKind::Directory => {
            navigation::go(state, candidate, NavKind::New)
        }
        _ => match next_candidate(&missing, &candidate) {
            Some(next) => vec![Command::Stat {
                path: next,
                intent: StatIntent::Recovery { missing },
            }],
            None => Vec::new(),
        },
    }
}

/// The deepest ancestor of `missing` that is still shallower than `failed`.
fn next_candidate(missing: &VfsPath, failed: &VfsPath) -> Option<VfsPath> {
    let chain = ancestors(missing);
    let failed_at = chain.iter().position(|candidate| candidate == failed)?;
    nearest_directory(missing, |candidate| {
        chain
            .iter()
            .skip(failed_at + 1)
            .any(|shallower| shallower == candidate)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::ProviderId;
    use proptest::prelude::*;

    fn location(depth: usize) -> VfsPath {
        let mut path = std::env::temp_dir();
        for index in 0..depth {
            path.push(format!("level{index}"));
        }
        VfsPath::new(ProviderId::new("test"), path).expect("absolute path")
    }

    #[test]
    fn the_deepest_existing_ancestor_wins() {
        let path = location(4);
        let chain = ancestors(&path);
        let parent = chain[0].clone();
        let second = chain[1].clone();

        let mut existing = vec![parent.clone(), chain[4].clone()];
        existing.push(path.clone());

        assert_eq!(
            nearest_directory(&path, |candidate| existing.contains(candidate)),
            Some(parent)
        );
        assert_eq!(
            nearest_directory(&path, |candidate| candidate == &second),
            Some(second)
        );
        assert_eq!(nearest_directory(&path, |_| false), None);
    }

    #[test]
    fn the_location_itself_is_not_a_candidate() {
        let path = location(3);

        assert_eq!(
            nearest_directory(&path, |candidate| candidate == &path),
            None
        );
    }

    // Feature: app-shell, Property 3: Nearest existing directory ancestor
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn the_target_is_the_deepest_flagged_ancestor(flags in prop::collection::vec(any::<bool>(), 1..8)) {
            let path = location(3);
            let chain = ancestors(&path);
            let flags: Vec<bool> = chain.iter().enumerate().map(|(index, _)| {
                flags.get(index).copied().unwrap_or(false)
            }).collect();

            let expected = chain
                .iter()
                .enumerate()
                .find(|(index, _)| flags[*index])
                .map(|(_, candidate)| candidate.clone());

            let actual = nearest_directory(&path, |candidate| {
                chain
                    .iter()
                    .position(|entry| entry == candidate)
                    .is_some_and(|index| flags[index])
            });

            prop_assert_eq!(actual, expected);
        }
    }
}
