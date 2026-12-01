//! The Demo_Fixtures and the Repository_Root's shipped plugins.
//!
//! The boundary and selection tests run over the same bytes the golden tests
//! describe (Requirements 25.5, 27.7): the Mixed_Fixture and the Notes_Fixture
//! are served from a `FakePlatform`, and the plugin roots point at the
//! Repository_Root's `plugins/` directory or at a temporary copy of one
//! plugin. Nothing here writes to the repository.

use std::fs;
use std::path::{Path, PathBuf};

use engine_core::RootKind;
use engine_fs_local::testing::{FakePlatform, FakePlatformBuilder};

/// The folders of `tests/fixtures/demo` the tests load, in name order.
const DEMO_FIXTURES: [&str; 2] = ["mixed", "notes"];

/// The Repository_Root, found from this crate's manifest directory.
#[must_use]
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// The Repository_Root's `plugins/` directory, holding the shipped plugins.
#[must_use]
pub fn repo_plugins() -> PathBuf {
    repo_root().join("plugins")
}

/// The committed Demo_Fixtures under `tests/fixtures/demo`.
#[must_use]
pub fn demo_fixtures() -> PathBuf {
    repo_root().join("tests").join("fixtures").join("demo")
}

/// A `FakePlatform` holding the Mixed_Fixture and the Notes_Fixture under
/// `home/`, with `home` as the Home root.
///
/// The tree is built from the committed bytes with `std::path`, one file at a
/// time, and every directory listing is sorted, so the fixture does not depend
/// on the host's enumeration order (Requirement 26.13).
#[must_use]
pub fn demo_platform() -> FakePlatform {
    let mut builder = FakePlatform::builder().dir("home");
    for folder in DEMO_FIXTURES {
        builder = add_tree(
            builder,
            &demo_fixtures().join(folder),
            Path::new("home").join(folder),
        );
    }
    // A synthetic half-Markdown folder: one note and one text file, so
    // `notes.cards` scores exactly 60 (Requirement 20.4).
    builder = builder
        .file("home/half/a.md", "---\ntitle: Half\n---\nbody\n")
        .file("home/half/b.txt", "text\n");
    builder.add_root("home", None, RootKind::Home).build()
}

/// Copies the directory tree at `source` into `target`.
///
/// The boundary test copies `plugins/notes` here instead of pointing at the
/// repository, so `plugins/default-explorer/` is never touched (Requirement
/// 25.6).
///
/// # Errors
///
/// Fails when a directory cannot be read or created, or a file cannot be
/// copied.
pub fn copy_dir(source: &Path, target: &Path) -> std::io::Result<()> {
    fs::create_dir_all(target)?;
    for entry in sorted_entries(source)? {
        let destination = target.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &destination)?;
        } else {
            fs::copy(entry.path(), destination)?;
        }
    }
    Ok(())
}

/// Adds `source` as a directory tree at `destination`, sorted by name.
fn add_tree(
    mut builder: FakePlatformBuilder,
    source: &Path,
    destination: PathBuf,
) -> FakePlatformBuilder {
    builder = builder.dir(&destination);
    let entries = sorted_entries(source).unwrap_or_else(|error| {
        panic!("the demo fixture {} is readable: {error}", source.display())
    });
    for entry in entries {
        let target = destination.join(entry.file_name());
        if entry
            .file_type()
            .unwrap_or_else(|error| {
                panic!(
                    "the demo fixture entry {} has a file type: {error}",
                    entry.path().display()
                )
            })
            .is_dir()
        {
            builder = add_tree(builder, &entry.path(), target);
        } else {
            let bytes = fs::read(entry.path()).unwrap_or_else(|error| {
                panic!(
                    "the demo fixture file {} is readable: {error}",
                    entry.path().display()
                )
            });
            builder = builder.file(target, bytes);
        }
    }
    builder
}

/// The entries of `directory`, sorted by file name.
fn sorted_entries(directory: &Path) -> std::io::Result<Vec<fs::DirEntry>> {
    let mut entries = fs::read_dir(directory)?.collect::<Result<Vec<_>, std::io::Error>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    Ok(entries)
}
