//! Property 1: tool schemas and requests serialize deterministically.
//!
//! Feature: ai-panel, Property 1: Tool schemas and requests serialize
//! deterministically
//! **Validates: Requirements 2.10, 15.1**

use ai_host::tools::{
    DiskSpaceArgs, FindArgs, FindKind, GroupBy, ListFolderArgs, ProposePlanArgs, ReadFileArgs,
    SearchTextArgs, SortBy, StatArgs, SummarizeArgs, canonical_schema,
    plan::PlanOperationArgs,
    plugin::{PluginFileArgs, PluginViewArgs, ProposePluginArgs},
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
        prop_assert_eq!(canonical_schema::<SummarizeArgs>(), canonical_schema::<SummarizeArgs>());
        prop_assert_eq!(canonical_schema::<SearchTextArgs>(), canonical_schema::<SearchTextArgs>());
        prop_assert_eq!(canonical_schema::<DiskSpaceArgs>(), canonical_schema::<DiskSpaceArgs>());
    }

    #[test]
    fn object_keys_are_sorted_recursively(_seed in any::<u32>()) {
        for bytes in [
            canonical_schema::<FindArgs>(),
            canonical_schema::<SummarizeArgs>(),
            canonical_schema::<SearchTextArgs>(),
            canonical_schema::<DiskSpaceArgs>(),
            canonical_schema::<ListFolderArgs>(),
            canonical_schema::<ReadFileArgs>(),
        ] {
            let value: Value = serde_json::from_slice(&bytes).expect("schema JSON");
            assert_sorted(&value);
        }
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
    fn summarize_arguments_round_trip(
        path in path(),
        name in prop::option::of("[a-z]{0,8}"),
        group_by in prop::option::of(prop_oneof![
            Just(GroupBy::Extension),
            Just(GroupBy::Kind),
            Just(GroupBy::Child),
        ]),
        top in prop::option::of(any::<usize>()),
    ) {
        let args = SummarizeArgs {
            path: (!path.is_empty()).then_some(path),
            name,
            extension: None,
            min_size: None,
            max_size: None,
            modified_after: None,
            modified_before: None,
            kind: FindKind::Folder,
            max_depth: Some(4),
            group_by,
            top,
            label: None,
        };
        let json = serde_json::to_string(&args).expect("serialize");
        let again = serde_json::to_string(&args).expect("serialize again");
        prop_assert_eq!(&json, &again);
        let decoded: SummarizeArgs = serde_json::from_str(&json).expect("deserialize");
        prop_assert_eq!(decoded, args);
    }

    #[test]
    fn search_text_arguments_round_trip(
        path in path(),
        query in "[a-z]{1,10}",
        case_sensitive in any::<bool>(),
        limit in prop::option::of(any::<usize>()),
    ) {
        let args = SearchTextArgs {
            query,
            path: (!path.is_empty()).then_some(path),
            case_sensitive,
            extension: None,
            name: None,
            modified_after: None,
            modified_before: None,
            max_depth: Some(2),
            limit,
            label: None,
        };
        let json = serde_json::to_string(&args).expect("serialize");
        let again = serde_json::to_string(&args).expect("serialize again");
        prop_assert_eq!(&json, &again);
        let decoded: SearchTextArgs = serde_json::from_str(&json).expect("deserialize");
        prop_assert_eq!(decoded, args);
    }

    #[test]
    fn disk_space_arguments_round_trip(path in path(), label in prop::option::of("[a-z]{0,8}")) {
        let args = DiskSpaceArgs {
            path: (!path.is_empty()).then_some(path),
            label,
        };
        let json = serde_json::to_string(&args).expect("serialize");
        let again = serde_json::to_string(&args).expect("serialize again");
        prop_assert_eq!(&json, &again);
        let decoded: DiskSpaceArgs = serde_json::from_str(&json).expect("deserialize");
        prop_assert_eq!(decoded, args);
    }

    #[test]
    fn new_list_folder_fields_round_trip(
        path in path(),
        sort in prop_oneof![
            Just(SortBy::Name),
            Just(SortBy::Size),
            Just(SortBy::Modified),
        ],
        descending in any::<bool>(),
        offset in any::<usize>(),
        limit in prop::option::of(any::<usize>()),
    ) {
        let args = ListFolderArgs {
            path: (!path.is_empty()).then_some(path),
            sort: Some(sort),
            descending,
            offset,
            limit,
            label: None,
        };
        let json = serde_json::to_string(&args).expect("serialize");
        let again = serde_json::to_string(&args).expect("serialize again");
        prop_assert_eq!(&json, &again);
        let decoded: ListFolderArgs = serde_json::from_str(&json).expect("deserialize");
        prop_assert_eq!(decoded, args);
    }

    #[test]
    fn new_read_file_offset_round_trip(path in path(), offset in prop::option::of(any::<u64>())) {
        let args = ReadFileArgs {
            path: format!("f{path}"),
            offset,
            label: None,
        };
        let json = serde_json::to_string(&args).expect("serialize");
        let again = serde_json::to_string(&args).expect("serialize again");
        prop_assert_eq!(&json, &again);
        let decoded: ReadFileArgs = serde_json::from_str(&json).expect("deserialize");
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

fn schema_value<T: schemars::JsonSchema>() -> Value {
    let bytes = canonical_schema::<T>();
    serde_json::from_slice(&bytes).expect("schema JSON")
}

fn assert_schema_fields<T: schemars::JsonSchema>(fields: &[&str]) {
    let value = schema_value::<T>();
    let properties = value
        .get("properties")
        .and_then(Value::as_object)
        .expect("schema properties");
    for field in fields {
        assert!(
            properties.contains_key(*field),
            "missing schema field {field}"
        );
    }
}

fn schema_property<T: schemars::JsonSchema>(field: &str) -> Value {
    schema_value::<T>()
        .get("properties")
        .and_then(Value::as_object)
        .and_then(|properties| properties.get(field))
        .cloned()
        .unwrap_or_else(|| panic!("missing schema field {field}"))
}

fn enum_consts(schema: &Value) -> Vec<&str> {
    schema
        .get("oneOf")
        .and_then(Value::as_array)
        .expect("enum variants")
        .iter()
        .map(|variant| {
            variant
                .get("const")
                .and_then(Value::as_str)
                .expect("string enum value")
        })
        .collect()
}

fn assert_refs_definition(property: &Value, definition: &str) {
    let refs: Vec<&str> = property
        .get("anyOf")
        .and_then(Value::as_array)
        .expect("nullable enum")
        .iter()
        .filter_map(|variant| variant.get("$ref").and_then(Value::as_str))
        .collect();
    let expected = format!("#/$defs/{definition}");
    assert!(
        refs.contains(&expected.as_str()),
        "{definition} is not referenced by the property: {property}"
    );
}

fn assert_unknown_rejected<T: serde::de::DeserializeOwned>(name: &str, json: &str) {
    let Err(error) = serde_json::from_str::<T>(json) else {
        panic!("{name} accepted an unknown field");
    };
    assert!(
        error.to_string().contains("unknown field"),
        "{name}: unexpected error {error}"
    );
}

#[test]
fn new_read_tool_schemas_declare_their_arguments() {
    assert_schema_fields::<SummarizeArgs>(&[
        "path",
        "name",
        "extension",
        "min_size",
        "max_size",
        "modified_after",
        "modified_before",
        "kind",
        "max_depth",
        "group_by",
        "top",
        "label",
    ]);
    assert_schema_fields::<SearchTextArgs>(&[
        "query",
        "path",
        "case_sensitive",
        "extension",
        "name",
        "modified_after",
        "modified_before",
        "max_depth",
        "limit",
        "label",
    ]);
    assert_schema_fields::<DiskSpaceArgs>(&["path", "label"]);
    assert_schema_fields::<ListFolderArgs>(&[
        "path",
        "sort",
        "descending",
        "offset",
        "limit",
        "label",
    ]);
    assert_schema_fields::<ReadFileArgs>(&["path", "offset", "label"]);
}

#[test]
fn sort_by_and_group_by_use_snake_case_serde_names() {
    for (value, name) in [
        (SortBy::Name, "name"),
        (SortBy::Size, "size"),
        (SortBy::Modified, "modified"),
    ] {
        assert_eq!(
            serde_json::to_string(&value).unwrap(),
            format!("\"{name}\"")
        );
        assert_eq!(
            serde_json::from_str::<SortBy>(&format!("\"{name}\"")).unwrap(),
            value
        );
    }
    for (value, name) in [
        (GroupBy::Extension, "extension"),
        (GroupBy::Kind, "kind"),
        (GroupBy::Child, "child"),
    ] {
        assert_eq!(
            serde_json::to_string(&value).unwrap(),
            format!("\"{name}\"")
        );
        assert_eq!(
            serde_json::from_str::<GroupBy>(&format!("\"{name}\"")).unwrap(),
            value
        );
    }

    let sort_schema = schema_value::<SortBy>();
    let mut sort_names = enum_consts(&sort_schema);
    sort_names.sort_unstable();
    assert_eq!(sort_names, vec!["modified", "name", "size"]);

    let group_schema = schema_value::<GroupBy>();
    let mut group_names = enum_consts(&group_schema);
    group_names.sort_unstable();
    assert_eq!(group_names, vec!["child", "extension", "kind"]);

    let list_schema = schema_value::<ListFolderArgs>();
    let sort_definition = list_schema
        .get("$defs")
        .and_then(Value::as_object)
        .and_then(|defs| defs.get("SortBy"))
        .expect("SortBy definition");
    let mut sort_def_names = enum_consts(sort_definition);
    sort_def_names.sort_unstable();
    assert_eq!(sort_def_names, sort_names);
    assert_refs_definition(&schema_property::<ListFolderArgs>("sort"), "SortBy");

    let summarize_schema = schema_value::<SummarizeArgs>();
    let group_definition = summarize_schema
        .get("$defs")
        .and_then(Value::as_object)
        .and_then(|defs| defs.get("GroupBy"))
        .expect("GroupBy definition");
    let mut group_def_names = enum_consts(group_definition);
    group_def_names.sort_unstable();
    assert_eq!(group_def_names, group_names);
    assert_refs_definition(&schema_property::<SummarizeArgs>("group_by"), "GroupBy");
}

#[test]
fn every_argument_struct_denies_unknown_fields() {
    assert_unknown_rejected::<ListFolderArgs>("ListFolderArgs", r#"{"extra":1}"#);
    assert_unknown_rejected::<StatArgs>("StatArgs", r#"{"path":"a","extra":1}"#);
    assert_unknown_rejected::<ReadFileArgs>("ReadFileArgs", r#"{"path":"a","extra":1}"#);
    assert_unknown_rejected::<FindArgs>("FindArgs", r#"{"extra":1}"#);
    assert_unknown_rejected::<SummarizeArgs>("SummarizeArgs", r#"{"extra":1}"#);
    assert_unknown_rejected::<DiskSpaceArgs>("DiskSpaceArgs", r#"{"extra":1}"#);
    assert_unknown_rejected::<SearchTextArgs>("SearchTextArgs", r#"{"query":"needle","extra":1}"#);
    assert_unknown_rejected::<ProposePlanArgs>("ProposePlanArgs", r#"{"operations":[],"extra":1}"#);
    assert_unknown_rejected::<PlanOperationArgs>(
        "PlanOperationArgs",
        r#"{"kind":"trash","source":"a","extra":1}"#,
    );
    assert_unknown_rejected::<ProposePluginArgs>(
        "ProposePluginArgs",
        r#"{"id":"p","files":[],"views":[],"extra":1}"#,
    );
    assert_unknown_rejected::<PluginFileArgs>(
        "PluginFileArgs",
        r#"{"path":"a","content":"b","extra":1}"#,
    );
    assert_unknown_rejected::<PluginViewArgs>(
        "PluginViewArgs",
        r#"{"id":"a","title":"t","extra":1}"#,
    );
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
