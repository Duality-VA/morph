//! The Boundary_Scan_Test: `engine-core` stays domain-agnostic, and the runtime
//! gives the shipped default explorer no privileged path (Req 28.4, A-32).
//!
//! # What it checks
//!
//! [`engine_core_src_names_no_plugin_id_or_content_term`] walks every `.rs` file
//! under `crates/engine-core/src/` and fails on any occurrence of a shipped
//! Plugin_Id (`default-explorer`, `notes`) or of the content-type terms `notes`,
//! `front_matter`, `markdown` and `tag`, matched as a whole word and ignoring
//! ASCII case. Tests are outside the scan's scope, so `crates/engine-core/tests/`
//! and every manifest are not read (A-32).
//!
//! [`discovery_worker_and_sandbox_do_not_name_default_explorer`] scans
//! `crates/plugin-host/src/discovery.rs`, `worker.rs` and `sandbox.rs` for the
//! text `default-explorer`, so Requirement 19.7 ("no privileged path") is
//! observed rather than asserted (19.9).
//!
//! In both scans an item attributed `#[cfg(test)]` is ignored, as the
//! requirement says, so a unit test may still name the terms it is testing.
//!
//! # How
//!
//! The test is portable Rust with no dependency: it resolves the
//! Repository_Root from `CARGO_MANIFEST_DIR/../..`, lists directories with
//! `std::fs::read_dir`, and sorts the names so a failure is reproducible. To
//! find `#[cfg(test)]` items without a parser, it builds a copy of the source
//! in which comments, string literals and character literals are blanked (so
//! their braces cannot confuse the scan) while every newline is kept, then
//! balances braces from each `#[cfg(test)]` attribute. Only the standard
//! library is used, so the scan runs in `cargo test --workspace` on Linux and
//! Windows (31.3).

use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Shipped Plugin_Ids and content-type terms that `engine-core` must not name.
/// The term list follows Requirement 28.4 and may be extended (A-32).
const ENGINE_CORE_TERMS: &[&str] = &[
    "default-explorer",
    "notes",
    "front_matter",
    "markdown",
    "tag",
];

/// The Plugin_Id of the shipped default explorer.
const DEFAULT_EXPLORER: &str = "default-explorer";

/// The three runtime sources that must load the default explorer through the
/// same code path as a third-party plugin (19.7, 19.9).
const RUNTIME_SOURCES: &[&str] = &[
    "crates/plugin-host/src/discovery.rs",
    "crates/plugin-host/src/worker.rs",
    "crates/plugin-host/src/sandbox.rs",
];

/// One forbidden occurrence in a source file.
#[derive(Debug)]
struct Finding {
    /// 1-based line number in the original source.
    line: usize,
    /// The term that matched.
    term: String,
}

impl Finding {
    fn describe(&self, path: &str) -> String {
        format!("{path}:{}: `{}`", self.line, self.term)
    }
}

/// The repository root, derived from this crate's manifest directory.
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .unwrap_or_else(|err| panic!("cannot resolve the repository root: {err}"))
}

/// Every `.rs` file below `dir`, sorted, so a failure names sources in a stable
/// order. Symlinked directories are followed; a cycle would hang, but the
/// repository has none.
fn rust_sources(dir: &Path, found: &mut Vec<PathBuf>) {
    let entries =
        fs::read_dir(dir).unwrap_or_else(|err| panic!("cannot read {}: {err}", dir.display()));
    let mut paths: Vec<PathBuf> = entries
        .map(|entry| {
            entry
                .unwrap_or_else(|err| panic!("cannot list {}: {err}", dir.display()))
                .path()
        })
        .collect();
    paths.sort();
    for path in paths {
        let file_type = fs::metadata(&path)
            .unwrap_or_else(|err| panic!("cannot stat {}: {err}", path.display()))
            .file_type();
        if file_type.is_dir() {
            rust_sources(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            // A `#[cfg(test)] mod tests;` file module is test-only, so it is
            // outside the scan just like an inline `mod tests { ... }`.
            if path.file_name().is_some_and(|name| name == "tests.rs") {
                continue;
            }
            found.push(path);
        }
    }
}

/// Reads `path` as text, failing the test when it cannot be read.
fn read_text(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()))
}

/// `path` relative to `root` with `/` as the separator, so the message reads
/// the same on every platform.
fn display_relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Replaces the bytes in `range` with spaces, keeping newlines so byte offsets
/// and line numbers still match the original text.
fn blank(bytes: &mut [u8], range: Range<usize>) {
    for byte in &mut bytes[range] {
        if *byte != b'\n' {
            *byte = b' ';
        }
    }
}

/// Whether `byte` continues a word for whole-word matching.
fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Whether the term starting (`before`) or ending at `index` sits on a word
/// boundary.
fn word_boundary(bytes: &[u8], index: usize, before: bool) -> bool {
    if before {
        index == 0 || !is_word_byte(bytes[index - 1])
    } else {
        index >= bytes.len() || !is_word_byte(bytes[index])
    }
}

/// `source` with the contents of comments, string literals, raw string
/// literals and character literals blanked, keeping newlines. Only structural
/// characters such as `{`, `}` and `#[...]` remain, which is what the
/// `#[cfg(test)]` scan needs; term matching uses the original text.
fn code_only(source: &str) -> Vec<u8> {
    let bytes = source.as_bytes();
    let mut masked = bytes.to_vec();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'/' if bytes.get(index + 1) == Some(&b'/') => {
                let start = index;
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
                blank(&mut masked, start..index);
            }
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                let start = index;
                let mut depth = 0usize;
                while index < bytes.len() {
                    if bytes[index] == b'/' && bytes.get(index + 1) == Some(&b'*') {
                        depth += 1;
                        index += 2;
                    } else if bytes[index] == b'*' && bytes.get(index + 1) == Some(&b'/') {
                        depth -= 1;
                        index += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        index += 1;
                    }
                }
                let end = index.min(masked.len());
                blank(&mut masked, start..end);
            }
            b'"' => {
                let start = index;
                index += 1;
                while index < bytes.len() {
                    match bytes[index] {
                        b'\\' => index += 2,
                        b'"' => {
                            index += 1;
                            break;
                        }
                        _ => index += 1,
                    }
                }
                let end = index.min(masked.len());
                blank(&mut masked, start..end);
            }
            b'\'' => {
                // A char literal closes immediately (`'a'`, `'\n'`, `'{'`);
                // a lifetime (`'a`) does not and stays code.
                let mut end = index + 1;
                if bytes.get(end) == Some(&b'\\') {
                    end += 2;
                } else {
                    end += 1;
                }
                if bytes.get(end) == Some(&b'\'') {
                    end += 1;
                    blank(&mut masked, index..end);
                    index = end;
                } else {
                    index += 1;
                }
            }
            _ => {
                if let Some(end) = raw_string_end(bytes, index) {
                    blank(&mut masked, index..end);
                    index = end;
                } else {
                    index += 1;
                }
            }
        }
    }
    masked
}

/// The end (exclusive) of a raw string literal starting at `start`, if one
/// does: `r"..."`, `r#"..."#`, and the `b`/`c` byte and C-string prefixes.
fn raw_string_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut index = start;
    if matches!(bytes[index], b'b' | b'c') {
        index += 1;
    }
    if bytes.get(index) != Some(&b'r') {
        return None;
    }
    index += 1;
    let mut hashes = 0usize;
    while bytes.get(index) == Some(&b'#') {
        hashes += 1;
        index += 1;
    }
    if bytes.get(index) != Some(&b'"') {
        return None;
    }
    index += 1;
    while index < bytes.len() {
        if bytes[index] == b'"' {
            let closed = (0..hashes).all(|offset| bytes.get(index + 1 + offset) == Some(&b'#'));
            if closed {
                return Some(index + 1 + hashes);
            }
        }
        index += 1;
    }
    Some(bytes.len())
}

/// The index just past the `]` that closes the attribute opening at `open`.
fn attribute_end(code: &[u8], open: usize) -> Option<usize> {
    let mut index = open + 1;
    while index < code.len() {
        if code[index] == b']' {
            return Some(index + 1);
        }
        index += 1;
    }
    None
}

/// The index just past `#[cfg(test)]` when the attribute starts at `index`.
fn cfg_test_attribute(code: &[u8], index: usize) -> Option<usize> {
    if code.get(index) != Some(&b'#') || code.get(index + 1) != Some(&b'[') {
        return None;
    }
    let close = attribute_end(code, index)?;
    let inner: Vec<u8> = code[index + 2..close - 1]
        .iter()
        .copied()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    if inner == b"cfg(test)" {
        Some(close)
    } else {
        None
    }
}

/// The index just past the braced body opened at `open`.
fn braced_end(code: &[u8], open: usize) -> usize {
    let mut depth = 0usize;
    let mut index = open;
    while index < code.len() {
        match code[index] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return index + 1;
                }
            }
            _ => {}
        }
        index += 1;
    }
    code.len()
}

/// The index just past the item that follows an attribute ending at `from`.
///
/// Further attributes are skipped first, so `#[cfg(test)] #[derive(...)]` does
/// not stop at a comma inside the second attribute. A braced item is balanced;
/// a statement or field ends at its `;` or `,`.
fn item_end(code: &[u8], from: usize) -> usize {
    let mut index = from;
    loop {
        while index < code.len() && code[index].is_ascii_whitespace() {
            index += 1;
        }
        if code.get(index) == Some(&b'#') && code.get(index + 1) == Some(&b'[') {
            match attribute_end(code, index) {
                Some(end) => {
                    index = end;
                    continue;
                }
                None => return code.len(),
            }
        }
        break;
    }
    let mut parens = 0i32;
    let mut brackets = 0i32;
    while index < code.len() {
        match code[index] {
            b'(' => parens += 1,
            b')' => parens -= 1,
            b'[' => brackets += 1,
            b']' => brackets -= 1,
            b'{' if parens == 0 && brackets == 0 => return braced_end(code, index),
            b';' | b',' if parens == 0 && brackets == 0 => return index + 1,
            _ => {}
        }
        index += 1;
    }
    code.len()
}

/// The byte ranges of `#[cfg(test)]` items in `code`, an output of
/// [`code_only`].
fn cfg_test_ranges(code: &[u8]) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut index = 0;
    while index < code.len() {
        match cfg_test_attribute(code, index) {
            Some(attribute_end) => {
                let end = item_end(code, attribute_end);
                ranges.push(index..end);
                index = end;
            }
            None => index += 1,
        }
    }
    ranges
}

/// Every occurrence of `terms` in `text`, optionally requiring whole words,
/// ignoring ASCII case, sorted by line.
fn matches_in(text: &str, terms: &[&str], whole_words: bool) -> Vec<Finding> {
    let bytes = text.as_bytes();
    let lowered = text.to_ascii_lowercase();
    let mut findings = Vec::new();
    for term in terms {
        let needle = term.to_ascii_lowercase();
        if needle.is_empty() {
            continue;
        }
        let mut from = 0;
        while let Some(offset) = lowered[from..].find(&needle) {
            let start = from + offset;
            let end = start + needle.len();
            let whole = !whole_words
                || (word_boundary(bytes, start, true) && word_boundary(bytes, end, false));
            if whole {
                findings.push(Finding {
                    line: 1 + bytes[..start].iter().filter(|byte| **byte == b'\n').count(),
                    term: (*term).to_string(),
                });
            }
            from = end;
        }
    }
    findings.sort_by(|left, right| {
        left.line
            .cmp(&right.line)
            .then_with(|| left.term.cmp(&right.term))
    });
    findings
}

/// Occurrences of `terms` in `source` outside `#[cfg(test)]` items.
fn findings(source: &str, terms: &[&str], whole_words: bool) -> Vec<Finding> {
    let code = code_only(source);
    let mut text = source.as_bytes().to_vec();
    for range in cfg_test_ranges(&code) {
        blank(&mut text, range);
    }
    let text = String::from_utf8(text)
        .unwrap_or_else(|err| panic!("a masked source is no longer UTF-8: {err}"));
    matches_in(&text, terms, whole_words)
}

#[test]
fn engine_core_src_names_no_plugin_id_or_content_term() {
    let root = repo_root();
    let src = root.join("crates").join("engine-core").join("src");
    let mut sources = Vec::new();
    rust_sources(&src, &mut sources);
    assert!(
        !sources.is_empty(),
        "no Rust sources under {}",
        src.display()
    );

    let mut failures = Vec::new();
    for path in &sources {
        let text = read_text(path);
        let name = display_relative(&root, path);
        for finding in findings(&text, ENGINE_CORE_TERMS, true) {
            failures.push(finding.describe(&name));
        }
    }

    assert!(
        failures.is_empty(),
        "engine-core names a shipped plugin id or a content-type term:\n{}",
        failures.join("\n")
    );
}

#[test]
fn discovery_worker_and_sandbox_do_not_name_default_explorer() {
    let root = repo_root();
    let mut failures = Vec::new();
    for name in RUNTIME_SOURCES {
        let path = root.join(name);
        assert!(
            path.is_file(),
            "runtime source is missing: {}",
            path.display()
        );
        let text = read_text(&path);
        for finding in findings(&text, &[DEFAULT_EXPLORER], false) {
            failures.push(finding.describe(name));
        }
    }

    assert!(
        failures.is_empty(),
        "the discovery, worker and sandbox sources name the default explorer:\n{}",
        failures.join("\n")
    );
}

#[test]
fn the_scan_ignores_cfg_test_modules() {
    let source = "\
fn load() {
    let view = \"details\";
    drop(view);
}

#[cfg(test)]
mod tests {
    #[test]
    fn terms() {
        // notes, front_matter, markdown, tag, default-explorer
        let all = [\"notes\", \"markdown\", \"Tag\"];
        assert_eq!(all.len(), 3);
    }
}

#[cfg(test)]
fn helper(a: u8, b: u8) {
    let notes = a + b;
    drop(notes);
}

fn after() {
    let leaked = \"markdown\";
    drop(leaked);
}
";

    let found = findings(source, ENGINE_CORE_TERMS, true);
    let lines: Vec<(usize, &str)> = found
        .iter()
        .map(|finding| (finding.line, finding.term.as_str()))
        .collect();
    assert_eq!(
        lines,
        vec![(23, "markdown")],
        "only the occurrence after the #[cfg(test)] module should be reported"
    );
}

#[test]
fn the_scan_matches_whole_words_only_and_ignores_case() {
    let source = "\
// line 1
// line 2
let a = \"Tag\";          // whole word, so it matches
let b = \"stage\";        // part of another word, so it does not
let c = \"tags\";         // part of another word, so it does not
let d = \"front_matter\";
let e = \"Notes\";        // ASCII case does not matter, so it matches
let f = \"notes_plugin\";
";

    let lowercase = matches_in(source, ENGINE_CORE_TERMS, true);
    let lines: Vec<(usize, &str)> = lowercase
        .iter()
        .map(|finding| (finding.line, finding.term.as_str()))
        .collect();
    assert_eq!(
        lines,
        vec![(3, "tag"), (6, "front_matter"), (7, "notes")],
        "unexpected whole-word, case-insensitive matches"
    );

    let substrings = matches_in(source, &["tag"], false);
    assert_eq!(
        substrings.len(),
        3,
        "a substring scan should also find `stage` and `tags`: {substrings:?}"
    );
}
