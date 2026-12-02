//! The API_Reference states the limits the Plugin_Host enforces, and every
//! tagged example loads (Requirements 8.4, 8.6, 8.7).

use std::collections::BTreeMap;

use plugin_host::limits;

fn normalized(value: &str) -> String {
    value.replace([',', '_'], "").trim().to_owned()
}

fn expected_limits() -> BTreeMap<&'static str, u64> {
    BTreeMap::from([
        (
            "fs.list.default_limit",
            limits::FS_LIST_DEFAULT_LIMIT as u64,
        ),
        ("fs.list.max_limit", limits::FS_LIST_MAX_LIMIT as u64),
        ("fs.read.max_bytes", limits::FS_READ_MAX_BYTES as u64),
        ("fs.call_ms", limits::FS_CALL_TIMEOUT_MS),
        (
            "fs.find.default_limit",
            limits::FS_FIND_DEFAULT_LIMIT as u64,
        ),
        ("fs.find.max_limit", limits::FS_FIND_MAX_LIMIT as u64),
        ("fs.find.max_depth", limits::FS_FIND_MAX_DEPTH as u64),
        (
            "fs.find.pattern_bytes",
            limits::FS_FIND_PATTERN_BYTES as u64,
        ),
        ("fs.find.max_folders", limits::FS_FIND_MAX_FOLDERS as u64),
        ("scrape.read_bytes", limits::SCRAPE_READ_BUDGET_BYTES),
        ("field.text_bytes", limits::FIELD_TEXT_BYTES as u64),
        ("field.list_items", limits::FIELD_LIST_ITEMS as u64),
        ("view.max_fields", limits::VIEW_MAX_FIELDS as u64),
        ("definition.max_nodes", limits::DEFINITION_MAX_NODES as u64),
        ("definition.max_depth", limits::DEFINITION_MAX_DEPTH as u64),
        (
            "definition.text_bytes",
            limits::DEFINITION_TEXT_BYTES as u64,
        ),
        ("action.payload_bytes", limits::ACTION_PAYLOAD_BYTES as u64),
        ("memory.bytes", limits::LUA_MEMORY_BYTES as u64),
        ("data.max_entries", limits::DATA_MAX_ENTRIES as u64),
        ("scrape.entry_ms", limits::SCRAPE_ENTRY_MS),
        ("scrape.max_entries", limits::SCRAPE_MAX_ENTRIES as u64),
        ("fs.count.max", limits::FS_COUNT_MAX as u64),
        (
            "view.rules_per_column",
            limits::VIEW_RULES_PER_COLUMN as u64,
        ),
        ("view.one_of_values", limits::VIEW_ONE_OF_VALUES as u64),
        ("view.card_fields", limits::VIEW_CARD_FIELDS as u64),
        ("view.summary_items", limits::VIEW_SUMMARY_ITEMS as u64),
        ("view.groups_max", limits::VIEW_GROUPS_MAX as u64),
        ("doc.max_bytes", limits::READER_INPUT_BYTES),
        ("doc.calls_per_entry", limits::DOC_READS_PER_ENTRY as u64),
        ("doc.max_rows", limits::READER_MAX_ROWS as u64),
        ("doc.max_text", limits::READER_MAX_TEXT_BYTES as u64),
        ("doc.max_pages", limits::READER_MAX_PAGES as u64),
        ("hash.max_input", limits::HASH_MAX_INPUT),
        ("hash.call_total", limits::HASH_CALL_TOTAL),
        ("zlib.max_input", limits::ZLIB_MAX_INPUT),
        ("zlib.default_out", limits::ZLIB_DEFAULT_OUT),
        ("zlib.max_out", limits::ZLIB_MAX_OUT),
        ("zlib.default_ratio", limits::ZLIB_DEFAULT_RATIO),
        ("zlib.max_ratio", limits::ZLIB_MAX_RATIO),
        ("zlib.ratio_grace", limits::ZLIB_RATIO_GRACE),
    ])
}

#[test]
fn every_documented_limit_matches_the_enforced_constant() {
    let documented = ai_host::reference::limits();
    assert!(!documented.is_empty(), "no limit markers were documented");
    let expected = expected_limits();
    for (key, value) in &documented {
        let Some(number) = expected.get(key.as_str()) else {
            panic!("`{key}` is documented but has no enforced constant");
        };
        assert_eq!(
            normalized(value),
            number.to_string(),
            "`{key}` says {value} but the host enforces {number}"
        );
    }
    for key in expected.keys() {
        assert!(
            documented.contains_key(*key),
            "`{key}` is enforced but not documented"
        );
    }
}

#[test]
fn every_tagged_example_loads() {
    let section = ai_host::reference::topic("examples").expect("the examples topic");
    let examples = tagged_examples(section);
    for (name, _) in &examples {
        assert!(
            matches!(
                *name,
                "folder-item-count"
                    | "computed-status-cards"
                    | "scraped-spreadsheet"
                    | "games-folder-scraper"
                    | "games-launch"
                    | "projects-row-button"
            ),
            "unexpected example {name}"
        );
    }
    assert!(
        examples
            .iter()
            .any(|(name, _)| *name == "folder-item-count"),
        "the item-count example is missing"
    );
    assert!(
        examples
            .iter()
            .any(|(name, _)| *name == "computed-status-cards"),
        "the computed-status and cards example is missing"
    );
    assert!(
        examples
            .iter()
            .any(|(name, _)| *name == "scraped-spreadsheet"),
        "the scraped spreadsheet example is missing"
    );
    assert!(
        examples
            .iter()
            .any(|(name, _)| *name == "games-folder-scraper"),
        "the games folder scraper example is missing"
    );
    assert!(
        examples.iter().any(|(name, _)| *name == "games-launch"),
        "the games Launch example is missing"
    );
    assert!(
        examples
            .iter()
            .any(|(name, _)| *name == "projects-row-button"),
        "the row-button example is missing"
    );

    for (name, code) in examples {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let root = temp.path().to_path_buf();
        let directory = root.join("example");
        std::fs::create_dir_all(&directory).expect("create the example plugin");
        std::fs::write(
            directory.join("plugin.toml"),
            "id = \"example\"\nname = \"Example\"\nversion = \"0.1.0\"\napi_version = \"1\"\nentry = \"init.lua\"\n",
        )
        .expect("manifest");
        std::fs::write(directory.join("init.lua"), code).expect("entry");
        let (runtime, _responses) = plugin_host::Runtime::start(plugin_host::RuntimeConfig {
            plugin_roots: vec![root],
            ..plugin_host::RuntimeConfig::default()
        });
        let info = runtime
            .plugins()
            .into_iter()
            .find(|info| info.id.as_str() == "example")
            .expect("the example loaded");
        assert_eq!(
            info.status,
            plugin_host::LoadStatus::Loaded,
            "`{name}` did not load"
        );
        let diagnostics = runtime.diagnostics(&info.id).expect("diagnostics");
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| !matches!(diagnostic.severity, plugin_host::Severity::Error)),
            "`{name}`: {diagnostics:?}"
        );
        assert!(!runtime.views().is_empty(), "`{name}` offers no view");
    }
}

/// Every `` `example: name` `` tag paired with the Lua block that follows it.
fn tagged_examples(section: &str) -> Vec<(&str, &str)> {
    const TAG: &str = "`example: ";
    let mut examples = Vec::new();
    let mut rest = section;
    while let Some(tag) = rest.find(TAG) {
        let after = &rest[tag + TAG.len()..];
        let name_end = after.find('`').expect("the tag closes");
        let name = &after[..name_end];
        let code_start = after.find("```lua").expect("a lua block") + "```lua".len();
        let code_end = after[code_start..].find("```").expect("the block ends") + code_start;
        examples.push((name, &after[code_start..code_end]));
        rest = &after[code_end..];
    }
    examples
}
