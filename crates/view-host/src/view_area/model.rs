//! The pure view-area model: listing phase, active view and state resolution.

use std::time::{Duration, Instant};

use engine_core::error::EngineError;

use crate::frame::state::PluginRef;
use crate::wording;

/// How long a pending listing stays blank before the loading indicator shows.
pub const LOADING_DELAY: Duration = Duration::from_millis(150);

/// Where the listing of the current location stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListingPhase {
    /// No page of the location yet, with the time the request started.
    Pending {
        /// When the request started.
        since: Instant,
    },
    /// At least one page arrived and more are coming.
    Partial,
    /// Every page has arrived.
    Complete,
    /// The listing failed with an engine error.
    Failed(EngineError),
}

/// What the active view can show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveView {
    /// The active view is ready or has no definition yet.
    Ready,
    /// The active view failed.
    Failed(ViewFailure),
    /// No view is available for the location.
    NoViews {
        /// The plugin directory, when the application knows it.
        plugin_dir: Option<String>,
    },
}

/// A failed active view, as the view-failed card shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewFailure {
    /// The plugin's opaque id.
    pub plugin: PluginRef,
    /// The plugin's display name.
    pub plugin_name: String,
    /// The view's title.
    pub view_title: String,
    /// The reason, shown cut to one line and at most 200 characters.
    pub reason: String,
}

/// The plugin and view a Definition came from.
///
/// The View_Area keeps this only so a Definition that breaches a limit can
/// fail with the identity its card and Retry button need (Requirements 11.1
/// and 11.2): the plugin's name on the card and the plugin to retry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewSource {
    /// The plugin's opaque id.
    pub plugin: PluginRef,
    /// The plugin's display name.
    pub plugin_name: String,
    /// The view's title.
    pub view_title: String,
}

/// The value a pure function resolves from the view-area model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewAreaState<'a> {
    /// Only the view-area background.
    Blank,
    /// A centred loading indicator.
    Loading,
    /// The folder is empty.
    Empty,
    /// No visible entry matches the trimmed filter.
    NoMatches {
        /// The trimmed filter text.
        filter: &'a str,
    },
    /// The listing failed.
    CannotOpen {
        /// The sentence for the listing's error.
        message: &'static str,
    },
    /// The active view failed.
    ViewFailed(&'a ViewFailure),
    /// No view is available for the folder.
    NoViews {
        /// The plugin directory, when known.
        plugin_dir: Option<&'a str>,
    },
    /// The view's content.
    Content {
        /// Whether more listing pages are still coming.
        more_pages: bool,
    },
}

/// Resolves the view-area state, checking the rules in their fixed order.
///
/// `visible` and `filter` come from the frame so the view area and the status
/// bar never disagree about the count. `saturating_duration_since` keeps the
/// function total when `now` precedes the listing's start instant.
pub fn resolve<'a>(
    listing: &'a ListingPhase,
    view: &'a ActiveView,
    visible: u64,
    filter: &'a str,
    now: Instant,
) -> ViewAreaState<'a> {
    match listing {
        ListingPhase::Failed(error) => {
            return ViewAreaState::CannotOpen {
                message: wording::cannot_open(error),
            };
        }
        ListingPhase::Pending { since } => {
            return if now.saturating_duration_since(*since) < LOADING_DELAY {
                ViewAreaState::Blank
            } else {
                ViewAreaState::Loading
            };
        }
        ListingPhase::Partial | ListingPhase::Complete => {}
    }

    match view {
        ActiveView::Failed(failure) => return ViewAreaState::ViewFailed(failure),
        ActiveView::NoViews { plugin_dir } => {
            return ViewAreaState::NoViews {
                plugin_dir: plugin_dir.as_deref(),
            };
        }
        ActiveView::Ready => {}
    }

    let filter = filter.trim();
    if matches!(listing, ListingPhase::Complete) && visible == 0 {
        return if filter.is_empty() {
            ViewAreaState::Empty
        } else {
            ViewAreaState::NoMatches { filter }
        };
    }

    ViewAreaState::Content {
        more_pages: matches!(listing, ListingPhase::Partial),
    }
}

/// Cuts `text` at its first line break, then at `max` characters.
///
/// The cut never splits a multi-byte character and appends `…` whenever
/// something was removed.
pub fn first_line_capped(text: &str, max: usize) -> String {
    let first_line = text
        .find(['\n', '\r'])
        .map_or(text, |index| match text.get(..index) {
            Some(line) => line,
            None => text,
        });
    let line_was_cut = first_line.len() != text.len();

    let mut kept = String::new();
    let mut characters_cut = false;
    for (count, character) in first_line.chars().enumerate() {
        if count >= max {
            characters_cut = true;
            break;
        }
        kept.push(character);
    }

    if line_was_cut || characters_cut {
        kept.push('…');
    }

    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::error::IoKind;

    fn failure() -> ViewFailure {
        ViewFailure {
            plugin: PluginRef::new("notes"),
            plugin_name: "Notes".to_owned(),
            view_title: "All notes".to_owned(),
            reason: "boom".to_owned(),
        }
    }

    fn at(millis: u64) -> Instant {
        Instant::now() + Duration::from_millis(millis)
    }

    #[test]
    fn one_example_per_state() {
        let now = Instant::now();
        let pending = ListingPhase::Pending { since: now };
        let ready = ActiveView::Ready;

        assert_eq!(
            resolve(
                &ListingPhase::Failed(EngineError::Cancelled),
                &ready,
                3,
                "",
                now
            ),
            ViewAreaState::CannotOpen {
                message: "Opening this folder was cancelled"
            }
        );
        assert_eq!(resolve(&pending, &ready, 3, "", now), ViewAreaState::Blank);
        assert_eq!(
            resolve(&pending, &ready, 3, "", at(150)),
            ViewAreaState::Loading
        );

        let failure = failure();
        assert_eq!(
            resolve(
                &ListingPhase::Complete,
                &ActiveView::Failed(failure.clone()),
                4,
                "",
                now
            ),
            ViewAreaState::ViewFailed(&failure)
        );
        assert_eq!(
            resolve(
                &ListingPhase::Complete,
                &ActiveView::NoViews { plugin_dir: None },
                0,
                "",
                now
            ),
            ViewAreaState::NoViews { plugin_dir: None }
        );
        assert_eq!(
            resolve(&ListingPhase::Complete, &ready, 0, "", now),
            ViewAreaState::Empty
        );
        assert_eq!(
            resolve(&ListingPhase::Complete, &ready, 0, "  txt  ", now),
            ViewAreaState::NoMatches { filter: "txt" }
        );
        assert_eq!(
            resolve(&ListingPhase::Complete, &ready, 2, "", now),
            ViewAreaState::Content { more_pages: false }
        );
        assert_eq!(
            resolve(&ListingPhase::Partial, &ready, 0, "", now),
            ViewAreaState::Content { more_pages: true }
        );
    }

    #[test]
    fn priority_pairs() {
        let now = Instant::now();
        let failure = failure();

        // A listing error explains everything.
        assert!(matches!(
            resolve(
                &ListingPhase::Failed(EngineError::io(IoKind::Other, "m")),
                &ActiveView::Failed(failure.clone()),
                0,
                "x",
                now
            ),
            ViewAreaState::CannotOpen { .. }
        ));

        // A broken view is visible even in an empty folder.
        assert!(matches!(
            resolve(
                &ListingPhase::Complete,
                &ActiveView::Failed(failure),
                0,
                "",
                now
            ),
            ViewAreaState::ViewFailed(_)
        ));

        // A partial listing with no entries still shows content.
        assert_eq!(
            resolve(&ListingPhase::Partial, &ActiveView::Ready, 0, "", now),
            ViewAreaState::Content { more_pages: true }
        );

        // And a complete listing with entries but a filter shows content.
        assert_eq!(
            resolve(
                &ListingPhase::Complete,
                &ActiveView::Ready,
                2,
                "filter",
                now
            ),
            ViewAreaState::Content { more_pages: false }
        );
    }

    #[test]
    fn threshold_is_exactly_150_ms() {
        let now = Instant::now();
        let pending = ListingPhase::Pending { since: now };

        assert_eq!(
            resolve(&pending, &ActiveView::Ready, 0, "", now),
            ViewAreaState::Blank
        );
        assert_eq!(
            resolve(
                &pending,
                &ActiveView::Ready,
                0,
                "",
                now + Duration::from_millis(149)
            ),
            ViewAreaState::Blank
        );
        assert_eq!(
            resolve(
                &pending,
                &ActiveView::Ready,
                0,
                "",
                now + Duration::from_millis(150)
            ),
            ViewAreaState::Loading
        );
    }

    #[test]
    fn first_line_capped_cuts_lines_characters_and_multibyte_text() {
        assert_eq!(first_line_capped("short", 200), "short");
        assert_eq!(first_line_capped("first\nsecond", 200), "first…");
        assert_eq!(first_line_capped("first\r\nsecond", 200), "first…");
        assert_eq!(
            first_line_capped(&"a".repeat(201), 200),
            "a".repeat(200) + "…"
        );
        assert_eq!(first_line_capped("ééééé", 2), "éé…");
        assert_eq!(first_line_capped("ééééé", 200), "ééééé");
        assert_eq!(first_line_capped("", 200), "");
    }

    // Feature: view-primitives, Property 1: View-area resolution order and threshold
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(100))]

        #[test]
        fn resolution_order_and_threshold(
            phase in 0usize..4,
            view in 0usize..3,
            visible in 0u64..5,
            filter in "[ \t]{0,2}[a-z]{0,4}[ \t]{0,2}",
            elapsed in 0u64..400,
        ) {
            let now = Instant::now();
            let listing = match phase {
                0 => ListingPhase::Pending { since: now },
                1 => ListingPhase::Partial,
                2 => ListingPhase::Complete,
                _ => ListingPhase::Failed(EngineError::Cancelled),
            };
            let failure = failure();
            let active = match view {
                0 => ActiveView::Ready,
                1 => ActiveView::Failed(failure.clone()),
                _ => ActiveView::NoViews { plugin_dir: None },
            };
            let now = now + Duration::from_millis(elapsed);
            let resolved = resolve(&listing, &active, visible, &filter, now);

            if matches!(listing, ListingPhase::Failed(_)) {
                assert!(matches!(resolved, ViewAreaState::CannotOpen { .. }));
            } else if let ListingPhase::Pending { since } = listing {
                let expected_loading =
                    now.saturating_duration_since(since) >= LOADING_DELAY;
                assert_eq!(
                    matches!(resolved, ViewAreaState::Loading),
                    expected_loading
                );
                assert_ne!(matches!(resolved, ViewAreaState::Blank), expected_loading);
            } else if matches!(active, ActiveView::Failed(_)) {
                assert!(matches!(resolved, ViewAreaState::ViewFailed(_)));
            } else if matches!(active, ActiveView::NoViews { .. }) {
                assert!(matches!(resolved, ViewAreaState::NoViews { .. }));
            } else {
                let trimmed = filter.trim();
                let is_complete = matches!(listing, ListingPhase::Complete);
                if is_complete && visible == 0 {
                    if trimmed.is_empty() {
                        proptest::prop_assert_eq!(resolved.clone(), ViewAreaState::Empty);
                    } else {
                        proptest::prop_assert_eq!(
                            resolved.clone(),
                            ViewAreaState::NoMatches { filter: trimmed }
                        );
                    }
                } else {
                    proptest::prop_assert_eq!(
                        resolved.clone(),
                        ViewAreaState::Content {
                            more_pages: matches!(listing, ListingPhase::Partial)
                        }
                    );
                }
                assert!(
                    is_complete
                        || !matches!(
                            resolved,
                            ViewAreaState::Empty | ViewAreaState::NoMatches { .. }
                        )
                );
            }
        }
    }
}
