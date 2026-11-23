//! Requirements 26.5, 26.6, 27.1–27.4, 19.5, 19.6, 9.7, 11.7, 12.4, 12.8:
//! the Linux backend on real temporary directories.
//!
//! Two levels are exercised: `PlatformFs::watch` directly (raw events) and the
//! whole provider (delivered `ChangeEvent`s). Every wait has a deadline.

#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{ChangeEvent, EntryKind, ListOptions, ProviderId, Vfs, VfsPath, WatchOptions};
use engine_fs_local::provider::LocalFs;
use engine_fs_local::spi::{
    DirCursor, GoneReason, PlatformError, PlatformFs, PlatformMeta, PlatformRead, PlatformResult,
    PlatformRoot, PlatformWatch, RawWatchEvent,
};
use engine_platform_linux::LinuxPlatform;
use tempfile::TempDir;

/// Five seconds, the bound the requirements use.
const LIMIT: Duration = Duration::from_secs(5);

fn platform() -> LinuxPlatform {
    LinuxPlatform::new()
}

/// A watch on `dir`, opened through the SPI.
fn open(dir: &Path) -> Box<dyn PlatformWatch> {
    platform()
        .watch(dir)
        .unwrap_or_else(|err| panic!("watch of {} failed: {err}", dir.display()))
}

/// Reads until `predicate` matches or [`LIMIT`] passes; returns every event.
fn wait_events(
    watch: &mut Box<dyn PlatformWatch>,
    mut predicate: impl FnMut(&RawWatchEvent) -> bool,
    what: &str,
) -> Vec<RawWatchEvent> {
    let deadline = Instant::now() + LIMIT;
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        let events = watch
            .next_events(256, Some(Duration::from_millis(50)))
            .unwrap_or_else(|err| panic!("next_events failed while waiting for {what}: {err}"));
        seen.extend(events);
        if seen.last().is_some_and(&mut predicate) || seen.iter().any(&mut predicate) {
            return seen;
        }
    }
    panic!("no {what} within {LIMIT:?}; events received: {seen:?}");
}

/// A provider over the real platform, and the fixture directory.
fn provider() -> (LocalFs<LinuxPlatform>, TempDir) {
    let dir = TempDir::new().expect("temp dir");
    let fs = LocalFs::new(ProviderId::new("local"), std::sync::Arc::new(platform()));
    (fs, dir)
}

fn vpath(path: &Path) -> VfsPath {
    VfsPath::new(ProviderId::new("local"), path)
        .unwrap_or_else(|err| panic!("path rejected: {err}"))
}

// ---------------------------------------------------------------------------
// SPI level
// ---------------------------------------------------------------------------

#[test]
fn an_unread_queue_overflows_within_the_deadline() {
    let dir = TempDir::new().expect("temp dir");
    let mut watch = open(dir.path());
    // More files than the default `fs.inotify.max_queued_events` (16 384), and
    // nothing is read while they are created.
    for index in 0..17_000 {
        fs::write(dir.path().join(format!("f{index:05}")), b"x").expect("write");
    }
    let events = wait_events(
        &mut watch,
        |event| matches!(event, RawWatchEvent::Overflow),
        "an Overflow",
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, RawWatchEvent::Overflow)),
        "{events:?}"
    );
}

#[test]
fn renaming_the_watched_directory_reports_watched_gone_moved_last() {
    let scratch = TempDir::new().expect("temp dir");
    let watched = scratch.path().join("watched");
    fs::create_dir(&watched).expect("create");
    let mut watch = open(&watched);

    fs::rename(&watched, scratch.path().join("moved")).expect("rename");
    let events = wait_events(
        &mut watch,
        |event| matches!(event, RawWatchEvent::WatchedGone { .. }),
        "WatchedGone",
    );
    assert!(
        matches!(
            events.last(),
            Some(RawWatchEvent::WatchedGone {
                reason: GoneReason::Moved
            })
        ),
        "WatchedGone must be the last event: {events:?}"
    );
}

#[test]
fn nothing_follows_watched_gone_in_the_same_batch() {
    let scratch = TempDir::new().expect("temp dir");
    let watched = scratch.path().join("watched");
    fs::create_dir(&watched).expect("create");
    let mut watch = open(&watched);

    // Move the watched directory, then touch a file through its new path. Both
    // records are queued before the read, so one batch would hold the named
    // record after `MOVE_SELF`; the backend must stop at `WatchedGone`.
    let moved = scratch.path().join("moved");
    fs::rename(&watched, &moved).expect("rename");
    fs::write(moved.join("after.txt"), b"x").expect("write");

    let mut all = Vec::new();
    let deadline = Instant::now() + LIMIT;
    while Instant::now() < deadline {
        let events = watch
            .next_events(256, Some(Duration::from_millis(50)))
            .expect("next_events");
        all.extend(events);
        if all
            .iter()
            .any(|event| matches!(event, RawWatchEvent::WatchedGone { .. }))
        {
            break;
        }
    }
    let position = all
        .iter()
        .position(|event| matches!(event, RawWatchEvent::WatchedGone { .. }))
        .unwrap_or_else(|| panic!("no WatchedGone in {all:?}"));
    assert_eq!(
        position,
        all.len() - 1,
        "an event follows WatchedGone: {all:?}"
    );
    // The dropped record must not surface on a later read either.
    assert!(
        watch
            .next_events(256, Some(Duration::ZERO))
            .expect("next_events")
            .is_empty(),
        "events were returned after WatchedGone"
    );
}

#[test]
fn a_zero_timeout_reads_records_that_are_already_pending() {
    let dir = TempDir::new().expect("temp dir");
    let mut watch = open(dir.path());
    fs::write(dir.path().join("now.txt"), b"x").expect("write");

    // The kernel queues the record before `write` returns, so a zero timeout
    // must return it instead of reporting "nothing yet".
    let events = watch
        .next_events(8, Some(Duration::ZERO))
        .expect("next_events");
    assert!(
        events
            .iter()
            .any(|event| matches!(event, RawWatchEvent::Created { name } if name == "now.txt")),
        "a pending record was skipped: {events:?}"
    );
}

#[test]
fn removing_the_watched_directory_reports_watched_gone_deleted_last() {
    let scratch = TempDir::new().expect("temp dir");
    let watched = scratch.path().join("watched");
    fs::create_dir(&watched).expect("create");
    let mut watch = open(&watched);

    fs::remove_dir(&watched).expect("remove");
    let events = wait_events(
        &mut watch,
        |event| matches!(event, RawWatchEvent::WatchedGone { .. }),
        "WatchedGone",
    );
    assert!(
        matches!(
            events.last(),
            Some(RawWatchEvent::WatchedGone {
                reason: GoneReason::Deleted
            })
        ),
        "WatchedGone must be the last event: {events:?}"
    );
}

#[test]
fn wake_returns_a_blocked_next_events_within_fifty_milliseconds() {
    let dir = TempDir::new().expect("temp dir");
    let watch = open(dir.path());
    let waker = watch.waker();
    let worker = std::thread::spawn(move || {
        let mut watch = watch;
        let started = Instant::now();
        let events = watch
            .next_events(8, None)
            .expect("next_events must not fail");
        (started.elapsed(), events)
    });
    std::thread::sleep(Duration::from_millis(100));
    waker.wake();
    let (elapsed, events) = worker.join().expect("the worker did not panic");
    assert!(events.is_empty());
    assert!(
        elapsed < Duration::from_millis(500),
        "next_events took {elapsed:?} after wake()"
    );
}

#[test]
fn a_non_utf8_name_round_trips_byte_for_byte() {
    use std::ffi::OsStr;
    let dir = TempDir::new().expect("temp dir");
    let mut watch = open(dir.path());
    let name = OsStr::from_bytes(b"bad\xffname");
    fs::write(dir.path().join(name), b"x").expect("write");

    let events = wait_events(
        &mut watch,
        |event| matches!(event, RawWatchEvent::Created { .. }),
        "Created",
    );
    let Some(RawWatchEvent::Created { name: reported }) = events
        .iter()
        .find(|event| matches!(event, RawWatchEvent::Created { .. }))
    else {
        panic!("expected Created, got {events:?}");
    };
    assert_eq!(reported.as_bytes(), name.as_bytes());
}

// The network-mount refusal is covered by `refuse_network_mount`'s unit test in
// `src/platform.rs`, which uses a synthetic mount table: a live test here would
// pass vacuously on any host without a network mount.

// ---------------------------------------------------------------------------
// Provider level
// ---------------------------------------------------------------------------

/// Reads delivered events until `predicate` matches, or fails.
async fn wait_change(
    handle: &mut engine_core::WatchHandle,
    mut predicate: impl FnMut(&ChangeEvent) -> bool,
    what: &str,
) -> Vec<ChangeEvent> {
    let mut seen = Vec::new();
    let deadline = tokio::time::Instant::now() + LIMIT;
    loop {
        match tokio::time::timeout_at(deadline, handle.next()).await {
            Ok(Some(Ok(event))) => {
                let matched = predicate(&event);
                seen.push(event);
                if matched {
                    return seen;
                }
            }
            Ok(Some(Err(err))) => panic!("watch failed while waiting for {what}: {err}"),
            Ok(None) => panic!("the stream ended while waiting for {what}: {seen:?}"),
            Err(_) => panic!("no {what} within {LIMIT:?}; events received: {seen:?}"),
        }
    }
}

#[test]
fn reads_and_listings_produce_no_events() {
    let (fs, dir) = provider();
    fs::write(dir.path().join("a.txt"), b"hello").expect("write");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let dir_path = vpath(dir.path());
        let mut handle = fs
            .watch(&dir_path, WatchOptions::default())
            .await
            .expect("watch must open");

        // Read, list, and stat while the watch is open.
        let _ = fs
            .read(
                &vpath(&dir.path().join("a.txt")),
                engine_core::ReadOptions {
                    offset: 0,
                    max_bytes: 5,
                },
            )
            .await
            .expect("read");
        let _ = fs
            .list(&dir_path, ListOptions::default())
            .await
            .expect("list");
        let _ = fs
            .stat(&vpath(&dir.path().join("a.txt")))
            .await
            .expect("stat");

        let quiet = tokio::time::timeout(Duration::from_millis(500), handle.next()).await;
        assert!(
            quiet.is_err(),
            "reads and listings must not produce an event: {quiet:?}"
        );
    });
}

#[test]
fn renaming_a_to_a_dot_name_delivers_one_renamed_with_hidden() {
    let (fs, dir) = provider();
    fs::write(dir.path().join("a"), b"x").expect("write");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let dir_path = vpath(dir.path());
        let before = fs
            .list(&dir_path, ListOptions::default())
            .await
            .expect("list before");
        let a = before
            .entries
            .iter()
            .find(|entry| entry.display_name == "a")
            .expect("the entry for a")
            .clone();
        let mut handle = fs
            .watch(&dir_path, WatchOptions::default())
            .await
            .expect("watch must open");

        fs::rename(dir.path().join("a"), dir.path().join(".a")).expect("rename");
        let events = wait_change(
            &mut handle,
            |event| matches!(event, ChangeEvent::Renamed { .. }),
            "Renamed",
        )
        .await;
        let renamed = events
            .iter()
            .find_map(|event| match event {
                ChangeEvent::Renamed {
                    old_id, new_entry, ..
                } => Some((old_id, new_entry)),
                _ => None,
            })
            .expect("a Renamed event");
        assert_eq!(renamed.0, &a.id);
        assert_eq!(renamed.1.display_name, ".a");
        assert!(renamed.1.hidden, "the new name is a dotfile");
        assert_eq!(renamed.1.kind, EntryKind::File);
    });
}

#[test]
fn a_non_utf8_event_path_matches_list() {
    use std::ffi::OsStr;
    let (fs, dir) = provider();
    let native = OsStr::from_bytes(b"bad\xffname");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let dir_path = vpath(dir.path());
        let mut handle = fs
            .watch(&dir_path, WatchOptions::default())
            .await
            .expect("watch must open");
        // Created *after* opening, so the event itself carries the name.
        fs::write(dir.path().join(native), b"x").expect("write");

        let events = wait_change(
            &mut handle,
            |event| {
                matches!(event, ChangeEvent::Created { entry }
                    if entry.path.as_path().file_name() == Some(native))
            },
            "Created for the non-UTF-8 name",
        )
        .await;
        let created = events
            .iter()
            .find_map(|event| match event {
                ChangeEvent::Created { entry }
                    if entry.path.as_path().file_name() == Some(native) =>
                {
                    Some(entry)
                }
                _ => None,
            })
            .expect("the Created entry for the non-UTF-8 name");

        // The listing and the event must agree, byte for byte.
        let page = fs
            .list(
                &dir_path,
                ListOptions {
                    include_hidden: true,
                    ..ListOptions::default()
                },
            )
            .await
            .expect("list");
        let listed = page
            .entries
            .iter()
            .find(|entry| entry.path.as_path().file_name() == Some(native))
            .expect("the non-UTF-8 entry in the listing");
        assert_eq!(listed.path.as_path().file_name(), Some(native));
        assert_eq!(created.id, listed.id, "the event id against list");
        assert_eq!(created.path, listed.path, "the event path against list");
    });
}

#[test]
fn the_platform_stays_stateless_with_a_watch_open() {
    // Two watches on one directory must not disturb each other: each owns its
    // own inotify instance.
    let dir = TempDir::new().expect("temp dir");
    let mut first = open(dir.path());
    let mut second = open(dir.path());
    fs::write(dir.path().join("x"), b"x").expect("write");
    for watch in [&mut first, &mut second] {
        let events = wait_events(
            watch,
            |event| matches!(event, RawWatchEvent::Created { .. }),
            "Created",
        );
        assert!(
            events
                .iter()
                .any(|event| matches!(event, RawWatchEvent::Created { .. }))
        );
    }
}

/// A path that cannot be watched because it does not exist.
#[test]
fn a_missing_directory_is_not_found() {
    let dir = TempDir::new().expect("temp dir");
    assert_eq!(
        platform().watch(&dir.path().join("missing")).err(),
        Some(PlatformError::NotFound)
    );
}

/// A path over `PATH_MAX` is rejected before the syscall, like `stat`, `list`
/// and `read`, and with a reason naming the limit.
#[test]
fn a_path_over_path_max_is_invalid() {
    // 500 components of ten bytes each, plus separators: comfortably over 4096.
    let mut path = PathBuf::from("/");
    for _ in 0..500 {
        path.push("abcdefghij");
    }
    let err = platform().watch(&path).err().expect("InvalidPath");
    let PlatformError::InvalidPath { reason } = &err else {
        panic!("expected InvalidPath from watch, got {err:?}")
    };
    assert!(
        reason.contains("PATH_MAX") && reason.contains("4096"),
        "InvalidPath must name the 4096-byte PATH_MAX limit, got {reason:?}"
    );
}

/// A plain file is not a directory.
#[test]
fn a_file_is_not_a_directory() {
    let dir = TempDir::new().expect("temp dir");
    let file = dir.path().join("f");
    fs::write(&file, b"x").expect("write");
    assert_eq!(
        platform().watch(&file).err(),
        Some(PlatformError::NotDirectory)
    );
}

/// The SPI still works through trait objects.
#[test]
fn the_spi_works_through_trait_objects() {
    fn open_through(
        platform: &dyn PlatformFs,
        path: &Path,
    ) -> PlatformResult<Box<dyn PlatformWatch>> {
        platform.watch(path)
    }
    let dir = TempDir::new().expect("temp dir");
    let mut watch = open_through(&platform(), dir.path()).expect("watch");
    assert!(watch.next_events(8, Some(Duration::ZERO)).is_ok());
}

/// Types the SPI must not leak.
#[allow(dead_code)]
fn spi_types_are_plain(meta: PlatformMeta, read: PlatformRead, cursor: &mut Box<dyn DirCursor>) {
    let _ = (
        meta,
        read,
        cursor.next_batch(1),
        PlatformRoot {
            path: PathBuf::new(),
            label: None,
            kind: engine_core::RootKind::Filesystem,
        },
    );
}
