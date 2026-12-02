//! Property 35: hidden entries need an effective grant and never reach what
//! the view draws.

mod support;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, VfsPath};
use engine_fs_local::testing::FakePlatform;
use plugin_host::{
    Filters, Grant, GrantSet, GrantSource, LocationEvent, Permission, Phase, PluginId, Responses,
    Runtime, RuntimeConfig, SessionId, TestValue,
};
use proptest::prelude::*;

use support::Harness;

fn fixtures() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fs")
}

fn choose(runtime: &mut Runtime, responses: &mut Responses) -> PluginId {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::ViewChosen(_) = event {
                    return runtime
                        .plugins()
                        .into_iter()
                        .find(|info| info.id.as_str() == "fs-probe")
                        .expect("the probe")
                        .id;
                }
            }
        }
        assert!(Instant::now() < deadline, "no view choice");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn field<'a>(value: &'a TestValue, name: &str) -> Option<&'a TestValue> {
    let TestValue::Table(pairs) = value else {
        return None;
    };
    pairs.iter().find_map(|(key, value)| match key {
        TestValue::String(key) if key == name.as_bytes() => Some(value),
        _ => None,
    })
}

fn text(value: &TestValue) -> String {
    match value {
        TestValue::String(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        other => panic!("not a string: {other:?}"),
    }
}

fn string_arg(value: &str) -> TestValue {
    TestValue::String(value.as_bytes().to_vec())
}

fn options(pairs: &[(&str, TestValue)]) -> TestValue {
    TestValue::Table(
        pairs
            .iter()
            .map(|(key, value)| (string_arg(key), value.clone()))
            .collect(),
    )
}

fn code(value: &TestValue) -> Option<String> {
    field(value, "code").map(text)
}

fn entry_table_names(value: &TestValue) -> Vec<(String, bool)> {
    let value = field(value, "value").unwrap_or(value);
    let TestValue::Table(pairs) = field(value, "entries").expect("entries") else {
        panic!("entries");
    };
    pairs
        .iter()
        .map(|(_, entry)| {
            (
                text(field(entry, "name").expect("name")),
                matches!(field(entry, "hidden"), Some(TestValue::Bool(true))),
            )
        })
        .collect()
}

fn platform() -> FakePlatform {
    FakePlatform::builder()
        .dir("root")
        .file("root/open.txt", b"open")
        .file("root/.hidden.txt", b"hidden")
        .hidden("root/.hidden.txt")
        .build()
}

fn hidden_entry(harness: &Harness) -> Entry {
    Entry {
        id: EntryId::new(".hidden.txt"),
        path: harness.path("root/.hidden.txt"),
        display_name: ".hidden.txt".to_owned(),
        kind: EntryKind::File,
        size: Some(6),
        modified_at: None,
        created_at: None,
        accessed_at: None,
        readonly: false,
        hidden: true,
        symlink_target: None,
        details: Default::default(),
    }
}

fn grants(plugin: &PluginId, granted: bool) -> GrantSet {
    let mut grants = GrantSet::new();
    if granted {
        grants.insert(
            plugin.clone(),
            Permission::HiddenEntries,
            Grant {
                source: GrantSource::User,
                granted_at_ms: 0,
            },
        );
    }
    grants
}

// Feature: plugin-mode, Property 35: hidden entries need an effective grant and never reach what the view draws
proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn hidden_entries_need_the_grant_and_the_toggle(
        granted in any::<bool>(),
        toggle in any::<bool>(),
        include in any::<bool>(),
    ) {
        let harness = Harness::fake(platform());
        let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
            plugin_roots: vec![fixtures()],
            fs: Some(harness.access.clone()),
            ..RuntimeConfig::default()
        });
        let root: VfsPath = harness.path("root");
        runtime.open_location(root.clone());
        runtime
            .add_page(DirectoryPage {
                path: root.clone(),
                entries: vec![hidden_entry(&harness)],
                next_cursor: None,
            })
            .expect("page");
        let plugin = choose(&mut runtime, &mut responses);

        // Ask with the grant once to issue a hidden id, then test the generated state.
        runtime.set_grants(grants(&plugin, true));
        runtime
            .set_filters(Filters {
                show_hidden: false,
                ..Filters::default()
            })
            .expect("filters");
        let data = runtime.test_data(&plugin).expect("data");
        let location = field(&data, "location").expect("location");
        let root_id = SessionId::new(text(field(location, "id").expect("location id")));
        let seeded = runtime
            .test_call_with(
                &plugin,
                Phase::Update,
                "find",
                &[
                    string_arg(root_id.as_str()),
                    string_arg(".hidden.txt"),
                    options(&[("include_hidden", TestValue::Bool(true))]),
                ],
            )
            .expect("find");
        let hidden_id = entry_table_names(&seeded)
            .first()
            .map(|_| {
                let value = field(&seeded, "value").expect("value");
                let TestValue::Table(pairs) = field(value, "entries").expect("entries") else {
                    panic!("entries");
                };
                SessionId::new(text(field(&pairs[0].1, "id").expect("id")))
            })
            .expect("the hidden id");

        runtime.set_grants(grants(&plugin, granted));
        runtime
            .set_filters(Filters {
                show_hidden: toggle,
                ..Filters::default()
            })
            .expect("filters");
        let args = if include {
            vec![
                string_arg(root_id.as_str()),
                options(&[("include_hidden", TestValue::Bool(true))]),
            ]
        } else {
            vec![string_arg(root_id.as_str()), options(&[])]
        };
        let listed = runtime
            .test_call_with(&plugin, Phase::Update, "list", &args)
            .expect("list");
        let expected_hidden = if include { granted } else { toggle };
        if include && !granted {
            let listed_code = code(&listed);
            prop_assert_eq!(listed_code.as_deref(), Some("NotGranted"));
        } else {
            prop_assert!(code(&listed).is_none(), "{listed:?}");
            let names = entry_table_names(&listed);
            let saw_hidden = names.iter().any(|(name, hidden)| name == ".hidden.txt" && *hidden);
            prop_assert_eq!(saw_hidden, expected_hidden, "names: {:?}", names);
            prop_assert!(names.iter().any(|(name, _)| name == "open.txt"));
        }

        // A hidden record is usable while the grant is effective or the toggle is on.
        let stat = runtime
            .test_call_with(
                &plugin,
                Phase::Update,
                "stat",
                &[string_arg(hidden_id.as_str())],
            )
            .expect("stat");
        if granted || toggle {
            prop_assert!(code(&stat).is_none(), "{stat:?}");
        } else {
            let stat_code = code(&stat);
            prop_assert_eq!(stat_code.as_deref(), Some("NotGranted"));
        }
        // The view draws a hidden entry only while the toggle is on.
        prop_assert_eq!(runtime.resolve_id(&hidden_id).is_some(), toggle);
    }
}
