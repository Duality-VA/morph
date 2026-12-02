//! Architecture checks: no domain vocabulary or git format in product code.
//!
//! Requirement 48.11 as amended: the git-specific code lives in the Starter
//! package, and the Readers/hash/zlib layers know no document domain.

use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn source_files(directory: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", directory.display()))
        .map(|entry| entry.expect("a directory entry"))
        .collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            source_files(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

/// The source before its first `#[cfg(test)]` module; tests may use fixtures.
fn product_source(path: &Path) -> String {
    let text = std::fs::read_to_string(path).expect("a UTF-8 source file");
    match text.find("#[cfg(test)]") {
        Some(cut) => text[..cut].to_owned(),
        None => text,
    }
}

fn hits(path: &Path, words: &[&str]) -> Vec<String> {
    let text = product_source(path);
    let lower = text.to_ascii_lowercase();
    let mut found = Vec::new();
    for word in words {
        // `HEAD` is the git ref and is case-sensitive; the lowercase variable
        // `head` in a Reader is not a git name.
        let case_sensitive = word.chars().any(char::is_uppercase);
        let haystack = if case_sensitive { &text } else { &lower };
        let needle = if case_sensitive {
            (*word).to_owned()
        } else {
            word.to_ascii_lowercase()
        };
        let mut start = 0;
        while let Some(index) = haystack[start..].find(&needle) {
            let at = start + index;
            let before = haystack[..at].chars().next_back();
            let after = haystack[at + needle.len()..].chars().next();
            let whole = |character: Option<char>| {
                character.is_none_or(|character| !character.is_alphanumeric() && character != '_')
            };
            if whole(before) && whole(after) {
                found.push(format!("{}: {word}", path.display()));
                break;
            }
            start = at + needle.len();
        }
    }
    found
}

#[test]
fn the_readers_hash_and_zlib_know_no_document_domain() {
    let mut files = Vec::new();
    let plugin_src = repo_root().join("crates/plugin-host/src");
    source_files(&plugin_src.join("reader"), &mut files);
    for name in ["doc_api.rs", "hash_api.rs", "zlib_api.rs"] {
        files.push(plugin_src.join(name));
    }
    let mut found = Vec::new();
    for path in files {
        found.extend(hits(&path, &["amount", "vendor", "invoice", "game"]));
    }
    assert!(found.is_empty(), "domain words in product code: {found:?}");
}

#[test]
fn git_format_names_stay_out_of_the_product() {
    let mut files = Vec::new();
    for crate_dir in ["crates/plugin-host/src", "crates/app/src"] {
        source_files(&repo_root().join(crate_dir), &mut files);
    }
    let mut found = Vec::new();
    for path in files {
        // The one allowed hit: the user-facing Permission description names
        // `.git` as an example. That file is checked by its own tests.
        if path.ends_with("permissions.rs") {
            continue;
        }
        found.extend(hits(
            &path,
            &["git", "HEAD", "packed-refs", "DIRC", "refs/heads"],
        ));
    }
    assert!(found.is_empty(), "git names in product code: {found:?}");
}
