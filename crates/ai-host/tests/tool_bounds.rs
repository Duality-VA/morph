//! Property 19: tool path and data bounds are enforced.
//!
//! Feature: ai-panel, Property 19: Tool path and data bounds are enforced
//! **Validates: Requirements 15.8, 15.9, 15.10, 15.12**

use ai_host::tools::read::{
    MAX_FIND_DEPTH, MAX_FIND_RESULTS, MAX_FIND_VISITED, MAX_LIST_ENTRIES, MAX_READ_BYTES,
    ReadRequest, validate,
};
use engine_core::{ProviderId, VfsPath};
use proptest::prelude::*;

fn scope() -> VfsPath {
    VfsPath::new(
        ProviderId::new("local"),
        std::env::temp_dir().join("morph-ai-work"),
    )
    .expect("absolute")
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn every_read_request_carries_its_hard_bound(
        path in "[a-zA-Z0-9_./ -]{0,30}",
        hidden in any::<bool>(),
    ) {
        let list = validate("list_folder", &format!("{{\"path\":{path:?}}}"), &scope(), hidden)
            .expect("a valid listing");
        match list {
            ReadRequest::List { include_hidden, limit, .. } => {
                prop_assert_eq!(include_hidden, hidden);
                prop_assert_eq!(limit, MAX_LIST_ENTRIES);
            }
            other => prop_assert!(false, "expected a list, got {other:?}"),
        }

        let read = validate("read_file", &format!("{{\"path\":{path:?}}}"), &scope(), hidden)
            .expect("a valid read");
        match read {
            ReadRequest::Read { max_bytes, .. } => prop_assert_eq!(max_bytes, MAX_READ_BYTES),
            other => prop_assert!(false, "expected a read, got {other:?}"),
        }

        let find = validate("find", &format!("{{\"path\":{path:?}}}"), &scope(), hidden)
            .expect("a valid find");
        match find {
            ReadRequest::Find { include_hidden, max_depth, max_visited, max_results, .. } => {
                prop_assert_eq!(include_hidden, hidden);
                prop_assert_eq!(max_depth, MAX_FIND_DEPTH);
                prop_assert_eq!(max_visited, MAX_FIND_VISITED);
                prop_assert!((1..=MAX_FIND_RESULTS).contains(&max_results));
            }
            other => prop_assert!(false, "expected a find, got {other:?}"),
        }
    }

    #[test]
    fn an_unparsable_path_is_refused_without_a_request(path in "\\PC{0,20}") {
        let arguments = serde_json::json!({ "path": path }).to_string();
        let result = validate("stat", &arguments, &scope(), false);
        // Any string either resolves inside the provider or is a typed error;
        // it never panics or produces a foreign-provider path.
        match result {
            Ok(ReadRequest::Stat { path }) => {
                let expected = scope();
                prop_assert_eq!(path.provider(), expected.provider());
            }
            Ok(other) => prop_assert!(false, "unexpected request {other:?}"),
            Err(_) => {}
        }
    }
}
