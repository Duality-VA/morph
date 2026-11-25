//! Discovery tests: scanning, rejection, duplicates, and ordering.

use std::path::{Path, PathBuf};

use plugin_host::{Severity, discover};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/discovery")
        .join(name)
}

fn copy_plugin(source: &Path, target: &Path) {
    std::fs::create_dir_all(target).expect("create plugin directory");
    for file in ["plugin.toml", "init.lua"] {
        std::fs::copy(source.join(file), target.join(file)).expect("copy fixture file");
    }
}

#[test]
fn valid_plugins_are_sorted_and_bad_ones_are_diagnosed() {
    let discovery = discover(&[fixture("primary"), fixture("secondary")]);

    let ids: Vec<&str> = discovery
        .plugins
        .iter()
        .map(|plugin| plugin.manifest.id().as_str())
        .collect();
    assert_eq!(ids, ["duplicate-id", "unknown-key", "valid"]);

    assert!(
        discovery
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("invalid TOML")),
        "{:?}",
        discovery.diagnostics
    );
    assert!(
        discovery.diagnostics.iter().any(|diagnostic| diagnostic
            .message
            .contains("does not match its directory name")),
        "{:?}",
        discovery.diagnostics
    );

    let duplicate = discovery
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.message.contains("duplicate plugin id"))
        .expect("duplicate diagnostic");
    assert!(
        duplicate.message.contains("primary"),
        "{}",
        duplicate.message
    );
    assert!(
        duplicate.message.contains("secondary"),
        "{}",
        duplicate.message
    );

    let unknown = discovery
        .plugins
        .iter()
        .find(|plugin| plugin.manifest.id().as_str() == "unknown-key")
        .expect("unknown-key plugin");
    assert_eq!(unknown.warnings.len(), 1);
    assert_eq!(unknown.warnings[0].key, "category");
}

#[test]
fn a_missing_root_is_an_info_diagnostic_and_not_an_error() {
    let missing = tempfile::tempdir()
        .expect("temp dir")
        .path()
        .join("does-not-exist");
    let discovery = discover(std::slice::from_ref(&missing));

    assert!(discovery.plugins.is_empty());
    assert_eq!(discovery.diagnostics.len(), 1);
    assert_eq!(discovery.diagnostics[0].severity, Severity::Info);
    assert!(
        discovery.diagnostics[0]
            .message
            .contains(&missing.display().to_string())
    );
}

#[test]
fn an_empty_root_list_yields_no_plugins() {
    let discovery = discover(&[]);
    assert!(discovery.plugins.is_empty());
    assert!(discovery.diagnostics.is_empty());
}

#[test]
fn a_directory_without_a_manifest_is_ignored() {
    let discovery = discover(&[fixture("primary")]);
    assert!(
        !discovery
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("stray")),
        "stray directory must not produce a diagnostic"
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_manifest_is_diagnosed() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempfile::tempdir().expect("temp dir");
    let plugin_dir = temp.path().join("valid");
    copy_plugin(&fixture("primary/valid"), &plugin_dir);
    let manifest = plugin_dir.join("plugin.toml");
    std::fs::set_permissions(&manifest, std::fs::Permissions::from_mode(0o000))
        .expect("make manifest unreadable");

    if std::fs::read_to_string(&manifest).is_ok() {
        // Running as root: permissions do not apply.
        return;
    }

    let discovery = discover(std::slice::from_ref(&temp.path().to_path_buf()));
    assert!(
        discovery
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("cannot read the manifest")),
        "{:?}",
        discovery.diagnostics
    );

    std::fs::set_permissions(&manifest, std::fs::Permissions::from_mode(0o644))
        .expect("restore permissions");
}

fn is_untrusted_mount_point(message: &str) -> bool {
    message.contains("untrusted mount point") || message.contains("os error 448")
}

#[test]
fn an_entry_that_escapes_through_a_link_is_rejected() {
    let temp = tempfile::tempdir().expect("temp dir");
    let plugin_dir = temp.path().join("valid");
    copy_plugin(&fixture("primary/valid"), &plugin_dir);

    let outside = temp.path().join("outside.lua");
    std::fs::write(&outside, "return {}\n").expect("write outside file");
    let entry = plugin_dir.join("init.lua");
    std::fs::remove_file(&entry).expect("remove fixture entry");

    #[cfg(unix)]
    let created = std::os::unix::fs::symlink(&outside, &entry).is_ok();
    #[cfg(windows)]
    let created = std::os::windows::fs::symlink_file(&outside, &entry).is_ok();
    #[cfg(not(any(unix, windows)))]
    let created = false;

    if !created {
        // Windows without the symlink privilege: the platform cannot express
        // this case in a test, so skip it.
        return;
    }

    let discovery = discover(std::slice::from_ref(&temp.path().to_path_buf()));
    if discovery
        .diagnostics
        .iter()
        .any(|diagnostic| is_untrusted_mount_point(&diagnostic.message))
    {
        // Windows 11 24H2+ cannot traverse an unprivileged symlink at all, so
        // this case cannot be expressed on that machine; see the VM README.
        return;
    }
    assert!(
        discovery.diagnostics.iter().any(|diagnostic| diagnostic
            .message
            .contains("resolves outside the plugin directory")),
        "{:?}",
        discovery.diagnostics
    );
}
