//! `LocalFs<LinuxPlatform>` on a real disk: listing, symlinks, special files,
//! odd names, reads, and error mapping.
//!
//! Every fixture lives in its own `tempfile::TempDir` and every comparison is
//! on sorted names or sets, because enumeration order is not part of any
//! contract here.

#![cfg(target_os = "linux")]

// The fixture factory in this module is only used by `tests/contract.rs`.
#[allow(dead_code)]
mod support;

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use engine_core::{
    EngineError, Entry, EntryKind, ListOptions, ProviderId, ReadOptions, RootKind, Timestamp, Vfs,
    VfsPath,
};
use engine_fs_local::provider::LocalFs;
use engine_platform_linux::LinuxPlatform;
use tempfile::TempDir;

use support::denial_capable;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn local() -> ProviderId {
    ProviderId::new("local")
}

fn provider() -> LocalFs<LinuxPlatform> {
    LocalFs::new(local(), Arc::new(LinuxPlatform::new()))
}

fn vpath(path: impl AsRef<Path>) -> VfsPath {
    VfsPath::new(local(), path).expect("test path must be absolute")
}

/// A fresh temporary directory and its canonical path.
///
/// The `TempDir` is returned so the caller keeps it alive; the tree is removed
/// when it is dropped.
fn temp_tree() -> (TempDir, PathBuf) {
    let dir = TempDir::new().expect("test setup: temp dir");
    let root = fs::canonicalize(dir.path()).expect("test setup: canonical temp dir");
    (dir, root)
}

/// Pages a directory to exhaustion and returns every entry.
async fn list_all(fs: &LocalFs<LinuxPlatform>, path: &VfsPath, include_hidden: bool) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut cursor = None;
    loop {
        let page = fs
            .list(
                path,
                ListOptions {
                    include_hidden,
                    follow_symlinks: false,
                    cursor: cursor.take(),
                    limit: None,
                },
            )
            .await
            .expect("listing must succeed");
        entries.extend(page.entries);
        cursor = page.next_cursor;
        if cursor.is_none() {
            return entries;
        }
    }
}

/// The native file names of `entries`, sorted.
fn sorted_names(entries: &[Entry]) -> Vec<std::ffi::OsString> {
    let mut names: Vec<_> = entries
        .iter()
        .map(|entry| {
            entry
                .path
                .file_name()
                .expect("an entry path has a final component")
                .to_owned()
        })
        .collect();
    names.sort();
    names
}

/// A sorted list of owned names, for comparison against `sorted_names`.
fn names(list: &[&str]) -> Vec<std::ffi::OsString> {
    let mut names: Vec<_> = list.iter().map(std::ffi::OsString::from).collect();
    names.sort();
    names
}

/// Finds the entry named `name`.
fn entry_named<'a>(entries: &'a [Entry], name: &str) -> &'a Entry {
    entries
        .iter()
        .find(|entry| entry.path.file_name() == Some(OsStr::new(name)))
        .unwrap_or_else(|| panic!("`{name}` is not listed"))
}

/// A platform timestamp for `time`, the way EFL computes one.
fn millis(time: Option<SystemTime>) -> Option<Timestamp> {
    time.and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .map(Timestamp::from_millis)
}

// ---------------------------------------------------------------------------
// Roots
// ---------------------------------------------------------------------------

#[tokio::test]
async fn roots_start_with_home_then_filesystem_root() {
    let roots = provider().roots().await.expect("roots must not fail");
    assert!(!roots.is_empty());

    // Recompute what the platform should consider a usable home, so the test
    // makes no assumption about this host's `$HOME`.
    let home = std::env::home_dir()
        .filter(|home| home.is_absolute() && fs::metadata(home).is_ok_and(|md| md.is_dir()));

    match home {
        Some(home) => {
            assert_eq!(roots[0].kind, RootKind::Home);
            assert_eq!(roots[0].path.as_path(), home);
            assert_eq!(roots[0].display_name, "Home");
            assert_eq!(roots[1].kind, RootKind::Filesystem);
            assert_eq!(roots[1].path.as_path(), Path::new("/"));
        }
        None => {
            assert_eq!(roots[0].kind, RootKind::Filesystem);
            assert_eq!(roots[0].path.as_path(), Path::new("/"));
        }
    }

    for root in &roots {
        assert!(root.path.as_path().is_absolute(), "{root:?}");
        // Pseudo filesystems are never offered.
        for pseudo in ["/proc", "/sys", "/dev"] {
            assert!(
                !root.path.as_path().starts_with(pseudo),
                "{pseudo} must not be a root: {root:?}"
            );
        }
    }
    assert_eq!(
        roots
            .iter()
            .filter(|root| root.path.as_path() == Path::new("/"))
            .count(),
        1
    );
}

// ---------------------------------------------------------------------------
// Listing
// ---------------------------------------------------------------------------

#[tokio::test]
async fn listing_hides_dotfiles_by_default_and_shows_them_on_request() {
    let (_dir, root) = temp_tree();
    fs::write(root.join("a.txt"), b"aaaaa").expect("test setup: write");
    fs::write(root.join("b.txt"), b"").expect("test setup: write");
    fs::write(root.join("c.txt"), b"cc").expect("test setup: write");
    fs::create_dir(root.join("sub")).expect("test setup: create dir");
    fs::write(root.join(".dotfile"), b"d").expect("test setup: write");

    let fs = provider();
    let visible = list_all(&fs, &vpath(&root), false).await;
    assert_eq!(
        sorted_names(&visible),
        names(&["a.txt", "b.txt", "c.txt", "sub"])
    );
    assert_eq!(entry_named(&visible, "a.txt").kind, EntryKind::File);
    assert_eq!(entry_named(&visible, "a.txt").size, Some(5));
    assert_eq!(entry_named(&visible, "b.txt").size, Some(0));
    assert_eq!(entry_named(&visible, "sub").kind, EntryKind::Directory);
    assert_eq!(entry_named(&visible, "sub").size, None);

    let all = list_all(&fs, &vpath(&root), true).await;
    assert_eq!(
        sorted_names(&all),
        names(&["a.txt", "b.txt", "c.txt", "sub", ".dotfile"])
    );
    assert!(entry_named(&all, ".dotfile").hidden);
    assert!(!entry_named(&all, "a.txt").hidden);
    assert_eq!(entry_named(&all, ".dotfile").kind, EntryKind::File);
}

#[tokio::test]
async fn large_directory_pages_cover_every_name_once() {
    let (_dir, root) = temp_tree();
    let created: Vec<String> = (0..10_000).map(|index| format!("e{index:05}")).collect();
    // Real-disk creation, eight chunks in parallel: 10,000 serial `create`
    // syscalls dominate this test's wall time otherwise.
    std::thread::scope(|scope| {
        let root = &root;
        for chunk in created.chunks(1_250) {
            scope.spawn(move || {
                for name in chunk {
                    fs::write(root.join(name), b"").expect("test setup: write");
                }
            });
        }
    });

    let fs = provider();
    let dir = vpath(&root);
    let mut seen: Vec<std::ffi::OsString> = Vec::new();
    let mut pages = 0;
    let mut cursor = None;
    loop {
        let page = fs
            .list(
                &dir,
                ListOptions {
                    include_hidden: false,
                    follow_symlinks: false,
                    cursor: cursor.take(),
                    limit: Some(500),
                },
            )
            .await
            .expect("listing must succeed");
        pages += 1;
        assert!(
            page.entries.len() <= 500,
            "page {pages} held {} entries",
            page.entries.len()
        );
        seen.extend(page.entries.iter().map(|entry| {
            entry
                .path
                .file_name()
                .expect("an entry path has a final component")
                .to_owned()
        }));
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }

    assert_eq!(pages, 20, "10,000 entries at 500 per page");
    seen.sort();
    let mut expected: Vec<std::ffi::OsString> =
        created.iter().map(std::ffi::OsString::from).collect();
    expected.sort();
    assert_eq!(seen, expected);
}

// ---------------------------------------------------------------------------
// Symlinks
// ---------------------------------------------------------------------------

#[tokio::test]
async fn symlinks_are_reported_not_followed() {
    let (_dir, root) = temp_tree();
    fs::write(root.join("file.txt"), b"x").expect("test setup: write");
    fs::create_dir(root.join("sub")).expect("test setup: create dir");
    std::os::unix::fs::symlink(root.join("file.txt"), root.join("file-link"))
        .expect("test setup: symlink");
    std::os::unix::fs::symlink(root.join("sub"), root.join("dir-link"))
        .expect("test setup: symlink");
    std::os::unix::fs::symlink(root.join("missing"), root.join("broken-link"))
        .expect("test setup: symlink");

    let fs = provider();
    let entries = list_all(&fs, &vpath(&root), false).await;
    for name in ["file-link", "dir-link", "broken-link"] {
        let entry = entry_named(&entries, name);
        assert_eq!(entry.kind, EntryKind::Symlink, "{name}");
        assert!(entry.symlink_target.is_some(), "{name}");
        // `stat` agrees with `list`.
        let stat = fs
            .stat(&vpath(root.join(name)))
            .await
            .unwrap_or_else(|err| panic!("stat of {name} failed: {err}"));
        assert_eq!(stat.kind, EntryKind::Symlink, "{name}");
        assert!(stat.symlink_target.is_some(), "{name}");
    }
}

#[tokio::test]
async fn listing_a_directory_link_enters_it() {
    let (_dir, root) = temp_tree();
    fs::create_dir(root.join("sub")).expect("test setup: create dir");
    fs::write(root.join("sub/inside.txt"), b"x").expect("test setup: write");
    std::os::unix::fs::symlink(root.join("sub"), root.join("dir-link"))
        .expect("test setup: symlink");

    let fs = provider();
    let entries = list_all(&fs, &vpath(root.join("dir-link")), false).await;
    assert_eq!(sorted_names(&entries), names(&["inside.txt"]));
}

// ---------------------------------------------------------------------------
// Special files
// ---------------------------------------------------------------------------

/// Creates a FIFO with `mkfifo`, which is present on every supported host.
fn make_fifo(path: &Path) {
    let status = Command::new("mkfifo")
        .arg(path)
        .status()
        .unwrap_or_else(|err| panic!("mkfifo is required for this test: {err}"));
    assert!(status.success(), "mkfifo failed: {status}");
}

#[tokio::test]
async fn fifo_is_other_and_read_is_unsupported_without_blocking() {
    let (_dir, root) = temp_tree();
    let fifo = root.join("pipe");
    make_fifo(&fifo);

    let fs = provider();
    let entries = list_all(&fs, &vpath(&root), false).await;
    assert_eq!(entry_named(&entries, "pipe").kind, EntryKind::Other);

    // `read_at` refuses a FIFO before opening it, so this must return at once
    // rather than blocking until a writer appears.
    let read = tokio::time::timeout(
        Duration::from_secs(1),
        fs.read(
            &vpath(&fifo),
            ReadOptions {
                offset: 0,
                max_bytes: 8,
            },
        ),
    )
    .await;
    match read {
        Ok(Err(EngineError::Unsupported { .. })) => {}
        Ok(other) => panic!("expected Unsupported, got {other:?}"),
        Err(_) => {
            // Release the blocked thread before failing, so runtime shutdown
            // does not hang.
            let _ = fs::OpenOptions::new().write(true).open(&fifo);
            panic!("read on a FIFO did not return within one second");
        }
    }
}

#[tokio::test]
async fn socket_is_other_and_read_is_unsupported() {
    let (_dir, root) = temp_tree();
    let socket = root.join("sock");
    let _listener = UnixListener::bind(&socket).expect("test setup: bind socket");

    let fs = provider();
    let entries = list_all(&fs, &vpath(&root), false).await;
    assert_eq!(entry_named(&entries, "sock").kind, EntryKind::Other);

    let err = fs
        .read(
            &vpath(&socket),
            ReadOptions {
                offset: 0,
                max_bytes: 8,
            },
        )
        .await
        .expect_err("a socket cannot be read");
    match err {
        EngineError::Unsupported { operation } => {
            assert!(operation.contains("socket"), "{operation}")
        }
        other => panic!("expected Unsupported, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Reads
// ---------------------------------------------------------------------------

#[tokio::test]
async fn read_bounds_on_disk() {
    let (_dir, root) = temp_tree();
    let path = root.join("eight");
    fs::write(&path, b"12345678").expect("test setup: write");
    let fs = provider();
    let path = vpath(&path);

    let read = fs
        .read(
            &path,
            ReadOptions {
                offset: 4,
                max_bytes: 2,
            },
        )
        .await
        .expect("read");
    assert_eq!(read.bytes, b"56");
    assert!(!read.eof);

    let read = fs
        .read(
            &path,
            ReadOptions {
                offset: 6,
                max_bytes: 100,
            },
        )
        .await
        .expect("read");
    assert_eq!(read.bytes, b"78");
    assert!(read.eof);

    let read = fs
        .read(
            &path,
            ReadOptions {
                offset: 8,
                max_bytes: 1,
            },
        )
        .await
        .expect("read");
    assert!(read.bytes.is_empty());
    assert!(read.eof);
}

#[tokio::test]
async fn read_at_u64_max_offset_is_empty() {
    let (_dir, root) = temp_tree();
    let path = root.join("eight");
    fs::write(&path, b"12345678").expect("test setup: write");

    let read = provider()
        .read(
            &vpath(&path),
            ReadOptions {
                offset: u64::MAX,
                max_bytes: 4,
            },
        )
        .await
        .expect("read must not panic or fail");
    assert!(read.bytes.is_empty());
    assert!(read.eof);
}

#[tokio::test]
async fn read_directory_is_is_directory() {
    let (_dir, root) = temp_tree();
    let err = provider()
        .read(
            &vpath(&root),
            ReadOptions {
                offset: 0,
                max_bytes: 8,
            },
        )
        .await
        .expect_err("a directory cannot be read");
    assert!(matches!(err, EngineError::IsDirectory { .. }), "{err:?}");
}

// ---------------------------------------------------------------------------
// Odd names and errors
// ---------------------------------------------------------------------------

#[tokio::test]
async fn non_utf8_name_survives_list_stat_and_read() {
    let (_dir, root) = temp_tree();
    let name = OsStr::from_bytes(b"bad\xffname");
    fs::write(root.join(name), b"payload").expect("test setup: write");

    let fs = provider();
    let entries = list_all(&fs, &vpath(&root), false).await;
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(entry.path.file_name(), Some(name));
    assert_eq!(entry.display_name, "bad\u{FFFD}name");
    assert_eq!(entry.kind, EntryKind::File);

    let stat = fs.stat(&entry.path).await.expect("stat");
    assert_eq!(stat.path, entry.path);

    let read = fs
        .read(
            &entry.path,
            ReadOptions {
                offset: 0,
                max_bytes: 64,
            },
        )
        .await
        .expect("read");
    assert_eq!(read.bytes, b"payload");
}

#[tokio::test]
async fn missing_path_is_not_found() {
    let (_dir, root) = temp_tree();
    let missing = vpath(root.join("missing"));
    let fs = provider();

    assert!(matches!(
        fs.list(&missing, ListOptions::default()).await,
        Err(EngineError::NotFound { .. })
    ));
    assert!(matches!(
        fs.stat(&missing).await,
        Err(EngineError::NotFound { .. })
    ));
    assert!(matches!(
        fs.read(
            &missing,
            ReadOptions {
                offset: 0,
                max_bytes: 1
            }
        )
        .await,
        Err(EngineError::NotFound { .. })
    ));
}

/// Requirement 1.1: `InvalidPath` must carry a reason that names the limit,
/// not just any non-empty text.
fn assert_reason_names_limit(reason: &str) {
    assert!(
        reason.contains("PATH_MAX") && reason.contains("4096"),
        "InvalidPath must name the 4096-byte PATH_MAX limit, got {reason:?}"
    );
}

#[tokio::test]
async fn a_path_over_path_max_is_invalid_not_a_panic() {
    // 500 components of ten bytes each, plus separators: comfortably over 4096.
    let mut path = PathBuf::from("/");
    for _ in 0..500 {
        path.push("abcdefghij");
    }
    assert!(
        path.as_os_str().len() > 4096,
        "fixture path is only {} bytes",
        path.as_os_str().len()
    );
    let fs = provider();
    let path = vpath(&path);
    let options = ListOptions {
        include_hidden: false,
        follow_symlinks: false,
        cursor: None,
        limit: None,
    };

    match fs.stat(&path).await {
        Err(EngineError::InvalidPath { reason, .. }) => assert_reason_names_limit(&reason),
        other => panic!("expected InvalidPath from stat, got {other:?}"),
    }
    match fs.list(&path, options).await {
        Err(EngineError::InvalidPath { reason, .. }) => assert_reason_names_limit(&reason),
        other => panic!("expected InvalidPath from list, got {other:?}"),
    }
    match fs
        .read(
            &path,
            ReadOptions {
                offset: 0,
                max_bytes: 1,
            },
        )
        .await
    {
        Err(EngineError::InvalidPath { reason, .. }) => assert_reason_names_limit(&reason),
        other => panic!("expected InvalidPath from read, got {other:?}"),
    }
}

#[tokio::test]
async fn listing_a_file_is_not_directory() {
    let (_dir, root) = temp_tree();
    let file = root.join("a.txt");
    fs::write(&file, b"x").expect("test setup: write");

    assert!(matches!(
        provider().list(&vpath(&file), ListOptions::default()).await,
        Err(EngineError::NotDirectory { .. })
    ));
}

/// A mode-`000` directory is `PermissionDenied` for a normal user.
///
/// A process with `CAP_DAC_OVERRIDE` (root, including the `rust:1` CI image)
/// reads such a directory anyway. There the test asserts that instead, so it
/// still checks something real rather than passing by returning early: the
/// platform reports what the kernel allowed and never invents a denial.
#[tokio::test]
async fn denied_directory_is_permission_denied() {
    let capable = denial_capable();
    let (_dir, root) = temp_tree();
    let locked = root.join("locked");
    fs::create_dir(&locked).expect("test setup: create dir");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("test setup: chmod");

    let result = provider()
        .list(&vpath(&locked), ListOptions::default())
        .await;
    // Restore access so the temporary tree can be removed.
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).expect("test setup: chmod");

    if capable {
        assert!(
            matches!(result, Err(EngineError::PermissionDenied { .. })),
            "{result:?}"
        );
    } else {
        eprintln!(
            "denial not observable: this process reads a mode-000 directory \
             anyway (CAP_DAC_OVERRIDE); asserting the listing succeeds instead"
        );
        assert!(result.is_ok(), "{result:?}");
    }
}

// ---------------------------------------------------------------------------
// Timestamps
// ---------------------------------------------------------------------------

#[tokio::test]
async fn modified_is_present_and_created_matches_statx() {
    let (_dir, root) = temp_tree();
    let path = root.join("a.txt");
    fs::write(&path, b"x").expect("test setup: write");

    let expected = fs::symlink_metadata(&path).expect("test setup: metadata");
    let expected_created = millis(expected.created().ok());
    let expected_modified = millis(expected.modified().ok());

    let fs = provider();
    let stat = fs.stat(&vpath(&path)).await.expect("stat");
    assert!(stat.modified_at.is_some(), "a fresh file has an mtime");
    assert_eq!(stat.modified_at, expected_modified);
    // `created` is the birth time or nothing, never a substitute.
    assert_eq!(stat.created_at, expected_created);

    let entries = list_all(&fs, &vpath(&root), false).await;
    let listed = entry_named(&entries, "a.txt");
    assert_eq!(listed.created_at, stat.created_at);
    assert_eq!(listed.modified_at, stat.modified_at);
}

/// `created` is never filled in from another timestamp.
///
/// Comparing against `std::fs::Metadata::created` alone cannot catch a
/// substitution, because it is the same call the platform makes. Moving the
/// modification and access times far into the past can: the birth time cannot
/// follow them, so a `created_at` equal to either would be a copied field.
/// The change time (`ctime`) cannot be set from user space, so a substitution
/// from it stays covered by review of `meta.rs` only.
#[tokio::test]
async fn created_is_never_copied_from_modified_or_accessed() {
    let (_dir, root) = temp_tree();
    let path = root.join("a.txt");
    fs::write(&path, b"x").expect("test setup: write");

    // 2001-09-09, long before any file this test can create.
    let past = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let earlier = past - Duration::from_secs(86_400);
    fs::File::options()
        .write(true)
        .open(&path)
        .expect("test setup: open for writing")
        .set_times(
            fs::FileTimes::new()
                .set_modified(past)
                .set_accessed(earlier),
        )
        .expect("test setup: set times");

    let fs = provider();
    let stat = fs.stat(&vpath(&path)).await.expect("stat");
    assert_eq!(stat.modified_at, millis(Some(past)));
    assert_eq!(stat.accessed_at, millis(Some(earlier)));
    assert_ne!(
        stat.created_at, stat.modified_at,
        "created copied from modified"
    );
    assert_ne!(
        stat.created_at, stat.accessed_at,
        "created copied from accessed"
    );
    if let Some(created) = stat.created_at {
        assert!(created > millis(Some(past)).expect("the past time is representable"));
    }
}
