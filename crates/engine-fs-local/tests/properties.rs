//! Property tests for `LocalFs`, run against `FakePlatform`.
//!
//! proptest is synchronous, so each property drives the async `Vfs` API
//! through one shared multi-thread tokio runtime.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::sync::{Arc, OnceLock};

use engine_core::{EntryId, ListOptions, ProviderId, ReadOptions, Vfs, VfsPath};
use engine_fs_local::provider::{LocalFs, LocalFsConfig};
use engine_fs_local::spi::PlatformFs;
use engine_fs_local::testing::FakePlatform;
use proptest::prelude::*;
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

fn vfs_path(relative: &str) -> VfsPath {
    VfsPath::new(local(), FakePlatform::path(relative)).expect("fake paths are absolute")
}

// ---------------------------------------------------------------------------
// P1: Pagination coverage
// ---------------------------------------------------------------------------

/// A hidden mask with a generated density, so that all-visible, all-hidden and
/// mixed directories are all common. Its length is the entry count (0..600).
fn hidden_mask() -> impl Strategy<Value = Vec<bool>> {
    prop_oneof![
        Just(0u32),
        Just(1u32),
        Just(50u32),
        Just(100u32),
        0u32..=100u32
    ]
    .prop_flat_map(|percent| {
        prop::collection::vec((0u32..100).prop_map(move |roll| roll < percent), 0..600)
    })
}

/// `None`, `Some(0)`, small limits (to force many pages), and 1..1500, which
/// crosses the default (200) and the maximum (1000) page sizes.
fn limit() -> impl Strategy<Value = Option<u32>> {
    prop_oneof![
        Just(None),
        Just(Some(0)),
        (1u32..40).prop_map(Some),
        (1u32..1500).prop_map(Some),
    ]
}

/// A batch-size pattern for the fake cursor. Zero is allowed: the builder
/// raises it to 1.
fn batch_sizes() -> impl Strategy<Value = Vec<usize>> {
    prop::collection::vec(0usize..300, 0..5)
}

/// Pages `dir` to exhaustion and returns every page's native names, hidden
/// flags and `next_cursor`.
async fn page_to_exhaustion(
    fs: &LocalFs<FakePlatform>,
    dir: &VfsPath,
    include_hidden: bool,
    limit: Option<u32>,
    max_pages: usize,
) -> Vec<(Vec<OsString>, Vec<bool>, Option<String>)> {
    let mut pages = Vec::new();
    let mut cursor = None;
    loop {
        let page = fs
            .list(
                dir,
                ListOptions {
                    include_hidden,
                    follow_symlinks: false,
                    cursor: cursor.take(),
                    limit,
                },
            )
            .await
            .expect("listing a fake directory must succeed");
        let names = page
            .entries
            .iter()
            .map(|entry| {
                entry
                    .path
                    .as_path()
                    .file_name()
                    .expect("an entry path has a final component")
                    .to_owned()
            })
            .collect();
        let hidden = page.entries.iter().map(|entry| entry.hidden).collect();
        cursor = page.next_cursor.clone();
        pages.push((names, hidden, page.next_cursor));
        if cursor.is_none() {
            return pages;
        }
        assert!(
            pages.len() <= max_pages,
            "paging did not terminate within {max_pages} pages"
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    // Property P1: Pagination coverage
    // **Validates: Requirements 6.3, 6.4, 7.1, 7.3**
    #[test]
    fn pagination_covers_the_visible_set_exactly(
        mask in hidden_mask(),
        include_hidden in any::<bool>(),
        limit in limit(),
        batches in batch_sizes(),
    ) {
        let config = LocalFsConfig::default();
        let platform = FakePlatform::builder()
            .bulk("d", mask.len(), |i| mask[i])
            .batch_sizes(batches)
            .build();
        let fs = LocalFs::new(local(), Arc::new(platform));
        let dir = vfs_path("d");

        // The names `bulk` gives to the entries that must be visible.
        let mut expected: Vec<OsString> = mask
            .iter()
            .enumerate()
            .filter(|(_, hidden)| include_hidden || !**hidden)
            .map(|(i, _)| OsString::from(format!("e{i:05}")))
            .collect();
        expected.sort();

        let effective = limit
            .unwrap_or(config.default_page_size)
            .clamp(1, config.max_page_size) as usize;
        let max_pages = expected.len() / effective + 2;

        let pages = runtime().block_on(page_to_exhaustion(
            &fs, &dir, include_hidden, limit, max_pages,
        ));

        // Pages joined equal the visible set as multisets of native names.
        let mut joined: Vec<OsString> =
            pages.iter().flat_map(|(names, _, _)| names.iter().cloned()).collect();
        joined.sort();
        prop_assert_eq!(&joined, &expected);

        let last = pages.len() - 1;
        for (index, (names, hidden, next_cursor)) in pages.iter().enumerate() {
            if index < last {
                // Every page except the last is exactly full and has a cursor.
                prop_assert_eq!(names.len(), effective, "page {} is not full", index);
                prop_assert!(next_cursor.is_some());
            } else {
                // The last page has no cursor, fits the limit, and is empty
                // only when nothing is visible.
                prop_assert!(next_cursor.is_none());
                prop_assert!(names.len() <= effective);
                prop_assert_eq!(names.is_empty(), expected.is_empty());
            }
            if !include_hidden {
                prop_assert!(hidden.iter().all(|h| !h), "hidden entry leaked on page {}", index);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// P2: Identity stability
// ---------------------------------------------------------------------------

/// The entries placed in the directory under test: a file, a directory, a
/// symlink to the file, and a dangling symlink.
const ENTRY_NAMES: [&str; 4] = ["f", "sub", "ln", "dl"];

/// The directory under test: one to three components from a small alphabet.
fn real_dir() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec(prop::sample::select(vec!["a", "b", "c"]), 1..=3)
        .prop_map(|names| names.into_iter().map(str::to_owned).collect())
}

/// One decoration per gap before a component: what to insert, and whether to
/// double the separator. Six gaps cover the longest path (`alias` or three
/// components, plus an entry name).
///
/// The doubling never applies to the *first* gap — the separator between the
/// root and the first component. On Windows a doubled leading separator
/// parses as a UNC (`\\server\share`) prefix, which names a different root
/// rather than another spelling of the same path, so it is not part of the
/// input space at all.
fn decorations() -> impl Strategy<Value = Vec<(u8, bool)>> {
    prop::collection::vec((0u8..4, any::<bool>()), 6)
}

/// Spells `components` as an absolute path with inserted `.`, `x/..`, `./x/..`,
/// doubled separators and an optional trailing separator.
///
/// Doubled separators appear only *between* components. On Windows a doubled
/// leading separator would parse as a UNC (`\\server\share`) prefix — a
/// different root, not a spelling — so the gap after the root is always a
/// single separator.
fn spell(components: &[String], decorations: &[(u8, bool)], trailing: bool) -> String {
    let mut out = String::new();
    for (index, component) in components.iter().enumerate() {
        let (insert, doubled) = decorations.get(index).copied().unwrap_or((0, false));
        out.push_str(if doubled && index > 0 { "//" } else { "/" });
        match insert {
            1 => out.push_str("./"),
            2 => out.push_str("x/../"),
            3 => out.push_str("./x/../"),
            _ => {}
        }
        out.push_str(component);
    }
    if trailing {
        out.push('/');
    }
    out
}

/// The `VfsPath` for a spelled path. `VfsPath` normalises lexically, so every
/// spelling of one path yields one handle; this checks that along the way.
fn spelled_vfs_path(spelling: &str) -> VfsPath {
    // `VfsPath::join` rejects an absolute argument (containment), so
    // re-root the spelling through the fake and let `VfsPath::new` normalise it.
    VfsPath::new(local(), FakePlatform::path(spelling))
        .expect("a spelling that never climbs above the root is valid")
}

/// The identity EFL must derive for `canonical_parent/name`.
fn expected_id(canonical_parent: &std::path::Path, name: &str) -> EntryId {
    let path = VfsPath::new(local(), canonical_parent.join(name))
        .expect("a canonical fake path is absolute");
    EntryId::from_canonical_path(&path)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    // Property P2: Identity stability
    // **Validates: Requirements 11.2, 11.3, 11.4, 11.5**
    #[test]
    fn identity_ignores_spelling_and_symlinked_parents(
        real in real_dir(),
        via_alias in any::<bool>(),
        dir_decor in decorations(),
        entry_decor in decorations(),
        dir_trailing in any::<bool>(),
        entry_trailing in any::<bool>(),
    ) {
        let real_path = real.join("/");
        let platform = Arc::new(
            FakePlatform::builder()
                .dir(&real_path)
                .file(format!("{real_path}/f"), b"content")
                .dir(format!("{real_path}/sub"))
                .symlink(format!("{real_path}/ln"), format!("{real_path}/f"))
                .symlink(format!("{real_path}/dl"), "nowhere")
                .symlink("alias", &real_path)
                .build(),
        );
        let fs = LocalFs::new(local(), Arc::clone(&platform));

        // The id every spelling must produce: the canonical parent, plus the
        // entry's own name, which is never resolved.
        let canonical = platform
            .canonicalize(&FakePlatform::path(&real_path))
            .expect("the directory under test exists");
        let expected: BTreeMap<OsString, EntryId> = ENTRY_NAMES
            .iter()
            .map(|name| (OsString::from(name), expected_id(&canonical, name)))
            .collect();

        // Reach the directory by its real path or through the symlinked alias.
        let dir_components: Vec<String> = if via_alias {
            vec!["alias".to_owned()]
        } else {
            real.clone()
        };
        let dir = spelled_vfs_path(&spell(&dir_components, &dir_decor, dir_trailing));

        let listed = runtime()
            .block_on(fs.list(&dir, ListOptions {
                include_hidden: true,
                follow_symlinks: false,
                cursor: None,
                limit: Some(1000),
            }))
            .expect("listing the directory under test must succeed");
        let listed: BTreeMap<OsString, EntryId> = listed
            .entries
            .iter()
            .map(|entry| {
                let name = entry
                    .path
                    .as_path()
                    .file_name()
                    .expect("an entry path has a final component")
                    .to_owned();
                (name, entry.id.clone())
            })
            .collect();
        // `list` reports the id of canonical(parent)/name for every entry.
        prop_assert_eq!(&listed, &expected);

        for name in ENTRY_NAMES {
            let mut components = dir_components.clone();
            components.push(name.to_owned());
            let path = spelled_vfs_path(&spell(&components, &entry_decor, entry_trailing));
            let stat = runtime()
                .block_on(fs.stat(&path))
                .expect("stat of an existing entry must succeed");
            // `stat` agrees with `list`, and with the canonical identity.
            prop_assert_eq!(Some(&stat.id), listed.get(OsString::from(name).as_os_str()),
                "stat and list disagree on `{}`", name);
            prop_assert_eq!(&stat.id, &expected_id(&canonical, name));
        }

        // A symlink's id comes from the link's own name, not from its target.
        prop_assert_ne!(
            listed.get(OsString::from("ln").as_os_str()),
            listed.get(OsString::from("f").as_os_str()),
        );
    }
}

// ---------------------------------------------------------------------------
// P3: Read bounds
// ---------------------------------------------------------------------------

/// A read case: the file content, the read cap, the offset and `max_bytes`.
type ReadCase = (Vec<u8>, u64, u64, u64);

/// File content of length n (0..4096), a lowered `max_read_bytes`, an offset
/// (0..5000) and `max_bytes` (0..5000). Offsets at, just before and just past
/// the end, and `max_bytes` of 0 and of exactly the cap, are over-represented.
fn read_case() -> impl Strategy<Value = ReadCase> {
    (0usize..4096).prop_flat_map(|n| {
        let len = n as u64;
        let offset = prop_oneof![
            0u64..5000,
            Just(0u64),
            Just(len),
            Just(len.saturating_sub(1)),
            Just(len + 1),
        ];
        let cap = prop_oneof![1u64..5000, Just(1u64), Just(len.max(1))];
        (
            prop::collection::vec(any::<u8>(), n),
            cap,
            offset,
            prop_oneof![0u64..5000, Just(0u64), Just(1u64)],
        )
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    // Property P3: Read bounds
    // **Validates: Requirements 10.1, 10.2, 10.4, 10.5**
    #[test]
    fn read_returns_the_clamped_window_and_exact_eof(
        (content, cap, offset, max_bytes) in read_case(),
    ) {
        let platform = FakePlatform::builder().file("f", &content).build();
        let fs = LocalFs::with_config(
            local(),
            Arc::new(platform),
            LocalFsConfig {
                max_read_bytes: cap,
                ..LocalFsConfig::default()
            },
        );

        let result = runtime()
            .block_on(fs.read(&vfs_path("f"), ReadOptions { offset, max_bytes }))
            .expect("reading an existing file must succeed, whatever the window");

        // The model, with saturating arithmetic so no input can overflow.
        let n = content.len() as u64;
        let start = offset.min(n);
        let end = offset.saturating_add(max_bytes.min(cap)).min(n);
        let expected = &content[start as usize..end as usize];

        prop_assert_eq!(result.bytes.as_slice(), expected);
        prop_assert!(result.bytes.len() as u64 <= max_bytes.min(cap));
        prop_assert_eq!(
            result.eof,
            offset.saturating_add(result.bytes.len() as u64) >= n,
            "eof disagrees with `offset + |bytes| >= n`"
        );
        if offset >= n {
            // At or past the end, including the m == 0 probe at the end.
            prop_assert!(result.bytes.is_empty());
            prop_assert!(result.eof);
        }
    }
}

// ---------------------------------------------------------------------------
// P6: Native name round trip
// ---------------------------------------------------------------------------

/// A name that is valid Unicode and safe on every platform: no separators, no
/// NUL, no dots (so never `.` or `..`), and non-empty.
fn plain_name() -> impl Strategy<Value = OsString> {
    "[a-zA-Z0-9_é€ ]{1,12}".prop_map(OsString::from)
}

/// A non-empty name that is not valid UTF-8, with no `/` and no NUL. Each name
/// holds one byte that never occurs in UTF-8 (`0xFE`, `0xFF`, `0xC0`, `0xC1`),
/// so it is invalid wherever it sits, and it cannot be `.` or `..`.
#[cfg(unix)]
fn invalid_name() -> impl Strategy<Value = OsString> {
    use std::os::unix::ffi::OsStringExt;

    let byte = (1u8..=255).prop_filter("`/` separates components", |b| *b != b'/');
    (
        prop::collection::vec(byte.clone(), 0..=10),
        prop::sample::select(vec![0xFEu8, 0xFF, 0xC0, 0xC1]),
        prop::collection::vec(byte, 0..=10),
    )
        .prop_map(|(mut name, bad, suffix)| {
            name.push(bad);
            name.extend(suffix);
            OsString::from_vec(name)
        })
}

/// A non-empty name that is not valid UTF-16, with no separators, no NUL and
/// none of the reserved characters `<>:"|?*`. Each name holds exactly one
/// unpaired surrogate, flanked only by non-surrogate units, and so it cannot
/// be `.` or `..`.
#[cfg(windows)]
fn invalid_name() -> impl Strategy<Value = OsString> {
    use std::os::windows::ffi::OsStringExt;

    let unit = prop_oneof![0x61u16..=0x7A, 0x30u16..=0x39, 0xA0u16..0xD800];
    (
        prop::collection::vec(unit.clone(), 0..=10),
        0xD800u16..=0xDFFF,
        prop::collection::vec(unit, 0..=10),
    )
        .prop_map(|(mut name, lone, suffix)| {
            name.push(lone);
            name.extend(suffix);
            OsString::from_wide(&name)
        })
}

/// One directory's worth of distinct names with their hidden flags: one to
/// eight invalid ones and up to eight valid ones, in a generated order.
fn native_names() -> impl Strategy<Value = Vec<(OsString, bool)>> {
    (
        prop::collection::vec(invalid_name(), 1..=8),
        prop::collection::vec(plain_name(), 0..=8),
    )
        .prop_flat_map(|(invalid, valid)| {
            let names: Vec<OsString> = invalid
                .into_iter()
                .chain(valid)
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            let count = names.len();
            (
                Just(names).prop_shuffle(),
                prop::collection::vec(any::<bool>(), count),
            )
        })
        .prop_map(|(names, hidden)| names.into_iter().zip(hidden).collect())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    // Property P6: Native name round trip
    // **Validates: Requirements 12.1, 12.2**
    #[test]
    fn native_names_survive_listing_byte_for_byte(names in native_names()) {
        // The generator promises at least one name that is not valid Unicode.
        prop_assert!(names.iter().any(|(name, _)| name.to_str().is_none()));

        let platform = FakePlatform::builder().files("d", names.clone()).build();
        let fs = LocalFs::new(local(), Arc::new(platform));

        let listed = runtime()
            .block_on(fs.list(&vfs_path("d"), ListOptions {
                include_hidden: true,
                follow_symlinks: false,
                cursor: None,
                limit: Some(1000),
            }))
            .expect("listing a fake directory must succeed");
        prop_assert!(listed.next_cursor.is_none());

        // Every entry's display name is the lossy form of its native name.
        let mut got: Vec<OsString> = Vec::new();
        for entry in &listed.entries {
            let native = entry
                .path
                .as_path()
                .file_name()
                .expect("an entry path has a final component")
                .to_owned();
            prop_assert_eq!(&entry.display_name, &native.to_string_lossy().into_owned());
            got.push(native);
        }

        // The native names are the originals, with none lost or invented.
        let mut expected: Vec<OsString> = names.into_iter().map(|(name, _)| name).collect();
        expected.sort();
        got.sort();
        prop_assert_eq!(got, expected);
    }
}
