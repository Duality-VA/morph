//! Debounce timing for one watch.
//!
//! Every duration a watch uses is derived here, once, from the request
//! (`WatchOptions::debounce_ms`) and the provider's [`LocalFsConfig`]. The
//! arithmetic uses `std::time` only: a watch runs on its own thread, never on
//! tokio's timer, so no runtime configuration can make it panic.

use std::time::Duration;

use crate::provider::LocalFsConfig;

/// Smallest effective debounce. `Some(0)` through `Some(9)` all become this,
/// because a zero-length window would flush before a burst has arrived.
pub(crate) const DEBOUNCE_MIN: Duration = Duration::from_millis(10);

/// The debounce a watch uses: the request (or the configured default) clamped
/// to `DEBOUNCE_MIN ..= max(watch_debounce_max, DEBOUNCE_MIN)`.
///
/// - `None` uses `watch_debounce_default` (100 ms by default).
/// - A value below the minimum, including `Some(0)`, becomes the minimum.
/// - A value above the maximum, including `Some(u64::MAX)`, becomes the
///   maximum. `Duration::from_millis` cannot overflow, so no value panics.
/// - The result is monotone: a larger request never yields a smaller debounce.
pub(crate) fn effective_debounce(requested_ms: Option<u64>, config: &LocalFsConfig) -> Duration {
    let max = config.watch_debounce_max.max(DEBOUNCE_MIN);
    let wanted = requested_ms.map_or(config.watch_debounce_default, Duration::from_millis);
    wanted.clamp(DEBOUNCE_MIN, max)
}

/// The four durations one watch uses, fixed when the watch opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WatchTiming {
    /// Quiet period that closes a window. Also the retry interval for a
    /// pending `RescanRequired`.
    pub(crate) debounce: Duration,
    /// Upper bound on how long a window stays open: ten times `debounce`.
    pub(crate) max_latency: Duration,
    /// How long an unpaired `MovedFrom` may wait for its partner across a
    /// cap-forced flush: one `debounce`.
    pub(crate) pair_grace: Duration,
    /// Interval between two liveness probes.
    pub(crate) liveness: Duration,
}

impl WatchTiming {
    /// Builds the timing for one watch.
    ///
    /// `max_latency` is `debounce × 10`, computed with `saturating_mul` so no
    /// input can overflow or panic.
    pub(crate) fn new(requested_ms: Option<u64>, config: &LocalFsConfig) -> Self {
        let debounce = effective_debounce(requested_ms, config);
        Self {
            debounce,
            max_latency: debounce.saturating_mul(10),
            pair_grace: debounce,
            liveness: config.watch_liveness_interval,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn defaults() -> LocalFsConfig {
        LocalFsConfig::default()
    }

    #[test]
    fn the_default_request_uses_the_configured_default() {
        assert_eq!(
            effective_debounce(None, &defaults()),
            Duration::from_millis(100)
        );
    }

    #[test]
    fn values_below_the_minimum_become_ten_milliseconds() {
        for requested in [Some(0), Some(1), Some(9)] {
            assert_eq!(
                effective_debounce(requested, &defaults()),
                Duration::from_millis(10),
                "{requested:?}"
            );
        }
    }

    #[test]
    fn the_boundaries_and_the_middle_are_kept_exactly() {
        assert_eq!(
            effective_debounce(Some(10), &defaults()),
            Duration::from_millis(10)
        );
        assert_eq!(
            effective_debounce(Some(250), &defaults()),
            Duration::from_millis(250)
        );
    }

    #[test]
    fn values_above_the_maximum_are_clamped() {
        for requested in [Some(2000), Some(2001), Some(u64::MAX)] {
            assert_eq!(
                effective_debounce(requested, &defaults()),
                Duration::from_secs(2),
                "{requested:?}"
            );
        }
    }

    /// Requirement 4.2: the upper bound is `max(watch_debounce_max, 10 ms)`,
    /// so a configured maximum below the minimum does not lower the minimum.
    #[test]
    fn a_maximum_below_the_minimum_uses_the_minimum() {
        let config = LocalFsConfig {
            watch_debounce_max: Duration::from_millis(5),
            ..LocalFsConfig::default()
        };
        assert_eq!(
            effective_debounce(Some(1000), &config),
            Duration::from_millis(10)
        );
        assert_eq!(
            effective_debounce(Some(0), &config),
            Duration::from_millis(10)
        );
    }

    /// `Some(u64::MAX)` must not panic inside `from_millis` or in the
    /// arithmetic that derives `max_latency`.
    #[test]
    fn timing_from_the_largest_request_does_not_panic() {
        let timing = WatchTiming::new(Some(u64::MAX), &defaults());
        assert_eq!(timing.debounce, Duration::from_secs(2));
        assert_eq!(timing.max_latency, Duration::from_secs(20));
        assert_eq!(timing.pair_grace, Duration::from_secs(2));
        assert_eq!(timing.liveness, Duration::from_secs(2));
    }

    // Property 7: Debounce clamp
    // **Validates: Requirements 4.2, 4.3, 4.4, 4.5, 4.13**
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn debounce_is_clamped_and_monotone(
            requested in proptest::option::of(any::<u64>()),
            other in proptest::option::of(any::<u64>()),
        ) {
            let config = defaults();
            let min = DEBOUNCE_MIN;
            let max = config.watch_debounce_max.max(min);
            let got = effective_debounce(requested, &config);

            prop_assert!(got >= min && got <= max, "{requested:?} -> {got:?}");

            match requested {
                None => prop_assert_eq!(got, config.watch_debounce_default),
                Some(ms) => {
                    let wanted = Duration::from_millis(ms);
                    if wanted >= min && wanted <= max {
                        prop_assert_eq!(got, wanted);
                    }
                }
            }

            // Monotone: a larger request never yields a smaller debounce.
            if let (Some(a), Some(b)) = (requested, other)
                && a <= b
            {
                prop_assert!(
                    effective_debounce(Some(a), &config) <= effective_debounce(Some(b), &config)
                );
            }
        }
    }
}
