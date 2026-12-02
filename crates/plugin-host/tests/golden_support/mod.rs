//! Shared helpers for the shipped-view golden tests (Requirement 24).

use std::path::{Path, PathBuf};

use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, ProviderId, Timestamp, VfsPath};
use engine_fs_local::testing::FakePlatform;
use plugin_host::ViewNode;

/// One entry of a Page_Description.
#[derive(Clone, Copy)]
pub struct Record {
    /// The display name.
    pub name: &'static str,
    /// The entry kind.
    pub kind: EntryKind,
    /// The file size, or `None` for a directory.
    pub size: Option<u64>,
    /// The modification time in Unix epoch milliseconds.
    pub modified: i64,
}

/// A Page_Description: the entries a Golden_Test feeds to the Runtime.
pub struct PageDescription {
    /// The fixture folder under `tests/fixtures/demo/`.
    pub folder: &'static str,
    /// The records, one per entry.
    pub records: &'static [Record],
}

impl PageDescription {
    /// The `DirectoryPage` under `root`.
    pub fn page(&self, root: &Path) -> DirectoryPage {
        let directory = root.join(self.folder);
        DirectoryPage {
            path: VfsPath::new(ProviderId::new("fake"), directory.clone())
                .expect("an absolute location"),
            entries: self
                .records
                .iter()
                .map(|record| Entry {
                    id: EntryId::new(record.name),
                    path: VfsPath::new(ProviderId::new("fake"), directory.join(record.name))
                        .expect("an absolute entry path"),
                    display_name: record.name.to_owned(),
                    kind: record.kind,
                    size: record.size,
                    modified_at: Some(Timestamp::from_millis(record.modified)),
                    created_at: None,
                    accessed_at: None,
                    readonly: false,
                    hidden: false,
                    symlink_target: None,
                    details: Default::default(),
                })
                .collect(),
            next_cursor: None,
        }
    }

    /// Asserts that the description's names equal the fixture folder's names.
    pub fn assert_names_match_folder(&self) {
        let directory = fixture_dir(self.folder);
        let mut found: Vec<String> = std::fs::read_dir(&directory)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", directory.display()))
            .map(|entry| {
                entry
                    .expect("a directory entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        found.sort();
        let mut described: Vec<String> = self
            .records
            .iter()
            .map(|record| record.name.to_owned())
            .collect();
        described.sort();
        assert_eq!(
            described,
            found,
            "the Page_Description names must match {}",
            directory.display()
        );
    }
}

/// The repository root.
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The repository `plugins/` directory.
pub fn repo_plugins() -> PathBuf {
    repo_root().join("plugins")
}

/// A fixture folder under `tests/fixtures/demo/`.
pub fn fixture_dir(folder: &str) -> PathBuf {
    repo_root().join("tests/fixtures/demo").join(folder)
}

/// A `FakePlatform` holding the committed bytes of one fixture folder.
pub fn fixture_platform(folder: &str) -> FakePlatform {
    let directory = fixture_dir(folder);
    let mut builder = FakePlatform::builder();
    for path in fixture_files(&directory) {
        let relative = path.strip_prefix(&directory).expect("under the fixture");
        let bytes = std::fs::read(&path).expect("the fixture bytes");
        builder = builder.file(Path::new(folder).join(relative), bytes);
    }
    builder.build()
}

fn fixture_files(directory: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut entries: Vec<_> = std::fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", directory.display()))
        .map(|entry| entry.expect("a directory entry"))
        .collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            files.extend(fixture_files(&path));
        } else {
            files.push(path);
        }
    }
    files
}

/// Writes or compares one golden document.
pub fn check_golden(name: &str, node: &ViewNode) {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/shipped");
    let update = std::env::var_os("MORPH_UPDATE_GOLDEN").is_some();
    check_golden_in(&directory, name, node, update);
}

fn check_golden_in(directory: &Path, name: &str, node: &ViewNode, update: bool) {
    std::fs::create_dir_all(directory).expect("the golden directory");
    let path = directory.join(format!("{name}.json"));
    let actual = plugin_host::print::canonical_json(node);
    if update {
        std::fs::write(&path, actual.as_bytes()).expect("the golden file");
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    // Git may check the committed file out with CRLF on Windows.
    let expected = expected.replace("\r\n", "\n");
    if actual != expected {
        let detail = first_difference(&expected, &actual)
            .unwrap_or_else(|| "the documents differ".to_owned());
        panic!("golden {} differs: {detail}", path.display());
    }
}

/// Names the first differing JSON path, or a line when the shape differs.
pub fn first_difference(expected: &str, actual: &str) -> Option<String> {
    let expected_lines: Vec<&str> = expected.lines().collect();
    let actual_lines: Vec<&str> = actual.lines().collect();
    for (index, (left, right)) in expected_lines.iter().zip(actual_lines.iter()).enumerate() {
        if left != right {
            let path = json_path(&expected_lines, index);
            return Some(format!(
                "{path} (line {}): expected `{}`, found `{}`",
                index + 1,
                left.trim(),
                right.trim()
            ));
        }
    }
    if expected_lines.len() != actual_lines.len() {
        return Some(format!(
            "line count: expected {}, found {}",
            expected_lines.len(),
            actual_lines.len()
        ));
    }
    None
}

/// The key path of the line at `index`, from the printer's indentation.
fn json_path(lines: &[&str], index: usize) -> String {
    let mut stack: Vec<(usize, String)> = Vec::new();
    for line in &lines[..=index] {
        let indent = line.len() - line.trim_start().len();
        let Some(key) = json_key(line.trim_start()) else {
            continue;
        };
        while stack.last().is_some_and(|(depth, _)| *depth >= indent) {
            stack.pop();
        }
        stack.push((indent, key));
    }
    if stack.is_empty() {
        "root".to_owned()
    } else {
        stack
            .iter()
            .map(|(_, key)| key.as_str())
            .collect::<Vec<_>>()
            .join(".")
    }
}

/// The `"key":` at the start of a canonical JSON line.
fn json_key(line: &str) -> Option<String> {
    let rest = line.strip_prefix('"')?;
    let end = rest.find('"')?;
    let after = rest[end + 1..].trim_start();
    if after.starts_with(':') {
        Some(rest[..end].to_owned())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_difference_names_the_changed_node_path() {
        let expected = "{\n  \"a\": {\n    \"b\": 1\n  }\n}\n";
        let actual = "{\n  \"a\": {\n    \"b\": 2\n  }\n}\n";
        let detail = first_difference(expected, actual).expect("a difference");
        assert!(detail.contains("a.b"), "{detail}");
    }

    #[test]
    fn the_update_switch_writes_instead_of_comparing() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let node = ViewNode::Divider;
        check_golden_in(directory.path(), "sample", &node, true);
        let path = directory.path().join("sample.json");
        assert!(path.exists(), "the update mode writes the file");
        let written = std::fs::read_to_string(&path).expect("the written golden");
        assert!(written.contains("divider"), "{written}");
    }
}
