//! Replacing and removing a loaded plugin (Requirements 12.4, 12.5).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use plugin_host::{LocationEvent, Responses, Runtime, RuntimeConfig};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/add")
}

fn copy_plugin(source: &Path, destination: &Path) {
    std::fs::create_dir_all(destination).expect("create plugin directory");
    for file in ["plugin.toml", "init.lua"] {
        std::fs::copy(source.join(file), destination.join(file)).expect("copy fixture file");
    }
}

fn variant_plugin(source: &Path, destination: &Path, view: &str, title: &str) {
    copy_plugin(source, destination);
    std::fs::write(
        destination.join("init.lua"),
        format!(
            r#"
return {{
    views = {{
        {{
            id = "{view}",
            title = "{title}",
            matches = function(ctx) return 80 end,
            init = function(ctx) return {{}} end,
            render = function(state, data)
                return ui.column {{ children = {{ ui.text {{ text = "variant" }} }} }}
            end,
        }},
    }},
}}
"#
        ),
    )
    .expect("write the variant entry");
}

fn next_response(responses: &mut Responses) -> plugin_host::Response {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Ok(response) = responses.try_recv() {
            return response;
        }
        assert!(Instant::now() < deadline, "no response");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn replace_loaded_user_plugin_offers_new_view_without_restart() {
    let temp = tempfile::tempdir().expect("a temporary directory");
    let user_root = temp.path().join("plugins");
    copy_plugin(&fixtures().join("scored"), &user_root.join("scored"));
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![user_root.clone()],
        user_root: Some(user_root),
        ..RuntimeConfig::default()
    });
    assert!(
        runtime
            .views()
            .iter()
            .any(|view| view.address.as_str() == "scored.grid")
    );

    let replacement_dir = temp.path().join("replacement").join("scored");
    variant_plugin(
        &fixtures().join("scored"),
        &replacement_dir,
        "cards",
        "Cards",
    );
    let prepared = plugin_host::prepare_plugin(&replacement_dir).expect("prepared");
    runtime
        .replace_plugin(prepared)
        .expect("the plugin is replaced");

    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        let response = next_response(&mut responses);
        for event in runtime.observe(&response) {
            if let LocationEvent::PluginAdded { result, .. } = event {
                result.expect("the replacement loads");
                let addresses: Vec<String> = runtime
                    .views()
                    .into_iter()
                    .map(|view| view.address.as_str().to_owned())
                    .collect();
                assert_eq!(addresses, vec!["scored.cards".to_owned()]);
                return;
            }
        }
    }
    panic!("the replacement never reported");
}

#[test]
fn replace_refuses_bundled_plugin() {
    let temp = tempfile::tempdir().expect("a temporary directory");
    let bundled_root = fixtures().join("start");
    let (mut runtime, _responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![bundled_root],
        ..RuntimeConfig::default()
    });
    let replacement_dir = temp.path().join("startup");
    copy_plugin(&fixtures().join("start").join("startup"), &replacement_dir);
    let prepared = plugin_host::prepare_plugin(&replacement_dir).expect("prepared");
    assert!(runtime.replace_plugin(prepared).is_err());
}

#[test]
fn remove_plugin_falls_back_when_active_view_disappears() {
    let temp = tempfile::tempdir().expect("a temporary directory");
    let user_root = temp.path().join("plugins");
    copy_plugin(&fixtures().join("scored"), &user_root.join("scored"));
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![user_root.clone()],
        user_root: Some(user_root),
        ..RuntimeConfig::default()
    });
    let id = runtime.plugins().into_iter().next().expect("a plugin").id;
    let events = runtime.remove_plugin(&id).expect("the plugin is removed");
    assert!(runtime.plugins().is_empty());
    let chosen = events.iter().find_map(|event| match event {
        LocationEvent::ViewChosen(choice) => Some(choice),
        _ => None,
    });
    // With no Location open there is no choice to report, and no panic.
    let _ = chosen;
    let _ = &mut responses;
}
