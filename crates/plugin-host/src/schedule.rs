//! Worker-side render pacing (design S1, S2).
//!
//! The Runtime has no timer, so the worker parks a `Render` that is not due and
//! supersedes an older parked one when a newer arrives. This module holds the
//! pure decisions, so they can be tested with a fake clock.

use std::time::{Duration, Instant};

/// The minimum spacing between two `render` call starts for one instance.
pub(crate) const RENDER_SPACING: Duration = Duration::from_millis(100);

/// When a Render for one instance becomes due.
pub(crate) fn due_at(last_start: Option<Instant>, spacing: Duration, now: Instant) -> Instant {
    match last_start {
        Some(start) => start + spacing,
        None => now,
    }
}

/// Whether a Render may start now.
pub(crate) fn is_due(last_start: Option<Instant>, spacing: Duration, now: Instant) -> bool {
    now >= due_at(last_start, spacing, now)
}

/// The spacing for this worker: the constant, or the test override.
pub(crate) fn spacing(override_spacing: Option<Duration>) -> Duration {
    override_spacing.unwrap_or(RENDER_SPACING)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn the_first_render_is_due_at_once() {
        let now = Instant::now();
        assert!(is_due(None, RENDER_SPACING, now));
        assert_eq!(due_at(None, RENDER_SPACING, now), now);
    }

    #[test]
    fn a_second_render_waits_for_the_spacing() {
        let now = Instant::now();
        assert!(!is_due(Some(now), RENDER_SPACING, now));
        assert!(is_due(Some(now), RENDER_SPACING, now + RENDER_SPACING));
    }

    // Feature: plugin-render-actions-scrapers, Property 11: Render pacing keeps the rate
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn render_starts_stay_at_least_the_spacing_apart(
            gaps in proptest::collection::vec(0_u64..250, 1..20),
            spacing_ms in 10_u64..200,
        ) {
            let spacing = Duration::from_millis(spacing_ms);
            let mut now = Instant::now();
            let mut last: Option<Instant> = None;
            for gap in gaps {
                now += Duration::from_millis(gap);
                let due = due_at(last, spacing, now);
                let start = now.max(due);
                if let Some(previous) = last {
                    prop_assert!(start.duration_since(previous) >= spacing);
                }
                last = Some(start);
            }
        }
    }
}
