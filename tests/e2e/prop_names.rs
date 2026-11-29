//! Property 11: the prefilled New-folder name never collides (task 16.9).
//!
//! Optional: the required example tests of task 16.10 cover Requirements 18.1
//! and 18.3 too.
//!
//! **Validates: Requirements 18.1, 18.3**

use morph::update::names;
use proptest::prelude::*;
use view_host::LocationPath;

/// The comparison the shell uses on this host, so a case-insensitive platform
/// compares names the way the dialog does.
fn key(name: &str) -> String {
    match LocationPath::host_style() {
        view_host::PathStyle::Unix => name.to_owned(),
        view_host::PathStyle::Windows => name.chars().flat_map(char::to_lowercase).collect(),
    }
}

fn index_of(name: &str) -> u64 {
    if name == "New folder" {
        return 1;
    }
    name.strip_prefix("New folder (")
        .and_then(|rest| rest.strip_suffix(')'))
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(1)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    // Feature: app-shell, Property 11: The prefilled New-folder name never collides
    #[test]
    fn the_prefill_is_the_first_free_name(
        existing in prop::collection::vec("[a-zA-Z0-9 ()._-]{1,16}", 0..8),
    ) {
        let candidates = names::candidates(existing.clone());
        prop_assert_eq!(candidates.len(), names::ATTEMPTS as usize);

        let first = &candidates[0];
        let taken: std::collections::HashSet<String> =
            existing.iter().map(|name| key(name)).collect();
        prop_assert!(
            !taken.contains(&key(first)),
            "the prefilled name {first:?} collides with {existing:?}"
        );

        // Every earlier member of the sequence is taken, so the prefill is the
        // first free one, not merely a free one.
        let start = index_of(first);
        for number in 1..start {
            let earlier = names::name(number);
            prop_assert!(
                taken.contains(&key(&earlier)),
                "{earlier:?} is free but {first:?} was chosen from {existing:?}"
            );
        }

        // The retry sequence is consecutive.
        for pair in candidates.windows(2) {
            prop_assert_eq!(index_of(&pair[1]), index_of(&pair[0]) + 1);
        }
    }
}
