//! Property tests that generate inputs no fixture lists, against real
//! temporary directories.
//!
//! P1-P4 (mountinfo parsing, escape decoding, classification, root assembly)
//! live in `src/roots.rs` as unit tests. This file holds P5-P7, which need
//! `std::fs`.
//!
//! proptest is synchronous, so each property drives the async `Vfs` API
//! through one shared multi-thread tokio runtime.

#![cfg(target_os = "linux")]

use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use engine_core::{EntryKind, ListOptions, ProviderId, Vfs, VfsPath};
use engine_fs_local::provider::LocalFs;
use engine_fs_local::spi::PlatformFs;
use engine_platform_linux::LinuxPlatform;
use proptest::prelude::*;
use tempfile::TempDir;
use tokio::runtime::{Builder, Runtime};

/// The runtime shared by every property in this file.
fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime must build for property tests")
    })
}

fn local() -> ProviderId {
    ProviderId::new("local")
}

fn provider() -> LocalFs<LinuxPlatform> {
    LocalFs::new(local(), Arc::new(LinuxPlatform::new()))
}

fn vpath(path: PathBuf) -> VfsPath {
    VfsPath::new(local(), path).expect("temporary paths are absolute")
}

/// A fresh temporary directory and its canonical path. The `TempDir` must stay
/// alive for the duration of the property.
fn temp_tree() -> (TempDir, PathBuf) {
    let dir = TempDir::new().expect("temp dir");
    let root = fs::canonicalize(dir.path()).expect("canonical temp dir");
    (dir, root)
}

/// The name of file `index`, hidden when `hidden` is set.
fn file_name(index: usize, hidden: bool) -> String {
    if hidden {
        format!(".e{index:04}")
    } else {
        format!("e{index:04}")
    }
}

/// A byte string that is a valid single Linux file name.
fn valid_name() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 1..=255).prop_filter("valid file name", |bytes| {
        !bytes.contains(&b'/')
            && !bytes.contains(&0)
            && bytes.as_slice() != b"."
            && bytes.as_slice() != b".."
    })
}

/// One character a Linux name may hold: ASCII, spaces, dots, and multi-byte
/// characters.
fn name_character() -> impl Strategy<Value = char> {
    prop_oneof![
        prop::char::range('a', 'z'),
        prop::char::range('A', 'Z'),
        prop::char::range('0', '9'),
        Just(' '),
        Just('.'),
        Just('-'),
        Just('_'),
        Just('('),
        Just(')'),
        Just('#'),
        // Two- and three-byte UTF-8.
        prop::char::range('\u{a0}', '\u{2fff}'),
        // Four-byte UTF-8.
        prop::char::range('\u{10000}', '\u{10ffff}'),
    ]
}

/// A name `validate_name` accepts, built the way a user's name is: at most 255
/// bytes with no separator and no NUL, with `.` and `..` excluded by the rules.
fn accepted_name() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(name_character(), 1..=120)
        .prop_map(|chars| chars.into_iter().collect::<String>().into_bytes())
        .prop_filter("accepted by validate_name", |bytes| {
            LinuxPlatform::new()
                .validate_name(OsStr::from_bytes(bytes))
                .is_ok()
        })
}

proptest! {
    // Real file creation is slower than the in-memory fake, so keep the suite
    // fast while still varying sizes and masks.
    #![proptest_config(ProptestConfig { cases: 32, ..ProptestConfig::default() })]

    /// P5: paging a generated directory yields the visible set exactly once,
    /// with full pages except the last.
    #[test]
    fn p5_paging_covers_the_visible_set_once(
        mask in prop::collection::vec(any::<bool>(), 0..300),
        include_hidden in any::<bool>(),
        limit in 1u32..=150,
    ) {
        let (_dir, root) = temp_tree();
        let mut expected: Vec<OsString> = Vec::new();
        for (index, hidden) in mask.iter().enumerate() {
            let name = file_name(index, *hidden);
            fs::write(root.join(&name), b"").expect("write generated file");
            if !*hidden || include_hidden {
                expected.push(OsString::from(name));
            }
        }
        expected.sort();

        let fs = provider();
        let dir = vpath(root);
        let mut seen: Vec<OsString> = Vec::new();
        let mut cursor = None;
        let mut pages = 0usize;
        loop {
            pages += 1;
            prop_assert!(pages <= 400, "paging did not terminate");
            let page = runtime()
                .block_on(fs.list(
                    &dir,
                    ListOptions {
                        include_hidden,
                        follow_symlinks: false,
                        cursor: cursor.take(),
                        limit: Some(limit),
                    },
                ))
                .expect("listing a real directory must succeed");
            let is_last = page.next_cursor.is_none();
            if !is_last {
                prop_assert_eq!(page.entries.len(), limit as usize, "short page");
            }
            seen.extend(page.entries.iter().map(|entry| {
                entry
                    .path
                    .file_name()
                    .expect("an entry path has a final component")
                    .to_owned()
            }));
            cursor = page.next_cursor;
            if is_last {
                break;
            }
        }
        seen.sort();
        prop_assert_eq!(seen, expected);
    }

    /// P6: `read_at` returns the expected slice and the real file size for
    /// every offset and length, including `u64::MAX`, and never panics.
    #[test]
    fn p6_read_bounds_on_disk(
        length in 0usize..256,
        offset in prop_oneof![0u64..300, Just(u64::MAX)],
        max_bytes in 0u64..300,
    ) {
        let (_dir, root) = temp_tree();
        let path = root.join("data");
        let content: Vec<u8> = (0..length).map(|index| (index % 251) as u8).collect();
        fs::write(&path, &content).expect("write generated file");

        let read = LinuxPlatform::new()
            .read_at(&path, offset, max_bytes)
            .expect("read_at must not fail on a regular file");

        let start = usize::try_from(offset.min(length as u64)).expect("bounded by length");
        let end = usize::try_from(offset.saturating_add(max_bytes).min(length as u64))
            .expect("bounded by length");
        prop_assert_eq!(read.bytes, content[start..end].to_vec());
        prop_assert_eq!(read.file_size, length as u64);
    }

    /// P7: a generated byte name is listed as the same `OsString`, with
    /// `hidden` equal to whether it starts with a dot.
    #[test]
    fn p7_native_names_and_the_dotfile_rule(name in valid_name()) {
        let (_dir, root) = temp_tree();
        let native = OsStr::from_bytes(&name);
        fs::write(root.join(native), b"x").expect("write generated file");

        let mut cursor = LinuxPlatform::new()
            .open_dir(&root)
            .expect("open_dir must succeed");
        let batch = cursor.next_batch(8).expect("next_batch must succeed");
        prop_assert_eq!(batch.len(), 1, "only one entry was created");
        prop_assert_eq!(batch[0].name.as_bytes(), name.as_slice());

        let meta = batch[0].meta.as_ref().expect("metadata is filled");
        prop_assert_eq!(meta.hidden, name.starts_with(b"."));
    }
}

proptest! {
    // The property creates one real directory per case, so the suite stays
    // quick while still above the 100 cases Requirement 24 asks for.
    #![proptest_config(ProptestConfig {
        cases: 120,
        ..ProptestConfig::default()
    })]

    /// Feature: engine-operations, Property 5: Accepted names are creatable on Linux
    ///
    /// A name [`LinuxPlatform::validate_name`] accepts can be created as a
    /// directory, and the listing reports the same bytes back. The generator's
    /// filter is `validate_name` itself, so a case that runs is always a name
    /// the platform promised to accept.
    ///
    /// **Validates: Requirements 5.2, 5.11, 24.5**
    #[test]
    fn accepted_names_are_creatable_on_linux(name in accepted_name()) {
        let (_dir, root) = temp_tree();
        let platform = LinuxPlatform::new();
        let native = OsStr::from_bytes(&name);
        prop_assert_eq!(platform.validate_name(native), Ok(()));

        platform
            .create_dir(&root.join(native))
            .expect("an accepted name must be creatable");

        let mut cursor = platform.open_dir(&root).expect("open_dir must succeed");
        let batch = cursor.next_batch(16).expect("next_batch must succeed");
        prop_assert_eq!(batch.len(), 1, "exactly one directory was created");
        prop_assert_eq!(batch[0].name.as_bytes(), name.as_slice());
        let meta = batch[0].meta.as_ref().expect("metadata is filled");
        prop_assert_eq!(meta.kind, EntryKind::Directory);
    }
}
