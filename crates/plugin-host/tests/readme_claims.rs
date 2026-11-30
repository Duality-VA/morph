//! Checks on the README and reference documents that Requirement 29 and
//! Requirement 30 make testable: the links the README must carry, the known
//! release/package limitation, the scoped performance command, and the
//! property-test evidence file's listing.
//!
//! These tests read the repository's documentation as text. They do not load
//! plugins and need no fixtures.

use std::fs;
use std::path::{Path, PathBuf};

/// The literal release-only Performance_Check command (Requirements 26.9, 31.4).
const SCOPED_PERFORMANCE_COMMAND: &str =
    "cargo test --release -p morph --test shipped_performance -- --ignored";

/// The bare form the documentation must never give (Requirements 26.9, 31.4).
const BARE_PERFORMANCE_COMMAND: &str = "cargo test --release -- --ignored";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| {
        panic!("cannot read {}: {error}", path.display());
    })
}

fn readme() -> String {
    read(&repo_root().join("README.md"))
}

fn normalized(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn readme_links_the_plugin_readmes_and_the_plugin_spec() {
    let text = readme();

    for target in [
        "plugins/default-explorer/README.md",
        "plugins/notes/README.md",
        "docs/specs/plugin.md",
    ] {
        assert!(
            text.contains(&format!("]({target})")),
            "README.md does not link {target}"
        );
        assert!(
            repo_root().join(target).is_file(),
            "README.md links {target}, which does not exist"
        );
    }
}

#[test]
fn readme_lists_the_release_and_package_limitation() {
    let text = normalized(&readme());

    for expected in [
        "Known limitations",
        "cargo build --release -p morph",
        "make package",
        "contain no shipped plugins",
        "beside the executable",
        "searched in debug builds only",
        "holds only the binary",
    ] {
        assert!(
            text.contains(expected),
            "README.md does not state the release/package limitation; missing {expected:?}"
        );
    }
}

#[test]
fn readme_states_the_out_of_scope_items() {
    let text = normalized(&readme());
    for item in [
        "timeline plugin",
        "demo video",
        "GitHub mirror",
        "submission write-up",
    ] {
        assert!(
            text.contains(item),
            "README.md does not name {item} as out of scope"
        );
    }
}

#[test]
fn readme_marks_automated_and_unobserved_capabilities() {
    let text = normalized(&readme());
    assert!(
        text.contains("automated tests"),
        "README.md does not mark a capability observed by the automated tests"
    );
    assert!(
        text.contains("not recorded") || text.contains("not observed"),
        "README.md does not mark the unobserved manual run"
    );
}

#[test]
fn readme_gives_the_scoped_performance_command() {
    let text = readme();

    assert!(
        text.contains(SCOPED_PERFORMANCE_COMMAND),
        "README.md does not give the scoped release command {SCOPED_PERFORMANCE_COMMAND:?}"
    );
    assert!(
        !text.contains(BARE_PERFORMANCE_COMMAND),
        "README.md gives the bare command {BARE_PERFORMANCE_COMMAND:?}"
    );
}

#[test]
fn performance_test_docs_give_the_scoped_command() {
    let path = repo_root().join("crates/app/tests/shipped_performance.rs");
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));

    let module_docs: String = text
        .lines()
        .take_while(|line| {
            let line = line.trim_start();
            line.starts_with("//!") || line.is_empty()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        module_docs.contains(SCOPED_PERFORMANCE_COMMAND),
        "the module docs in {} do not give the scoped release command",
        path.display()
    );

    let ignore_start = text.find("#[ignore").unwrap_or_else(|| {
        panic!("{} has no #[ignore] attribute", path.display());
    });
    let ignore_attribute = &text[ignore_start..];
    let ignore_attribute =
        &ignore_attribute[..ignore_attribute.find(']').unwrap_or(ignore_attribute.len())];
    assert!(
        ignore_attribute.contains(SCOPED_PERFORMANCE_COMMAND),
        "the #[ignore] reason in {} does not give the scoped release command",
        path.display()
    );

    assert!(
        !text.contains(BARE_PERFORMANCE_COMMAND),
        "{} gives the bare command {BARE_PERFORMANCE_COMMAND:?}",
        path.display()
    );
}

#[test]
fn evidence_file_is_listed_in_references_readme_and_agents() {
    let root = repo_root();
    let evidence = root.join("docs/references/property-test-evidence.md");
    let evidence_exists = fs::metadata(&evidence)
        .map(|metadata| metadata.is_file())
        .unwrap_or(false);
    assert!(evidence_exists, "{} does not exist", evidence.display());

    let references = read(&root.join("docs/references/README.md"));
    assert!(
        references.contains("property-test-evidence.md"),
        "docs/references/README.md does not list property-test-evidence.md"
    );

    let agents = read(&root.join("AGENTS.md"));
    assert!(
        agents.contains("](docs/references/property-test-evidence.md)"),
        "AGENTS.md does not link docs/references/property-test-evidence.md"
    );

    let report = read(&root.join("docs/references/mor-26-completion-report.md"));
    assert!(
        report.contains("property-test-evidence.md"),
        "the completion report does not name property-test-evidence.md"
    );
}
