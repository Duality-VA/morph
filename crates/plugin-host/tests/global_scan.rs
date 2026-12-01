//! The Global_Scan_Test: the shipped Lua reads only the API_Allowlist, assigns
//! no global, and names neither `_G` nor `_ENV` (Requirement 19).

mod lua_scan;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use lua_scan::scan;
use plugin_host::{Runtime, RuntimeConfig};

fn repo_plugins() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins")
}

/// The globals a plugin may read: the Sandbox base names (`plugin.md` §12),
/// the libraries, the host-installed `require` / `print` / `log` / `host`,
/// and the `plugin.md` §11 namespaces.
fn allowlist() -> BTreeSet<&'static str> {
    [
        "assert",
        "error",
        "getmetatable",
        "ipairs",
        "next",
        "pairs",
        "pcall",
        "rawequal",
        "rawlen",
        "select",
        "setmetatable",
        "tonumber",
        "tostring",
        "type",
        "xpcall",
        "_VERSION",
        "string",
        "table",
        "math",
        "utf8",
        "require",
        "print",
        "log",
        "host",
        "fs",
        "ui",
        "action",
        "fmt",
    ]
    .into_iter()
    .collect()
}

/// Every `.lua` file under `dir`, recursively, in sorted order.
fn lua_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", dir.display()))
        .map(|entry| entry.expect("a directory entry"))
        .collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            files.extend(lua_files(&path));
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("lua") {
            files.push(path);
        }
    }
    files
}

/// The failures for one source; `path` only appears in the message.
fn check_source(path: &str, source: &str) -> Vec<String> {
    let report = scan(source);
    let mut failures = Vec::new();
    for (name, line) in &report.reads {
        if !allowlist().contains(name.as_str()) {
            failures.push(format!(
                "{path}:{line}: global `{name}` is not in the API_Allowlist"
            ));
        }
    }
    for (name, line) in &report.writes {
        failures.push(format!("{path}:{line}: global `{name}` is assigned"));
    }
    for (name, line) in &report.banned {
        failures.push(format!("{path}:{line}: `{name}` is banned"));
    }
    failures
}

fn check_plugin(dir: &Path) -> Vec<String> {
    let mut failures = Vec::new();
    for path in lua_files(dir) {
        let source = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        failures.extend(check_source(&path.display().to_string(), &source));
    }
    failures
}

fn read_reports(dir: &Path) -> Vec<(PathBuf, lua_scan::ScanReport)> {
    lua_files(dir)
        .into_iter()
        .map(|path| {
            let source = std::fs::read_to_string(&path).expect("a UTF-8 Lua file");
            (path, scan(&source))
        })
        .collect()
}

/// Runs a probe plugin in the sandbox and returns `type(_G[name])` for each
/// name, read from the Load-phase log lines.
fn probe_types(names: &[&str]) -> std::collections::BTreeMap<String, String> {
    let dir = tempfile::tempdir().expect("a temporary plugin root");
    let plugin = dir.path().join("probe");
    std::fs::create_dir_all(&plugin).expect("the probe directory");
    std::fs::write(
        plugin.join("plugin.toml"),
        "id = \"probe\"\nname = \"Probe\"\nversion = \"0.1.0\"\napi_version = \"1\"\nentry = \"init.lua\"\n",
    )
    .expect("the probe manifest");
    let mut lua = String::from("local names = {\n");
    for name in names {
        lua.push_str(&format!("    \"{name}\",\n"));
    }
    lua.push_str("}\nfor _, name in ipairs(names) do\n    log.info(\"probe:\" .. name .. \"=\" .. type(_G[name]))\nend\n");
    lua.push_str("return { views = { { id = \"probe\", title = \"Probe\", matches = function() return 0 end, init = function() return {} end, render = function() return nil end } } }\n");
    std::fs::write(plugin.join("init.lua"), lua).expect("the probe entry");

    let (runtime, _responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![dir.path().to_path_buf()],
        ..RuntimeConfig::default()
    });
    let id = runtime
        .plugins()
        .into_iter()
        .find(|plugin| plugin.id.as_str() == "probe")
        .expect("the probe loaded")
        .id;
    let messages: Vec<String> = runtime
        .diagnostics(&id)
        .expect("the probe diagnostics")
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect();
    let mut types = std::collections::BTreeMap::new();
    for name in names {
        let prefix = format!("probe:{name}=");
        let message = messages
            .iter()
            .find(|message| message.starts_with(&prefix))
            .unwrap_or_else(|| panic!("no probe line for {name}: {messages:?}"));
        types.insert((*name).to_owned(), message[prefix.len()..].to_owned());
    }
    types
}

#[test]
fn comments_and_long_strings_hide_names() {
    let report = scan("-- os.exit()\n--[[ os.exit() ]]\nlocal x = 1\n");
    assert!(report.reads.is_empty(), "{:?}", report.reads);
}

#[test]
fn string_escapes_do_not_end_a_string_early() {
    let report = scan("local s = \"a\\\"b\"\n");
    assert!(report.reads.is_empty(), "{:?}", report.reads);
    assert!(report.writes.is_empty(), "{:?}", report.writes);
}

#[test]
fn numeric_forms_do_not_leak_identifiers() {
    let report = scan("local x = 0x1p4 + 1e3 + .5\n");
    assert!(report.reads.is_empty(), "{:?}", report.reads);
}

#[test]
fn local_names_are_not_globals() {
    let report = scan("local x = 1\nreturn x\n");
    assert!(report.reads.is_empty(), "{:?}", report.reads);
}

#[test]
fn function_parameters_are_local_to_the_body() {
    let report = scan("local function f(a, b) return a + b end\n");
    assert!(report.reads.is_empty(), "{:?}", report.reads);
}

#[test]
fn local_function_is_visible_in_its_own_body() {
    let report = scan("local function f() return f() end\n");
    assert!(report.reads.is_empty(), "{:?}", report.reads);
}

#[test]
fn local_initialiser_reads_the_outer_name() {
    let report = scan("local x = x\n");
    assert_eq!(report.reads, vec![("x".to_owned(), 1)]);
}

#[test]
fn for_control_variables_are_scoped_to_the_loop() {
    let report = scan("for i = 1, 10 do print(i) end\n");
    assert_eq!(report.reads, vec![("print".to_owned(), 1)]);
}

#[test]
fn repeat_until_condition_sees_body_locals() {
    let report = scan("repeat local x = 1 until x\n");
    assert!(report.reads.is_empty(), "{:?}", report.reads);
}

#[test]
fn shadowing_ends_with_the_block() {
    let report = scan("do local x = 1 end\nreturn x\n");
    assert_eq!(report.reads, vec![("x".to_owned(), 2)]);
}

#[test]
fn method_and_dotted_function_names_read_the_head_only() {
    let report = scan("function a.b:c() return 1 end\n");
    assert_eq!(report.reads, vec![("a".to_owned(), 1)]);
}

#[test]
fn table_constructor_field_names_are_not_reads() {
    let report = scan("local t = { x = 1, y }\n");
    assert_eq!(report.reads, vec![("y".to_owned(), 1)]);
}

#[test]
fn global_assignment_is_reported_as_a_write() {
    let report = scan("x = 1\n");
    assert_eq!(report.writes, vec![("x".to_owned(), 1)]);
    assert!(report.reads.is_empty(), "{:?}", report.reads);
}

#[test]
fn reads_inside_function_bodies_are_collected() {
    let report = scan("local function f() return os.time() end\n");
    assert_eq!(report.reads, vec![("os".to_owned(), 1)]);
}

#[test]
fn goto_and_labels_are_not_globals() {
    let report = scan("goto done\n::done::\n");
    assert!(report.reads.is_empty(), "{:?}", report.reads);
    assert!(report.writes.is_empty(), "{:?}", report.writes);
}

#[test]
fn attributes_const_and_close_parse() {
    let report = scan("local x <const> = 1\nlocal y <close> = nil\n");
    assert!(report.reads.is_empty(), "{:?}", report.reads);
}

#[test]
fn underscore_g_and_env_are_banned_with_line() {
    let report = scan("local x = _G\nlocal y = _ENV\n");
    assert_eq!(
        report.banned,
        vec![("_G".to_owned(), 1), ("_ENV".to_owned(), 2)]
    );
}

#[test]
fn line_numbers_survive_long_strings_and_crlf() {
    let report = scan("local s = [[\r\na\r\nb\r\n]]\r\nlocal t = os.time()\r\n");
    assert_eq!(report.reads, vec![("os".to_owned(), 5)]);
}

#[test]
fn allowlist_names_exist_in_the_sandbox() {
    let names = [
        "assert",
        "error",
        "getmetatable",
        "ipairs",
        "next",
        "pairs",
        "pcall",
        "rawequal",
        "rawlen",
        "select",
        "setmetatable",
        "tonumber",
        "tostring",
        "type",
        "xpcall",
        "_VERSION",
        "string",
        "table",
        "math",
        "utf8",
        "require",
        "print",
        "log",
        "host",
    ];
    let types = probe_types(&names);
    for name in names {
        assert_ne!(types[name], "nil", "{name} is present in the sandbox");
    }
}

#[test]
fn allowlist_excludes_removed_and_banned_names() {
    let allowlist = allowlist();
    for name in [
        "dofile",
        "loadfile",
        "load",
        "collectgarbage",
        "rawset",
        "rawget",
        "warn",
        "io",
        "os",
        "debug",
        "coroutine",
        "package",
        "_G",
        "_ENV",
    ] {
        assert!(!allowlist.contains(name), "{name} is not in the allowlist");
    }
    let removed = [
        "dofile",
        "loadfile",
        "load",
        "collectgarbage",
        "rawset",
        "rawget",
        "warn",
        "io",
        "os",
        "debug",
        "coroutine",
        "package",
    ];
    let types = probe_types(&removed);
    for name in removed {
        assert_eq!(types[name], "nil", "{name} is removed from the sandbox");
    }
    let banned = probe_types(&["_G"]);
    assert_eq!(
        banned["_G"], "table",
        "_G is present but is not in the allowlist"
    );
}

#[test]
fn default_explorer_reads_only_allowlisted_globals() {
    let dir = repo_plugins().join("default-explorer");
    let names: Vec<String> = lua_files(&dir)
        .iter()
        .map(|path| {
            path.file_name()
                .expect("a file name")
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert!(
        names.iter().any(|name| name == "init.lua"),
        "init.lua is scanned"
    );
    for view in ["details.lua", "tree.lua", "icons.lua"] {
        assert!(names.iter().any(|name| name == view), "{view} is scanned");
    }
    let failures = check_plugin(&dir);
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn default_explorer_assigns_no_global() {
    for (path, report) in read_reports(&repo_plugins().join("default-explorer")) {
        assert!(
            report.writes.is_empty(),
            "{} assigns {:?}",
            path.display(),
            report.writes
        );
    }
}

#[test]
fn default_explorer_names_neither_g_nor_env() {
    for (path, report) in read_reports(&repo_plugins().join("default-explorer")) {
        assert!(
            report.banned.is_empty(),
            "{} names {:?}",
            path.display(),
            report.banned
        );
    }
}

#[test]
fn a_global_outside_the_allowlist_is_reported_with_file_and_line() {
    let failures = check_source("probe.lua", "local x = os.time()\n");
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].contains("probe.lua:1"), "{}", failures[0]);
    assert!(failures[0].contains("os"), "{}", failures[0]);
}

#[test]
fn a_function_value_in_a_table_body_is_collected() {
    let report = scan("local view = { render = function() return ui.table {} end }\n");
    assert_eq!(report.reads, vec![("ui".to_owned(), 1)]);
}

#[test]
fn the_details_view_reads_ui() {
    let source = std::fs::read_to_string(repo_plugins().join("default-explorer/views/details.lua"))
        .expect("details.lua is readable");
    let report = scan(&source);
    let names: Vec<&str> = report.reads.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, vec!["ui"]);
    assert!(report.writes.is_empty(), "{:?}", report.writes);
    assert!(report.banned.is_empty(), "{:?}", report.banned);
}

#[test]
fn a_mixed_assignment_writes_a_name_and_reads_a_field_head() {
    let report = scan("x, t.y = 1, 2\n");
    assert_eq!(report.writes, vec![("x".to_owned(), 1)]);
    assert_eq!(report.reads, vec![("t".to_owned(), 1)]);
}

#[test]
fn a_method_body_reads_and_writes_self_locally() {
    let read = scan("function a.b:c() return self.x end\n");
    assert_eq!(read.reads, vec![("a".to_owned(), 1)]);
    let write = scan("function a.b:c() self.x = 1 end\n");
    assert!(write.writes.is_empty(), "{:?}", write.writes);
    assert_eq!(write.reads, vec![("a".to_owned(), 1)]);
}

#[test]
fn banned_names_are_reported_as_table_keys_and_fields() {
    let table = scan("local t = { _G = 1 }\n");
    assert_eq!(table.banned, vec![("_G".to_owned(), 1)]);
    let field = scan("function t._ENV() end\n");
    assert_eq!(field.banned, vec![("_ENV".to_owned(), 1)]);
}

#[test]
fn concatenation_is_not_a_number() {
    let report = scan("local x = 1..2\n");
    assert!(report.reads.is_empty(), "{:?}", report.reads);
}

#[test]
fn notes_reads_only_allowlisted_globals() {
    let dir = repo_plugins().join("notes");
    let names: Vec<String> = lua_files(&dir)
        .iter()
        .map(|path| {
            path.file_name()
                .expect("a file name")
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert!(
        names.iter().any(|name| name == "init.lua"),
        "init.lua is scanned"
    );
    for view in ["cards.lua", "front_matter.lua"] {
        assert!(names.iter().any(|name| name == view), "{view} is scanned");
    }
    let failures = check_plugin(&dir);
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn notes_assigns_no_global() {
    for (path, report) in read_reports(&repo_plugins().join("notes")) {
        assert!(
            report.writes.is_empty(),
            "{} assigns {:?}",
            path.display(),
            report.writes
        );
    }
}

#[test]
fn notes_names_neither_g_nor_env() {
    for (path, report) in read_reports(&repo_plugins().join("notes")) {
        assert!(
            report.banned.is_empty(),
            "{} names {:?}",
            path.display(),
            report.banned
        );
    }
}
