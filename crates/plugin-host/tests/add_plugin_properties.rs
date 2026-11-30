//! Property test for the runtime duplicate policy (`plugin.md` §13).
//!
//! Property 36: the decision depends only on where an existing plugin came
//! from and its status. Startup plugins are never replaceable; a runtime-added
//! plugin is replaceable only while its status is `Failed`.

use plugin_host::{LoadStatus, TestDuplicate, TestOrigin, test_duplicate_decision};
use proptest::prelude::*;

#[derive(Clone, Copy, Debug)]
enum StatusCase {
    Loading,
    Loaded,
    Failed,
    Stopped,
}

impl StatusCase {
    fn status(self) -> LoadStatus {
        match self {
            Self::Loading => LoadStatus::Loading,
            Self::Loaded => LoadStatus::Loaded,
            Self::Failed => LoadStatus::Failed {
                reason: "load failed".to_owned(),
            },
            Self::Stopped => LoadStatus::Stopped,
        }
    }
}

fn status_case() -> impl Strategy<Value = StatusCase> {
    prop_oneof![
        Just(StatusCase::Loading),
        Just(StatusCase::Loaded),
        Just(StatusCase::Failed),
        Just(StatusCase::Stopped),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    // Feature: ai-panel, Property 36: Runtime duplicate policy follows plugin origin and status
    #[test]
    fn duplicate_policy_follows_origin_and_status(
        existing in proptest::option::of((
            prop_oneof![Just(TestOrigin::Startup), Just(TestOrigin::Runtime)],
            status_case(),
        )),
    ) {
        let existing = existing.map(|(origin, status)| (origin, status.status()));
        let reference = existing
            .as_ref()
            .map(|(origin, status)| (*origin, status));
        let expected = match reference {
            None => TestDuplicate::Accept,
            Some((TestOrigin::Startup, _)) => TestDuplicate::Reject,
            Some((TestOrigin::Runtime, LoadStatus::Failed { .. })) => TestDuplicate::Replace,
            Some((TestOrigin::Runtime, _)) => TestDuplicate::Reject,
        };

        prop_assert_eq!(test_duplicate_decision(reference), expected);
        // The decision is total: asking twice returns the same answer.
        prop_assert_eq!(test_duplicate_decision(reference), expected);
    }
}
