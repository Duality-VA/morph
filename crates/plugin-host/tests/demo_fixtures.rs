//! Checks the committed demo fixtures (Requirement 23).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The repository root, resolved from this crate's manifest directory.
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The demo fixture directory.
fn demo_root() -> PathBuf {
    repo_root().join("tests/fixtures/demo")
}

/// The entries of one directory, sorted by file name.
fn entries(dir: &Path) -> Vec<std::fs::DirEntry> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", dir.display()))
        .map(|entry| entry.expect("a directory entry"))
        .collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    entries
}

/// Every file under `dir`, recursively, in sorted order.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut collected = Vec::new();
    for entry in entries(dir) {
        let path = entry.path();
        if path.is_dir() {
            collected.extend(files(&path));
        } else {
            collected.push(path);
        }
    }
    collected
}

/// The committed demo files, without the generated `projects/` copy.
fn demo_files() -> Vec<PathBuf> {
    let generated = demo_root().join("projects");
    files(&demo_root())
        .into_iter()
        .filter(|path| !path.starts_with(&generated))
        .collect()
}

/// A minimal front-matter reader for the fixture check: the `title` value and
/// the `tags` list, or `None` when the file has no closed front matter.
fn front_matter(text: &str) -> Option<(String, Vec<String>)> {
    let mut lines = text.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    let mut title = String::new();
    let mut tags = Vec::new();
    let mut block = false;
    for line in lines {
        if line.trim() == "---" {
            return Some((title, tags));
        }
        if block {
            if let Some(tag) = line.trim_start().strip_prefix("- ") {
                tags.push(tag.trim().to_owned());
                continue;
            }
            block = false;
        }
        if let Some(value) = line.strip_prefix("title:") {
            title = value.trim().trim_matches('"').trim_matches('\'').to_owned();
        } else if let Some(value) = line.strip_prefix("tags:") {
            let value = value.trim();
            if value.is_empty() {
                block = true;
            } else if let Some(inner) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
                for tag in inner.split(',') {
                    let tag = tag.trim();
                    if !tag.is_empty() {
                        tags.push(tag.to_owned());
                    }
                }
            } else {
                tags.push(value.to_owned());
            }
        }
    }
    None
}

fn is_text(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("md" | "txt" | "rs" | "pdf")
    )
}

#[test]
fn demo_fixtures_total_under_256_kib() {
    // `projects-src` is committed test data for the Projects_Example, not a
    // demo payload a person browses. Its own bound is separate.
    let projects = demo_root().join("projects-src");
    let total: u64 = demo_files()
        .iter()
        .filter(|path| !path.starts_with(&projects))
        .map(|path| std::fs::metadata(path).expect("fixture metadata").len())
        .sum();
    assert!(
        total < 256 * 1024,
        "the demo fixtures total {total} bytes, over 256 KiB"
    );
}

#[test]
fn projects_src_stays_small() {
    let total: u64 = files(&demo_root().join("projects-src"))
        .iter()
        .map(|path| std::fs::metadata(path).expect("fixture metadata").len())
        .sum();
    assert!(
        total < 2 * 1024 * 1024,
        "projects-src totals {total} bytes, over 2 MiB"
    );
}

#[test]
fn mixed_fixture_has_a_subdirectory_four_types_and_fewer_than_half_markdown() {
    let mixed = demo_root().join("mixed");
    let entries = entries(&mixed);
    assert!(
        entries.iter().any(|entry| entry.path().is_dir()),
        "the mixed fixture has a subdirectory"
    );
    let mut types = BTreeSet::new();
    let mut file_count = 0;
    let mut markdown = 0;
    for path in files(&mixed) {
        file_count += 1;
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let kind = match extension.as_str() {
            "txt" | "log" => "text",
            "png" | "jpg" | "jpeg" | "gif" | "webp" => "image",
            "pdf" => "pdf",
            "zip" | "tar" | "gz" | "zst" => "archive",
            "rs" | "toml" | "lua" => "source",
            "md" | "markdown" => "markdown",
            _ => "other",
        };
        if kind != "other" {
            types.insert(kind);
        }
        if kind == "markdown" {
            markdown += 1;
        }
    }
    assert!(file_count >= 4, "the mixed fixture has at least four files");
    assert!(
        types.len() >= 4,
        "the mixed fixture has at least four types, found {types:?}"
    );
    assert!(
        markdown * 2 < file_count,
        "{markdown} of {file_count} files are Markdown"
    );
}

#[test]
fn notes_fixture_holds_only_markdown_with_the_required_front_matter() {
    let notes = demo_root().join("notes");
    let entries = entries(&notes);
    assert!(
        entries.iter().all(|entry| entry.path().is_file()),
        "the notes fixture holds files only"
    );
    for entry in &entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        assert!(name.ends_with(".md"), "{name} is Markdown");
    }
    assert!(entries.len() >= 6, "the notes fixture holds six notes");

    let mut titled = 0;
    let mut untitled = 0;
    let mut tags: BTreeMap<String, usize> = BTreeMap::new();
    for entry in &entries {
        let text = std::fs::read_to_string(entry.path()).expect("a UTF-8 note");
        match front_matter(&text) {
            Some((title, note_tags)) => {
                if !title.trim().is_empty() && !note_tags.is_empty() {
                    titled += 1;
                }
                for tag in note_tags {
                    *tags.entry(tag).or_default() += 1;
                }
            }
            None => untitled += 1,
        }
    }
    assert!(titled >= 3, "three notes carry a title and tags");
    assert!(untitled >= 1, "one note has no front matter");
    assert!(
        tags.values().any(|&count| count >= 2),
        "two notes share a tag"
    );
}

#[test]
fn demo_fixtures_contain_no_native_absolute_path() {
    for path in demo_files() {
        if !is_text(&path) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for needle in [
            "/home/", "/Users/", "/etc/", "/tmp/", "C:\\", "D:\\", "E:\\", "\\\\", "~/",
        ] {
            assert!(
                !text.contains(needle),
                "{} contains {needle}",
                path.display()
            );
        }
    }
}

#[test]
fn no_ignore_rule_excludes_a_demo_fixture() {
    if !repo_root().join(".git").exists() {
        eprintln!("skipping: no .git entry, so ignore rules cannot be checked");
        return;
    }
    for path in demo_files() {
        let relative = path.strip_prefix(repo_root()).expect("under the root");
        let status = Command::new("git")
            .current_dir(repo_root())
            .args(["check-ignore", "-q", "--"])
            .arg(relative)
            .status()
            .expect("git check-ignore runs");
        assert_eq!(
            status.code(),
            Some(1),
            "{} is excluded by an ignore rule",
            relative.display()
        );
        let tracked = Command::new("git")
            .current_dir(repo_root())
            .args(["ls-files", "--error-unmatch", "--"])
            .arg(relative)
            .status()
            .expect("git ls-files runs");
        assert!(
            tracked.success(),
            "{} is not tracked in git",
            relative.display()
        );
    }
}
