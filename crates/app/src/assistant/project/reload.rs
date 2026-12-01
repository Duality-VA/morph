//! The Draft_Reload window (Requirement 17.5, PD-13).
//!
//! A reload starts at most once per 250 ms. When a request arrives inside the
//! window, it is delayed to the window's end, so a burst of edits folds into
//! one reload that uses the newest Draft.

use std::time::{Duration, Instant};

/// The shortest time between two reload starts.
pub const WINDOW: Duration = Duration::from_millis(250);

/// How long to wait before a reload requested at `now` may start.
pub fn delay(last_started: Option<Instant>, now: Instant) -> Duration {
    match last_started {
        Some(last) if now.saturating_duration_since(last) < WINDOW => {
            WINDOW - now.saturating_duration_since(last)
        }
        _ => Duration::ZERO,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn the_first_request_starts_at_once() {
        assert_eq!(delay(None, Instant::now()), Duration::ZERO);
    }

    #[test]
    fn a_request_inside_the_window_waits_for_its_end() {
        let now = Instant::now();
        let last = now - Duration::from_millis(100);
        assert_eq!(delay(Some(last), now), Duration::from_millis(150));
    }

    #[test]
    fn a_request_after_the_window_starts_at_once() {
        let now = Instant::now();
        let last = now - Duration::from_millis(400);
        assert_eq!(delay(Some(last), now), Duration::ZERO);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        // Feature: plugin-mode, Property 30: A Draft_Reload burst runs one reload
        #[test]
        fn waiting_the_delay_reaches_the_window(
            elapsed in 0u64..250,
        ) {
            let now = Instant::now();
            let last = now - Duration::from_millis(elapsed);
            let wait = delay(Some(last), now);
            prop_assert!(last + Duration::from_millis(elapsed) + wait >= last + WINDOW);
            prop_assert!(wait <= WINDOW);
        }
    }
}
