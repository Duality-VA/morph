//! Property 1: tool schemas and requests serialize deterministically.
//!
//! Feature: ai-panel, Property 1: Tool schemas and requests serialize
//! deterministically
//! **Validates: Requirements 2.10, 15.1**

use ai_host::tools::{
    FindArgs, FindKind, ListFolderArgs, ProposePlanArgs, ReadFileArgs, StatArgs, canonical_schema,
    plan::PlanOperationArgs,
};
use proptest::prelude::*;
use serde_json::Value;

fn path() -> impl Strategy<Value = String> {
    "[a-zA-Z0-9_./ -]{0,20}"
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn a_schema_is_equal_on_every_call(_seed in any::<u32>()) {
        prop_assert_eq!(canonical_schema::<FindArgs>(), canonical_schema::<FindArgs>());
        prop_assert_eq!(canonical_schema::<StatArgs>(), canonical_schema::<StatArgs>());
        prop_assert_eq!(canonical_schema::<ReadFileArgs>(), canonical_schema::<ReadFileArgs>());
        prop_assert_eq!(canonical_schema::<ListFolderArgs>(), canonical_schema::<ListFolderArgs>());
        prop_assert_eq!(canonical_schema::<ProposePlanArgs>(), canonical_schema::<ProposePlanArgs>());
    }

    #[test]
    fn object_keys_are_sorted_recursively(_seed in any::<u32>()) {
        let bytes = canonical_schema::<FindArgs>();
        let value: Value = serde_json::from_slice(&bytes).expect("schema JSON");
        assert_sorted(&value);
    }

    #[test]
    fn typed_arguments_round_trip(
        path in path(),
        name in prop::option::of("[a-z]{0,10}"),
        min in prop::option::of(any::<u64>()),
        max in prop::option::of(any::<u64>()),
        kind in prop_oneof![Just(FindKind::File), Just(FindKind::Folder), Just(FindKind::Any)],
    ) {
        let args = FindArgs {
            path: (!path.is_empty()).then_some(path),
            name,
            extension: None,
            min_size: min,
            max_size: max,
            modified_after: None,
            modified_before: None,
            kind,
            max_depth: None,
            sort: None,
            descending: false,
            limit: None,
            label: None,
        };
        let json = serde_json::to_string(&args).expect("serialize");
        let again = serde_json::to_string(&args).expect("serialize again");
        prop_assert_eq!(&json, &again);
        let decoded: FindArgs = serde_json::from_str(&json).expect("deserialize");
        prop_assert_eq!(decoded, args);
    }

    #[test]
    fn a_plan_operation_round_trips(index in 0u8..200) {
        let args = PlanOperationArgs::Trash {
            source: format!("f{index}"),
        };
        let json = serde_json::to_string(&args).expect("serialize");
        let decoded: PlanOperationArgs = serde_json::from_str(&json).expect("deserialize");
        prop_assert_eq!(decoded, args);
    }
}

fn assert_sorted(value: &Value) {
    match value {
        Value::Object(map) => {
            let keys: Vec<&String> = map.keys().collect();
            let mut sorted = keys.clone();
            sorted.sort();
            assert_eq!(keys, sorted);
            for value in map.values() {
                assert_sorted(value);
            }
        }
        Value::Array(values) => values.iter().for_each(assert_sorted),
        _ => {}
    }
}
