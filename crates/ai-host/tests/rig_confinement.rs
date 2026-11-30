//! Rig stays confined to the adapter.
//!
//! Feature: ai-panel, task 9.7.
//! **Validates: Requirements 2.9**

use std::fs;
use std::path::{Path, PathBuf};

/// The only source file allowed to name a Rig crate.
const ADAPTER: &str = "src/providers/rig.rs";

fn source_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn rust_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let entries = fs::read_dir(&dir).expect("the source directory is readable");
        for entry in entries {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

fn relative(path: &Path) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

#[test]
fn no_rig_name_appears_outside_the_adapter() {
    let root = source_root();
    let mut checked = 0;
    for path in rust_files(&root) {
        let name = relative(&path);
        let text = fs::read_to_string(&path).expect("a source file is readable");
        if name == ADAPTER {
            checked += 1;
            continue;
        }
        assert!(
            !text.contains("rig_core") && !text.contains("rig_agent") && !text.contains("rig_"),
            "{name} names a Rig crate; only {ADAPTER} may"
        );
    }
    assert_eq!(checked, 1, "the adapter source file was not found");
}

#[test]
fn the_adapter_names_no_rig_type_in_a_public_item() {
    let adapter = source_root().join("providers/rig.rs");
    let text = fs::read_to_string(&adapter).expect("the adapter is readable");
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with("pub ") {
            continue;
        }
        for token in [
            "rig_core",
            "rig_agent",
            "rig_reqwest",
            "rig_",
            "DynModel",
            "AgentRunner",
            "DynamicTool",
            "ProviderError as Rig",
        ] {
            assert!(
                !trimmed.contains(token),
                "{}:{} names a Rig item in a public signature: {line}",
                ADAPTER,
                index + 1
            );
        }
    }
}

#[test]
fn the_only_public_adapter_type_is_a_morph_type() {
    let adapter = source_root().join("providers/rig.rs");
    let text = fs::read_to_string(&adapter).expect("the adapter is readable");
    assert!(text.contains("pub struct ProviderAdapter"));
    assert!(!text.contains("pub struct Rig"));
    assert!(!text.contains("pub type Rig"));
    assert!(!text.contains("pub trait Rig"));
}
