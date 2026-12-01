//! Requirement 12.8: each plugin records where its directory of origin lies.

use std::path::{Path, PathBuf};

use plugin_host::{PluginSource, Runtime, RuntimeConfig};

fn add_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/add")
}

fn copy_plugin(source: &Path, destination: &Path) -> PathBuf {
    std::fs::create_dir_all(destination).expect("create plugin directory");
    for file in ["plugin.toml", "init.lua"] {
        std::fs::copy(source.join(file), destination.join(file)).expect("copy fixture file");
    }
    destination.to_path_buf()
}

fn source_of(runtime: &Runtime, plugin: &str) -> PluginSource {
    runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == plugin)
        .unwrap_or_else(|| panic!("{plugin} is not known"))
        .source
}

#[test]
fn plugin_source_is_derived_from_user_root() {
    let temp = tempfile::tempdir().expect("a temporary directory");
    let user_root = temp.path().join("plugins");
    let elsewhere = temp.path().join("elsewhere");

    let bundled = add_fixtures().join("start");
    let user = copy_plugin(&add_fixtures().join("scored"), &user_root.join("scored"));
    let runtime_dir = copy_plugin(
        &add_fixtures().join("sandboxed"),
        &elsewhere.join("sandboxed"),
    );

    let (mut runtime, _responses) = Runtime::start(RuntimeConfig {
        // The user root is a plugin directory too, so discovery finds the copy.
        plugin_roots: vec![bundled, user_root.clone()],
        user_root: Some(user_root),
        ..RuntimeConfig::default()
    });

    let prepared = plugin_host::prepare_plugin(&runtime_dir).expect("prepared runtime plugin");
    runtime
        .add_plugin(prepared)
        .expect("the new plugin is added");

    assert_eq!(source_of(&runtime, "startup"), PluginSource::Bundled);
    assert_eq!(source_of(&runtime, "scored"), PluginSource::User);
    assert_eq!(source_of(&runtime, "sandboxed"), PluginSource::Runtime);

    let _ = user;
}
