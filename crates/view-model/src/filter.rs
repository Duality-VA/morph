//! The host-owned name filter.

fn lowercase(input: &str) -> String {
    input.chars().flat_map(char::to_lowercase).collect()
}

/// Whether `name` passes the path-bar filter `query`.
///
/// The query is trimmed; an empty trimmed query matches everything. Case folding is
/// per character, so Greek final sigma and other context-sensitive forms behave
/// predictably.
pub fn name_matches(name: &str, query: &str) -> bool {
    let query = query.trim();
    if query.is_empty() {
        return true;
    }

    lowercase(name).contains(&lowercase(query))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn empty_and_whitespace_queries_match_everything() {
        for query in ["", " ", "\t\n"] {
            assert!(name_matches("anything", query), "{query:?}");
        }
    }

    #[test]
    fn matching_is_trimmed_and_case_insensitive() {
        assert!(name_matches("Readme.md", " read "));
        assert!(name_matches("Readme.md", "readme"));
        assert!(name_matches("Readme.md", "ME.M"));
        assert!(!name_matches("Readme.md", "readme.txt"));
    }

    #[test]
    fn greek_final_sigma_does_not_change_the_match() {
        assert!(name_matches("ΑΣ", "Σ"));
        assert!(name_matches("ΑΣ", "σ"));
        assert!(!name_matches("ΑΣ", "ς"));
    }

    // Feature: view-frame, Property 14: Name filter is empty-inclusive, narrowing and context-free
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn empty_queries_match(name in any::<String>()) {
            prop_assert!(name_matches(&name, ""));
            prop_assert!(name_matches(&name, " \t\n"));
        }

        #[test]
        fn extending_a_query_never_adds_matches(
            name in any::<String>(),
            base in any::<String>(),
            extra in any::<String>(),
        ) {
            let base = base.trim();
            prop_assume!(!base.is_empty());

            let extended = format!("{base}{extra}");
            if !name_matches(&name, base) {
                prop_assert!(!name_matches(&name, &extended));
            }
        }

        #[test]
        fn surrounding_text_keeps_a_match(
            prefix in any::<String>(),
            name in any::<String>(),
            query in any::<String>(),
            suffix in any::<String>(),
        ) {
            if name_matches(&name, &query) {
                let padded = format!("{prefix}{name}{suffix}");
                prop_assert!(name_matches(&padded, &query));
            }
        }
    }
}
