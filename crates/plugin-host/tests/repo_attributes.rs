//! Checks the repository's `.gitattributes` rules that keep the demo fixtures
//! and the golden documents byte-identical on every platform
//! (Requirements 23.8 and 24.10).

use std::path::{Path, PathBuf};
use std::process::Command;

/// The repository root, resolved from this crate's manifest directory.
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Returns true when the repository has no `.git` entry, so a source archive
/// can still run the workspace tests.
fn skip_without_git() -> bool {
    let root = repo_root();
    if root.join(".git").exists() {
        return false;
    }
    eprintln!(
        "skipping: {} has no .git entry, so git attributes cannot be checked",
        root.display()
    );
    true
}

/// The `text`, `eol`, and `diff` attributes git reports for `path`.
///
/// `path` need not exist: `git check-attr` applies the patterns to the
/// spelled path, which is what lets the fixture checks run before the
/// fixtures are committed.
fn attributes(path: &str) -> Vec<(String, String)> {
    let output = Command::new("git")
        .current_dir(repo_root())
        .env("GIT_ATTR_NOSYSTEM", "1")
        .args([
            "-c",
            "core.attributesFile=",
            "check-attr",
            "text",
            "eol",
            "diff",
            "--",
            path,
        ])
        .output()
        .unwrap_or_else(|error| panic!("git check-attr could not run for {path}: {error}"));
    assert!(
        output.status.success(),
        "git check-attr exited {} for {path}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).expect("git check-attr prints UTF-8");
    let mut values: Vec<(String, String)> = text
        .lines()
        .filter_map(|line| {
            // Each line is "path: attr: value"; split from the right so a
            // Windows drive prefix in the path cannot confuse the parse.
            let mut parts = line.rsplitn(3, ": ");
            let value = parts.next()?.to_owned();
            let attribute = parts.next()?.to_owned();
            Some((attribute, value))
        })
        .collect();
    values.sort();
    values
}

/// The value of one attribute for `path`.
fn value(path: &str, attribute: &str) -> String {
    attributes(path)
        .into_iter()
        .find(|(name, _)| name == attribute)
        .unwrap_or_else(|| panic!("no `{attribute}` attribute reported for {path}"))
        .1
}

/// The repository-relative paths of the fixture files under `folder` whose
/// extension is in `extensions`, sorted.
fn fixture_paths(folder: &str, extensions: &[&str]) -> Vec<String> {
    fn walk(directory: &Path, root: &Path, extensions: &[&str], out: &mut Vec<String>) {
        let mut entries: Vec<_> = std::fs::read_dir(directory)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", directory.display()))
            .map(|entry| entry.expect("a fixture entry"))
            .collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, root, extensions, out);
            } else if let Some(extension) = path.extension().and_then(|ext| ext.to_str())
                && extensions.contains(&extension)
            {
                out.push(
                    path.strip_prefix(root)
                        .expect("under the repository root")
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    let root = repo_root();
    let directory = root.join("tests/fixtures/demo").join(folder);
    let mut paths = Vec::new();
    walk(&directory, &root, extensions, &mut paths);
    paths
}

#[test]
fn golden_shipped_json_is_pinned_to_lf() {
    if skip_without_git() {
        return;
    }
    for path in [
        "crates/plugin-host/tests/golden/view.json",
        "crates/plugin-host/tests/golden/shipped/default-explorer-details.json",
        "crates/plugin-host/tests/golden/shipped/default-explorer-tree.json",
        "crates/plugin-host/tests/golden/shipped/default-explorer-icons.json",
        "crates/plugin-host/tests/golden/shipped/notes-cards-by-tag.json",
        "crates/plugin-host/tests/golden/shipped/notes-cards-no-grouping.json",
    ] {
        assert_eq!(value(path, "text"), "set", "{path}");
        assert_eq!(value(path, "eol"), "lf", "{path}");
    }
}

#[test]
fn demo_text_fixtures_are_pinned_to_lf() {
    if skip_without_git() {
        return;
    }
    let paths: Vec<String> = fixture_paths("notes", &["md"])
        .into_iter()
        .chain(fixture_paths("mixed", &["txt", "rs", "md"]))
        .collect();
    assert!(!paths.is_empty(), "the demo text fixtures exist");
    for path in paths {
        assert_eq!(value(&path, "text"), "set", "{path}");
        assert_eq!(value(&path, "eol"), "lf", "{path}");
    }
}

#[test]
fn demo_binary_fixtures_are_marked_binary() {
    if skip_without_git() {
        return;
    }
    for path in [
        "tests/fixtures/demo/mixed/logo.png",
        "tests/fixtures/demo/mixed/report.pdf",
        "tests/fixtures/demo/mixed/bundle.zip",
    ] {
        assert_eq!(value(path, "text"), "unset", "{path}");
        assert_eq!(value(path, "diff"), "unset", "{path}");
    }
}

#[test]
fn binary_rules_follow_the_demo_text_rule() {
    if skip_without_git() {
        return;
    }
    let text = std::fs::read_to_string(repo_root().join(".gitattributes"))
        .expect(".gitattributes is readable");
    let mut text_rule = None;
    let mut binary_rules = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line == "tests/fixtures/demo/** text eol=lf" {
            text_rule = Some(index);
        } else if line.starts_with("tests/fixtures/demo/**/*.") && line.ends_with(" binary") {
            binary_rules.push((index, line.to_owned()));
        }
    }
    let text_rule = text_rule.expect("the demo text rule is present");
    assert!(
        !binary_rules.is_empty(),
        "at least one demo binary rule is present"
    );
    for (index, line) in binary_rules {
        assert!(
            index > text_rule,
            "`{line}` must follow the demo text rule so it wins"
        );
    }
}
