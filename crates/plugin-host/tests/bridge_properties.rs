//! Property tests for the pure data-bridge decisions.

mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use engine_core::{ChangeEvent, DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
use engine_fs_local::testing::FakePlatform;
use plugin_host::{
    Filters, LocationEvent, Phase, PluginId, Responses, Runtime, RuntimeConfig, SessionId,
    TestEntryModel, TestScore, TestValue, ViewInfo, test_choose, test_normalise, test_project,
    test_view_address,
};
use proptest::prelude::*;

fn kind_strategy() -> impl Strategy<Value = EntryKind> {
    prop_oneof![
        Just(EntryKind::File),
        Just(EntryKind::Directory),
        Just(EntryKind::Symlink),
        Just(EntryKind::Other),
    ]
}

fn entry(name: &str, kind: EntryKind) -> Entry {
    Entry {
        id: EntryId::new(name),
        path: VfsPath::new(
            ProviderId::new("test"),
            std::env::temp_dir()
                .join("morph-properties-tests")
                .join("entries"),
        )
        .expect("the generated fixture path is absolute"),
        display_name: name.to_owned(),
        kind,
        size: Some(7),
        modified_at: None,
        created_at: None,
        accessed_at: None,
        readonly: false,
        hidden: false,
        symlink_target: None,
        details: Default::default(),
    }
}

fn expected_ext(name: &str, kind: EntryKind) -> String {
    if !matches!(kind, EntryKind::File | EntryKind::Symlink) {
        return String::new();
    }
    match name.rfind('.') {
        Some(index) if index > 0 && index + 1 < name.len() => name[index + 1..].to_lowercase(),
        _ => String::new(),
    }
}

fn pooled_entry() -> impl Strategy<Value = Entry> {
    (0_usize..5, ".*", kind_strategy()).prop_map(|(pool, name, kind)| {
        let mut entry = entry(&name, kind);
        entry.id = EntryId::new(format!("entry-{pool}"));
        entry.path = VfsPath::new(
            ProviderId::new("test"),
            std::env::temp_dir()
                .join("morph-properties-tests")
                .join("entries")
                .join(format!("{pool}")),
        )
        .expect("the generated fixture path is absolute");
        entry
    })
}

fn change_strategy() -> impl Strategy<Value = ChangeEvent> {
    prop_oneof![
        pooled_entry().prop_map(|entry| ChangeEvent::Created { entry }),
        pooled_entry().prop_map(|entry| ChangeEvent::Modified { entry }),
        (0_usize..5).prop_map(|pool| ChangeEvent::Removed {
            id: EntryId::new(format!("entry-{pool}")),
            path: VfsPath::new(
                ProviderId::new("test"),
                std::env::temp_dir()
                    .join("morph-properties-tests")
                    .join("entries")
                    .join(format!("{pool}")),
            )
            .expect("the generated fixture path is absolute"),
        }),
        (0_usize..5, pooled_entry()).prop_map(|(pool, new_entry)| ChangeEvent::Renamed {
            old_id: EntryId::new(format!("entry-{pool}")),
            old_path: VfsPath::new(
                ProviderId::new("test"),
                std::env::temp_dir()
                    .join("morph-properties-tests")
                    .join("entries")
                    .join(format!("{pool}")),
            )
            .expect("the generated fixture path is absolute"),
            new_entry,
        }),
        Just(ChangeEvent::RescanRequired {
            path: VfsPath::new(
                ProviderId::new("test"),
                std::env::temp_dir().join("morph-properties-tests"),
            )
            .expect("the fixture path is absolute"),
        }),
    ]
}

#[derive(Debug, Default)]
struct ReferenceModel {
    entries: BTreeMap<EntryId, Entry>,
    order: Vec<EntryId>,
}

impl ReferenceModel {
    fn apply(&mut self, event: &ChangeEvent) {
        match event {
            ChangeEvent::Created { entry } | ChangeEvent::Modified { entry } => {
                self.upsert(entry);
            }
            ChangeEvent::Removed { id, .. } => {
                self.entries.remove(id);
                self.order.retain(|other| other != id);
            }
            ChangeEvent::Renamed {
                old_id, new_entry, ..
            } => {
                self.entries.remove(old_id);
                self.order.retain(|other| other != old_id);
                self.upsert(new_entry);
            }
            ChangeEvent::RescanRequired { .. } => {
                self.entries.clear();
                self.order.clear();
            }
            _ => {}
        }
    }

    fn upsert(&mut self, entry: &Entry) {
        if self
            .entries
            .insert(entry.id.clone(), entry.clone())
            .is_none()
        {
            self.order.push(entry.id.clone());
        }
    }
}

fn data_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/data")
}

fn provider() -> ProviderId {
    ProviderId::new("test")
}

fn base() -> PathBuf {
    std::env::temp_dir().join("morph-properties-tests")
}

fn location() -> VfsPath {
    VfsPath::new(provider(), base()).expect("absolute fixture path")
}

fn entry_path(name: &str) -> VfsPath {
    VfsPath::new(provider(), base().join(name)).expect("absolute fixture path")
}

fn runtime() -> (Runtime, Responses, PluginId) {
    let (runtime, responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![data_fixtures()],
        ..RuntimeConfig::default()
    });
    let plugin = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == "notes-data")
        .expect("known plugin")
        .id;
    (runtime, responses, plugin)
}

fn choose(runtime: &mut Runtime, responses: &mut Responses) -> PluginId {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::ViewChosen(choice) = event {
                    assert_eq!(
                        choice.active.as_ref().map(|view| view.as_str()),
                        Some("notes-data.cards")
                    );
                    return runtime
                        .plugins()
                        .into_iter()
                        .find(|info| info.id.as_str() == "notes-data")
                        .expect("known plugin")
                        .id;
                }
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no view choice before the deadline"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn data(runtime: &Runtime, plugin: &PluginId) -> TestValue {
    runtime.test_data(plugin).expect("test data")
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

fn array(value: &TestValue) -> &[(TestValue, TestValue)] {
    match value {
        TestValue::Table(pairs) => pairs,
        other => panic!("not a table: {other:?}"),
    }
}

fn without_now(value: &TestValue) -> TestValue {
    match value {
        TestValue::Table(pairs) => TestValue::Table(
            pairs
                .iter()
                .filter(|(key, _)| !matches!(key, TestValue::String(key) if key == b"now"))
                .cloned()
                .collect(),
        ),
        other => other.clone(),
    }
}

fn name_of(entry: &TestValue) -> String {
    text(field(entry, "name").expect("entry has a name"))
}

fn id_of(entry: &TestValue) -> SessionId {
    SessionId::new(text(field(entry, "id").expect("entry has an id")))
}

fn page(entries: Vec<Entry>, more: bool) -> DirectoryPage {
    DirectoryPage {
        path: location(),
        entries,
        next_cursor: more.then(|| "next".to_owned()),
    }
}

fn make_entry(pool: usize, name: &str, hidden: bool) -> Entry {
    Entry {
        id: EntryId::new(format!("entry-{pool}")),
        path: entry_path(&format!("entry-{pool}")),
        display_name: name.to_owned(),
        kind: EntryKind::File,
        size: Some(4),
        modified_at: None,
        created_at: None,
        accessed_at: None,
        readonly: false,
        hidden,
        symlink_target: None,
        details: Default::default(),
    }
}

fn generated_entry() -> impl Strategy<Value = Entry> {
    (0_usize..4, ".*", any::<bool>())
        .prop_map(|(pool, name, hidden)| make_entry(pool, &name, hidden))
}

fn generated_change() -> impl Strategy<Value = ChangeEvent> {
    prop_oneof![
        generated_entry().prop_map(|entry| ChangeEvent::Created { entry }),
        generated_entry().prop_map(|entry| ChangeEvent::Modified { entry }),
        (0_usize..4).prop_map(|pool| ChangeEvent::Removed {
            id: EntryId::new(format!("entry-{pool}")),
            path: entry_path(&format!("entry-{pool}")),
        }),
        (0_usize..4, generated_entry()).prop_map(|(pool, new_entry)| ChangeEvent::Renamed {
            old_id: EntryId::new(format!("entry-{pool}")),
            old_path: entry_path(&format!("entry-{pool}")),
            new_entry,
        }),
        Just(ChangeEvent::RescanRequired { path: location() }),
    ]
}

fn generated_filters() -> impl Strategy<Value = Filters> {
    (
        any::<bool>(),
        proptest::sample::select(vec!["", "a", "MD", "é"]),
    )
        .prop_map(|(show_hidden, name)| Filters {
            show_hidden,
            name: name.to_owned(),
        })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    // Feature: plugin-data-bridge, Property 1: Projection is total and follows the ext rule
    #[test]
    fn projection_is_total_and_follows_the_ext_rule(
        name in ".*",
        kind in kind_strategy(),
    ) {
        let record = test_project(&SessionId::new("e1"), &entry(&name, kind));
        prop_assert_eq!(record.name.as_str(), name.as_str());
        prop_assert_eq!(record.ext, expected_ext(&name, kind));
        prop_assert_eq!(record.size, matches!(kind, EntryKind::File).then_some(7));
    }

    // Feature: plugin-data-bridge, Property 2: The entry model follows the engine apply rule
    #[test]
    fn the_entry_model_matches_the_reference(
        listing in proptest::collection::vec(pooled_entry(), 0..6),
        events in proptest::collection::vec(change_strategy(), 0..20),
    ) {
        let mut model = TestEntryModel::new();
        let mut reference = ReferenceModel::default();
        for (index, entry) in listing.iter().enumerate() {
            model.upsert(&format!("s{index}"), entry.clone());
            reference.upsert(entry);
        }
        for event in &events {
            model.apply(event);
            reference.apply(event);
        }

        let actual: Vec<EntryId> = model
            .entries()
            .into_iter()
            .map(|(_, entry)| entry.id.clone())
            .collect();
        prop_assert_eq!(&actual, &reference.order);
        prop_assert_eq!(model.len(), reference.entries.len());
        let actual_map: BTreeMap<EntryId, Entry> = model
            .entries()
            .into_iter()
            .map(|(_, entry)| (entry.id.clone(), entry))
            .collect();
        prop_assert_eq!(&actual_map, &reference.entries);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    // Feature: plugin-data-bridge, Property 3: Incremental Data equals a fresh projection
    #[test]
    fn incremental_data_equals_a_fresh_snapshot(
        pages in proptest::collection::vec(
            proptest::collection::vec(generated_entry(), 0..4),
            0..4,
        ),
        events in proptest::collection::vec(generated_change(), 0..8),
        filters in proptest::collection::vec(generated_filters(), 0..4),
    ) {
        let (mut runtime, mut responses, plugin) = runtime();
        runtime.open_location(location());

        let count = pages.len();
        for (index, entries) in pages.into_iter().enumerate() {
            runtime
                .add_page(page(entries, index + 1 < count))
                .expect("page");
        }
        if count == 0 {
            runtime.add_page(page(Vec::new(), false)).expect("empty last page");
        }
        let _ = choose(&mut runtime, &mut responses);

        let steps = events.len().max(filters.len());
        for index in 0..steps {
            if let Some(event) = events.get(index) {
                runtime.apply_event(event.clone()).expect("event");
            }
            if let Some(filters) = filters.get(index) {
                runtime.set_filters(filters.clone()).expect("filters");
            }
        }

        let before = without_now(&data(&runtime, &plugin));
        runtime.test_resend_snapshot();
        let after = without_now(&data(&runtime, &plugin));
        prop_assert_eq!(before, after);
    }

    // Feature: plugin-data-bridge, Property 4: Session ids are stable within a session and unique across sessions
    #[test]
    fn session_ids_are_stable_and_never_reused(
        pages in proptest::collection::vec(
            proptest::collection::vec(0_usize..4, 0..4),
            0..3,
        ),
    ) {
        let (mut runtime, mut responses, _plugin) = runtime();
        let mut first_session: BTreeMap<String, SessionId> = BTreeMap::new();

        for session in 0..2 {
            runtime.open_location(location());
            let count = pages.len();
            for (index, pools) in pages.iter().enumerate() {
                let entries = pools
                    .iter()
                    .map(|pool| make_entry(*pool, &format!("n{pool}"), false))
                    .collect();
                runtime
                    .add_page(page(entries, index + 1 < count))
                    .expect("page");
            }
            if count == 0 {
                runtime.add_page(page(Vec::new(), false)).expect("empty last page");
            }
            let plugin = choose(&mut runtime, &mut responses);

            let data = data(&runtime, &plugin);
            let mut current: BTreeMap<String, SessionId> = BTreeMap::new();
            for (_, entry) in array(field(&data, "entries").expect("entries")) {
                let name = name_of(entry);
                let id = id_of(entry);
                prop_assert!(id.as_str().bytes().all(|byte| byte.is_ascii_alphanumeric()));
                prop_assert!(id.as_str().len() <= 24);
                if let Some(previous) = current.insert(name.clone(), id.clone()) {
                    prop_assert_eq!(&previous, &id);
                }
                if session == 0 {
                    first_session.insert(name, id);
                } else if let Some(previous) = first_session.get(&name) {
                    prop_assert_ne!(previous, &id);
                }
            }
        }
    }

    // Feature: plugin-data-bridge, Property 9: Selection is always within the model
    #[test]
    fn selection_is_always_within_the_model(
        picks in proptest::collection::vec(0_usize..10, 0..16),
        fakes in proptest::collection::vec("[a-z0-9]{0,8}", 0..16),
        removals in proptest::collection::vec(0_usize..4, 0..4),
    ) {
        let (mut runtime, mut responses, _plugin) = runtime();
        runtime.open_location(location());
        runtime
            .add_page(page(
                (0..4).map(|pool| make_entry(pool, &format!("n{pool}"), false)).collect(),
                false,
            ))
            .expect("page");
        let plugin = choose(&mut runtime, &mut responses);

        for (index, pick) in picks.iter().enumerate() {
            let data = data(&runtime, &plugin);
            let entries = array(field(&data, "entries").expect("entries"));
            let mut ids = Vec::new();
            if !entries.is_empty() {
                ids.push(id_of(&entries[*pick % entries.len()].1));
            }
            if let Some(fake) = fakes.get(index) {
                ids.push(SessionId::new(fake.clone()));
            }
            runtime.set_selection(&ids).expect("selection");
            assert_selection_subset(&runtime, &plugin);
        }

        for pool in removals {
            let _ = runtime.apply_event(ChangeEvent::Removed {
                id: EntryId::new(format!("entry-{pool}")),
                path: entry_path(&format!("entry-{pool}")),
            });
            assert_selection_subset(&runtime, &plugin);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    // Feature: plugin-data-bridge, Property 7: Score normalisation is total and bounded
    #[test]
    fn score_normalisation_is_total_and_bounded(
        value in any::<f64>(),
        boolean in any::<bool>(),
    ) {
        let (number, _) = test_normalise(TestScore::Number(value));
        prop_assert!((0.0..=100.0).contains(&number));
        if value.is_nan() {
            prop_assert_eq!(number, 0.0);
        }
        let (boolean_score, _) = test_normalise(TestScore::Bool(boolean));
        prop_assert_eq!(boolean_score, if boolean { 1.0 } else { 0.0 });
    }

    // Feature: plugin-data-bridge, Property 8: View choice is deterministic and respects memory
    #[test]
    fn view_choice_is_deterministic_and_respects_memory(
        raw_scores in proptest::collection::vec((-50.0_f64..150.0, 0_usize..4), 0..6),
        remembered_index in proptest::option::of(0_usize..4),
    ) {
        let texts = ["alpha.one", "alpha.two", "zeta.one", "zeta.two"];
        let registry: Vec<ViewInfo> = texts
            .iter()
            .map(|text| {
                let (plugin, view) = text.split_once('.').expect("fixture has a dot");
                ViewInfo {
                    address: test_view_address(plugin, view).expect("valid address"),
                    title: "T".to_owned(),
                    icon: view_model::icon::ViewIcon::Host(view_model::icon::IconName::Views),
                    draft: false,
                }
            })
            .collect();
        let mut scores = BTreeMap::new();
        for (score, index) in raw_scores {
            scores.insert(registry[index].address.clone(), score);
        }
        let remembered = remembered_index.map(|index| registry[index].address.clone());

        let first = test_choose(
            &registry,
            &BTreeMap::new(),
            &scores,
            remembered.as_ref(),
            7,
        );
        let mut reversed = registry.clone();
        reversed.reverse();
        let second = test_choose(
            &reversed,
            &BTreeMap::new(),
            &scores,
            remembered.as_ref(),
            7,
        );
        prop_assert_eq!(&first, &second);

        if let Some(remembered) = &remembered
            && first.offered.iter().any(|view| &view.address == remembered)
        {
            prop_assert_eq!(first.active.as_ref(), Some(remembered));
        }
        for pair in first.offered.windows(2) {
            prop_assert!(
                pair[0].score > pair[1].score
                    || (pair[0].score == pair[1].score && pair[0].address < pair[1].address)
            );
        }
    }
}

fn fs_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fs")
}

fn fs_runtime(harness: &support::Harness) -> (Runtime, Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots: vec![fs_fixtures()],
        fs: Some(harness.access.clone()),
        ..RuntimeConfig::default()
    })
}

fn string_arg(value: &str) -> TestValue {
    TestValue::String(value.as_bytes().to_vec())
}

fn fs_options(pairs: &[(&str, TestValue)]) -> TestValue {
    TestValue::Table(
        pairs
            .iter()
            .map(|(key, value)| (string_arg(key), value.clone()))
            .collect(),
    )
}

fn fs_open(
    runtime: &mut Runtime,
    responses: &mut Responses,
    harness: &support::Harness,
    name: &str,
    entries: Vec<Entry>,
) -> PluginId {
    let location = harness.path(name);
    runtime.open_location(location.clone());
    runtime
        .add_page(DirectoryPage {
            path: location,
            entries,
            next_cursor: None,
        })
        .expect("page");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::ViewChosen(_) = event {
                    return runtime
                        .plugins()
                        .into_iter()
                        .find(|info| info.id.as_str() == "fs-probe")
                        .expect("fs-probe")
                        .id;
                }
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no view choice before the deadline"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn code_of(value: &TestValue) -> Option<String> {
    field(value, "code").map(text)
}

fn fs_entries(value: &TestValue) -> &[(TestValue, TestValue)] {
    let inner = field(value, "value").unwrap_or(value);
    let TestValue::Table(pairs) = field(inner, "entries").expect("entries") else {
        panic!("entries is not a table");
    };
    pairs
}

fn location_id(runtime: &Runtime, plugin: &PluginId) -> String {
    let data = data(runtime, plugin);
    let location = field(&data, "location").expect("location");
    text(field(location, "id").expect("location id"))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    // Feature: plugin-data-bridge, Property 5: Ids the Runtime did not issue are out of scope
    #[test]
    fn unissued_ids_are_out_of_scope(text in ".{0,20}") {
        let harness = support::Harness::fake(
            FakePlatform::builder()
                .dir("root")
                .file("root/a.txt", b"x")
                .build(),
        );
        let (mut runtime, mut responses) = fs_runtime(&harness);
        let plugin = fs_open(
            &mut runtime,
            &mut responses,
            &harness,
            "root",
            vec![make_entry(0, "a.txt", false)],
        );
        let before = harness.calls();
        let forged = format!("z{text}");
        for function in ["list", "stat", "read"] {
            let result = runtime
                .test_call_with(
                    &plugin,
                    Phase::Update,
                    function,
                    &[string_arg(&forged)],
                )
                .expect("test call");
            let actual = code_of(&result);
            prop_assert_eq!(actual.as_deref(), Some("OutOfScope"));
        }
        prop_assert_eq!(harness.calls(), before);
    }

    // Feature: plugin-data-bridge, Property 6: Paging covers every entry exactly once
    #[test]
    fn paging_covers_every_entry_exactly_once(
        size in 0_usize..3_000,
        limit in 1_i64..=1_000,
    ) {
        let mut builder = FakePlatform::builder().dir("big");
        for index in 0..size {
            builder = builder.file(format!("big/{index:05}.txt"), b"");
        }
        let harness = support::Harness::fake(builder.build());
        let (mut runtime, mut responses) = fs_runtime(&harness);
        let plugin = fs_open(&mut runtime, &mut responses, &harness, "big", Vec::new());
        let location = location_id(&runtime, &plugin);

        let mut names = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut args = vec![string_arg(&location)];
            if let Some(token) = &cursor {
                args.push(fs_options(&[
                    ("limit", TestValue::Integer(limit)),
                    ("cursor", string_arg(token)),
                ]));
            } else {
                args.push(fs_options(&[("limit", TestValue::Integer(limit))]));
            }
            let result = runtime
                .test_call_with(&plugin, Phase::Update, "list", &args)
                .expect("test call");
            prop_assert!(code_of(&result).is_none(), "{result:?}");
            for (_, entry) in fs_entries(&result) {
                names.push(text(field(entry, "name").expect("name")));
            }
            let value = field(&result, "value").expect("value");
            match field(value, "cursor") {
                Some(TestValue::String(bytes)) => {
                    cursor = Some(String::from_utf8_lossy(bytes).into_owned());
                }
                _ => break,
            }
        }

        names.sort();
        let expected: Vec<String> = (0..size).map(|index| format!("{index:05}.txt")).collect();
        prop_assert_eq!(&names, &expected);
        prop_assert!(names.windows(2).all(|pair| pair[0] != pair[1]));
    }
}

fn assert_selection_subset(runtime: &Runtime, plugin: &PluginId) {
    let data = data(runtime, plugin);
    let mut allowed = Vec::new();
    for (_, entry) in array(field(&data, "entries").expect("entries")) {
        allowed.push(text(field(entry, "id").expect("id")));
    }
    if let Some(children) = field(&data, "children") {
        for (_, list) in array(children) {
            for (_, entry) in array(list) {
                allowed.push(text(field(entry, "id").expect("id")));
            }
        }
    }
    if let Some(selection) = field(&data, "selection") {
        for (key, _) in array(selection) {
            let id = text(key);
            assert!(
                allowed.contains(&id),
                "selected {id:?} is not in the model: {allowed:?}"
            );
        }
    }
}

// Feature: plugin-render-actions-scrapers, Property 13: The name filter is `name_matches`
proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn the_name_filter_keeps_exactly_the_name_matches(
        name in "\\PC{0,40}",
        query in "\\PC{0,20}",
    ) {
        let mut model = TestEntryModel::new();
        let entry = entry(&name, EntryKind::File);
        model.upsert("e1", entry);
        let filters = Filters {
            show_hidden: true,
            name: query.clone(),
        };
        prop_assert_eq!(
            !model.visible(&filters).is_empty(),
            view_model::filter::name_matches(&name, &query)
        );
    }
}

// Feature: plugin-render-actions-scrapers, Property 14: Session id conversion is lossless
proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn session_ids_convert_without_changing_the_text(text in ".*") {
        let runtime = SessionId::new(text.clone());
        let view: view_model::action::SessionId = runtime.clone().into();
        prop_assert_eq!(view.as_str(), text.as_str());
        prop_assert_eq!(SessionId::from(view), runtime);

        let view = view_model::action::SessionId::new(text.clone());
        let runtime: SessionId = view.clone().into();
        prop_assert_eq!(runtime.as_str(), view.as_str());
        prop_assert_eq!(
            view_model::action::SessionId::from(runtime.clone()),
            view
        );
        prop_assert_eq!(runtime.as_str(), text.as_str());
    }
}
