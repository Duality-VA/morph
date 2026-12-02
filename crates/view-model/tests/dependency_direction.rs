//! The dependency-direction contract, enforced from `cargo metadata`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn host_triple() -> String {
    let output = Command::new("rustc")
        .arg("-vV")
        .output()
        .expect("rustc can be run");

    assert!(output.status.success(), "rustc -vV failed");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .expect("rustc reports its host")
        .to_owned()
}

fn metadata() -> Value {
    let host = host_triple();
    let output = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--offline",
            "--filter-platform",
            &host,
        ])
        .output()
        .expect("cargo metadata can be run");

    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("cargo metadata is JSON")
}

fn names(metadata: &Value) -> BTreeMap<String, String> {
    metadata["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .map(|package| {
            (
                package["id"].as_str().expect("package id").to_owned(),
                package["name"].as_str().expect("package name").to_owned(),
            )
        })
        .collect()
}

fn workspace_names(metadata: &Value, names: &BTreeMap<String, String>) -> BTreeSet<String> {
    metadata["workspace_members"]
        .as_array()
        .expect("workspace members")
        .iter()
        .filter_map(|id| id.as_str().and_then(|id| names.get(id).cloned()))
        .collect()
}

fn id_of(names: &BTreeMap<String, String>, wanted: &str) -> String {
    names
        .iter()
        .find_map(|(id, name)| (name == wanted).then(|| id.clone()))
        .unwrap_or_else(|| panic!("package {wanted} is missing"))
}

fn is_normal(dep: &Value) -> bool {
    dep["dep_kinds"]
        .as_array()
        .is_none_or(|kinds| kinds.iter().any(|kind| kind["kind"].is_null()))
}

fn is_included(dep: &Value) -> bool {
    dep["dep_kinds"].as_array().is_none_or(|kinds| {
        kinds
            .iter()
            .any(|kind| kind["kind"].is_null() || kind["kind"].as_str() == Some("build"))
    })
}

fn closure(
    root: &str,
    metadata: &Value,
    names: &BTreeMap<String, String>,
) -> BTreeMap<String, Vec<String>> {
    let edges: BTreeMap<&str, Vec<&str>> = metadata["resolve"]["nodes"]
        .as_array()
        .expect("resolve nodes")
        .iter()
        .map(|node| {
            let id = node["id"].as_str().expect("node id");
            let deps = node["deps"]
                .as_array()
                .expect("node deps")
                .iter()
                .filter(|dep| is_included(dep))
                .filter_map(|dep| dep["pkg"].as_str())
                .collect();
            (id, deps)
        })
        .collect();

    let mut paths: BTreeMap<String, Vec<String>> = BTreeMap::new();
    paths.insert(
        root.to_owned(),
        vec![names.get(root).expect("root package").clone()],
    );
    let mut queue = VecDeque::from([root.to_owned()]);

    while let Some(id) = queue.pop_front() {
        for dependency in edges.get(id.as_str()).into_iter().flatten() {
            if paths.contains_key(*dependency) {
                continue;
            }
            let mut path = paths[&id].clone();
            path.push(names.get(*dependency).expect("dependency package").clone());
            paths.insert((*dependency).to_owned(), path);
            queue.push_back((*dependency).to_owned());
        }
    }

    paths.remove(root);
    paths
}

fn assert_absent(
    label: &str,
    closure: &BTreeMap<String, Vec<String>>,
    forbidden: impl Fn(&str) -> bool,
) {
    let failures = closure
        .iter()
        .filter(|(_, path)| path.last().is_some_and(|name| forbidden(name)))
        .map(|(_, path)| path.join(" -> "))
        .collect::<Vec<_>>();

    assert!(
        failures.is_empty(),
        "{label} closure contains a forbidden package:\n{}",
        failures.join("\n")
    );
}

fn is_iced(name: &str) -> bool {
    name == "iced" || name.starts_with("iced_")
}

fn is_mlua(name: &str) -> bool {
    name.starts_with("mlua")
}

fn is_view(name: &str) -> bool {
    name.starts_with("view-")
}

fn is_platform(name: &str) -> bool {
    name.starts_with("engine-platform-")
}

fn normal_deps(id: &str, metadata: &Value, names: &BTreeMap<String, String>) -> BTreeSet<String> {
    metadata["resolve"]["nodes"]
        .as_array()
        .expect("resolve nodes")
        .iter()
        .find(|node| node["id"].as_str() == Some(id))
        .expect("resolve node")["deps"]
        .as_array()
        .expect("node deps")
        .iter()
        .filter(|dep| is_normal(dep))
        .filter_map(|dep| dep["pkg"].as_str().and_then(|id| names.get(id)))
        .cloned()
        .collect()
}

#[test]
fn dependency_rules_hold() {
    let metadata = metadata();
    let names = names(&metadata);
    let workspace = workspace_names(&metadata, &names);

    let view_model = id_of(&names, "view-model");
    let view_host = id_of(&names, "view-host");
    let plugin_host = id_of(&names, "plugin-host");
    let engine_core = id_of(&names, "engine-core");
    let ai_host = id_of(&names, "ai-host");

    let direct = metadata["resolve"]["nodes"]
        .as_array()
        .expect("resolve nodes")
        .iter()
        .find(|node| node["id"].as_str() == Some(view_model.as_str()))
        .expect("view-model node")["deps"]
        .as_array()
        .expect("view-model deps")
        .iter()
        .filter(|dep| is_normal(dep))
        .filter_map(|dep| dep["pkg"].as_str().and_then(|id| names.get(id)))
        .cloned()
        .collect::<BTreeSet<_>>();
    assert_eq!(
        direct,
        BTreeSet::from(["thiserror".to_owned(), "toml".to_owned()])
    );

    // `ai-host` may depend on no other workspace crate than `engine-core` and
    // `view-model`, and its closure must stay clear of UI, Lua, plugin and
    // filesystem-provider crates.
    let ai_host_direct = normal_deps(&ai_host, &metadata, &names);
    let ai_host_workspace: BTreeSet<String> = ai_host_direct
        .iter()
        .filter(|name| workspace.contains(*name))
        .cloned()
        .collect();
    assert_eq!(
        ai_host_workspace,
        BTreeSet::from(["engine-core".to_owned(), "view-model".to_owned()])
    );
    let ai_host_closure = closure(&ai_host, &metadata, &names);
    assert_absent("ai-host", &ai_host_closure, |name| {
        is_iced(name)
            || is_mlua(name)
            || name == "view-host"
            || name == "plugin-host"
            || name == "engine-fs-local"
            || is_platform(name)
            || name == "app"
            || name == "morph"
    });

    // Only the Shell may depend on `ai-host` directly.
    for id in metadata["workspace_members"]
        .as_array()
        .expect("workspace members")
        .iter()
        .filter_map(|id| id.as_str())
    {
        let owner = names.get(id).expect("workspace member name");
        let deps = normal_deps(id, &metadata, &names);
        if deps.contains("ai-host") {
            assert_eq!(
                owner, "morph",
                "{owner} depends directly on ai-host; only morph may"
            );
        }
    }

    let view_model = closure(&view_model, &metadata, &names);
    assert_absent("view-model", &view_model, |name| {
        is_iced(name) || is_mlua(name) || name == "tokio" || workspace.contains(name)
    });

    let view_host = closure(&view_host, &metadata, &names);
    assert_absent("view-host", &view_host, |name| {
        name == "plugin-host" || name == "ai-host" || is_mlua(name)
    });

    let plugin_host_direct = normal_deps(&plugin_host, &metadata, &names);
    assert_eq!(
        plugin_host_direct,
        BTreeSet::from([
            "calamine".to_owned(),
            "cfb".to_owned(),
            "csv".to_owned(),
            "engine-core".to_owned(),
            "flate2".to_owned(),
            "imagesize".to_owned(),
            "kamadak-exif".to_owned(),
            "lopdf".to_owned(),
            "md-5".to_owned(),
            "mlua".to_owned(),
            "quick-xml".to_owned(),
            "serde".to_owned(),
            "serde_json".to_owned(),
            "sha1".to_owned(),
            "sha2".to_owned(),
            "tar".to_owned(),
            "thiserror".to_owned(),
            "tokio".to_owned(),
            "toml".to_owned(),
            "view-model".to_owned(),
            "zip".to_owned(),
        ])
    );

    let plugin_host = closure(&plugin_host, &metadata, &names);
    assert_absent("plugin-host", &plugin_host, |name| {
        name == "view-host"
            || name == "ai-host"
            || is_iced(name)
            || name == "app"
            || name == "engine-fs-local"
            || name == "engine-platform-linux"
            || name == "engine-platform-windows"
    });

    let engine_core = closure(&engine_core, &metadata, &names);
    assert_absent("engine-core", &engine_core, |name| {
        is_view(name)
            || name == "plugin-host"
            || name == "ai-host"
            || is_iced(name)
            || is_mlua(name)
    });
}

fn rust_files(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory).expect("read source directory") {
        let entry = entry.expect("source entry");
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

#[test]
fn ui_sources_do_not_use_std_fs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    rust_files(&root.join("crates/view-model/src"), &mut files);
    rust_files(&root.join("crates/view-host/src"), &mut files);

    for file in files {
        let text = std::fs::read_to_string(&file).expect("read source file");
        assert!(
            !text.contains("std::fs"),
            "{} contains std::fs",
            file.display()
        );
    }
}
