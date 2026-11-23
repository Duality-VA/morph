//! Requirements 26.7, 26.10, 29.5: the Windows watch checklist, run only in
//! the VM harness.
//!
//! The required part asserts the share mode (`rename`/`delete` of the watched
//! directory and its parent succeed while a watch is open, and the stream ends
//! with `RescanRequired` then `None`) and the hidden-attribute case. The
//! exploratory part logs what this Windows build does (V4–V8) and asserts
//! nothing, because the contract suite is deliberately silent about it.

#![cfg(windows)]

use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use engine_core::{ChangeEvent, ProviderId, Vfs, VfsPath, WatchHandle, WatchOptions};
use engine_fs_local::provider::LocalFs;
use engine_platform_windows::WindowsPlatform;
use tempfile::TempDir;

/// Five seconds, the bound the requirements use.
const LIMIT: Duration = Duration::from_secs(5);

fn vpath(path: &Path) -> VfsPath {
    VfsPath::new(ProviderId::new("local"), path)
        .unwrap_or_else(|err| panic!("path rejected: {err}"))
}

fn provider() -> LocalFs<WindowsPlatform> {
    LocalFs::new(ProviderId::new("local"), Arc::new(WindowsPlatform::new()))
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("runtime")
}

/// Reads until `predicate` matches or five seconds pass.
async fn wait_for(
    handle: &mut WatchHandle,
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

/// Reads `RescanRequired`, then `None`, both within five seconds.
async fn expect_gone(handle: &mut WatchHandle, watched: &VfsPath, what: &str) {
    let events = wait_for(
        handle,
        |event| matches!(event, ChangeEvent::RescanRequired { .. }),
        &format!("RescanRequired after {what}"),
    )
    .await;
    match events.last() {
        Some(ChangeEvent::RescanRequired { path }) => assert_eq!(path, watched),
        other => panic!("expected RescanRequired, got {other:?}"),
    }
    let deadline = tokio::time::Instant::now() + LIMIT;
    match tokio::time::timeout_at(deadline, handle.next()).await {
        Ok(None) => {}
        other => panic!("expected the stream to end after {what}, got {other:?}"),
    }
}

/// The fixture: a parent directory and a watched child, each with a file.
fn fixture() -> (TempDir, PathBuf) {
    let root = TempDir::new().expect("temp dir");
    let watched = root.path().join("watched");
    fs::create_dir(&watched).expect("create watched");
    fs::write(watched.join("f.txt"), b"f").expect("write file");
    (root, watched)
}

/// The verbatim (`\\?\`) form of an absolute path, for this test's own
/// operating-system calls.
///
/// The engine keeps plain paths and converts only at the syscall edge. A test
/// that builds a fixture beyond `MAX_PATH` has to do the same for its own
/// calls, because `std` does not add the prefix.
fn verbatim(path: &Path) -> PathBuf {
    let mut text = std::ffi::OsString::from(r"\\?\");
    text.push(path.as_os_str());
    PathBuf::from(text)
}

/// A directory whose plain spelling is longer than `MAX_PATH` (260 units).
///
/// Each component stays well under NTFS's 255-unit limit, so only the total
/// length is unusual. The temp root comes back too, so the tree is cleaned up.
fn long_fixture() -> (TempDir, PathBuf) {
    let root = TempDir::new().expect("temp dir");
    let mut plain = root.path().to_path_buf();
    for index in 0..4 {
        plain.push(format!("{index:02}-{}", "component".repeat(6)));
    }
    fs::create_dir_all(verbatim(&plain)).expect("create the long directory");
    (root, plain)
}

#[test]
fn a_watched_directory_beyond_max_path_still_reports_changes() {
    let (_root, long_dir) = long_fixture();
    let units = long_dir.as_os_str().encode_wide().count();
    assert!(
        units > 260,
        "the fixture must exceed MAX_PATH, but is only {units} UTF-16 units: {}",
        long_dir.display()
    );

    let fs = provider();
    let watched_path = vpath(&long_dir);
    runtime().block_on(async {
        let mut handle = fs
            .watch(&watched_path, WatchOptions::default())
            .await
            .expect("a directory beyond MAX_PATH must be watchable");

        fs::write(verbatim(&long_dir).join("f.txt"), b"f").expect("write into the long directory");

        let events = wait_for(
            &mut handle,
            |event| matches!(event, ChangeEvent::Created { .. }),
            "a file created beyond MAX_PATH",
        )
        .await;
        assert!(
            events.iter().any(|event| matches!(
                event,
                ChangeEvent::Created { entry } if entry.display_name == "f.txt"
            )),
            "expected Created for f.txt: {events:?}"
        );
    });
}

#[test]
fn deleting_the_watched_directory_ends_the_stream() {
    let (_root, watched) = fixture();
    let fs = provider();
    let watched_path = vpath(&watched);
    runtime().block_on(async {
        let mut handle = fs
            .watch(&watched_path, WatchOptions::default())
            .await
            .expect("watch must open");
        fs::remove_dir_all(&watched).expect("deleting a watched directory must not be blocked");
        expect_gone(
            &mut handle,
            &watched_path,
            "the watched directory was deleted",
        )
        .await;
    });
}

#[test]
fn renaming_the_watched_directory_ends_the_stream() {
    let (root, watched) = fixture();
    let fs = provider();
    let watched_path = vpath(&watched);
    runtime().block_on(async {
        let mut handle = fs
            .watch(&watched_path, WatchOptions::default())
            .await
            .expect("watch must open");
        fs::rename(&watched, root.path().join("moved"))
            .expect("renaming a watched directory must not be blocked");
        expect_gone(
            &mut handle,
            &watched_path,
            "the watched directory was renamed",
        )
        .await;
    });
}

/// V2, observed on Windows 11 build 26300: while a watch holds the directory
/// handle, its **parent** cannot be renamed (`Access denied`, os error 5),
/// although deleting the parent works. The test asserts the refusal and that
/// the watch keeps running afterwards; `deleting_the_parent_ends_the_stream`
/// then covers the end of the stream.
#[test]
fn renaming_the_parent_is_refused_while_watching() {
    let (root, watched) = fixture();
    let fs = provider();
    let watched_path = vpath(&watched);
    let parent = root.path().to_path_buf();
    runtime().block_on(async {
        let mut handle = fs
            .watch(&watched_path, WatchOptions::default())
            .await
            .expect("watch must open");
        let renamed_parent = root.path().with_extension("moved");
        let result = fs::rename(&parent, &renamed_parent);
        match result {
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {}
            other => {
                panic!("expected the parent rename to be refused with access denied, got {other:?}")
            }
        }
        // The watch is still alive: no `RescanRequired` and no end of stream.
        let quiet = tokio::time::timeout(Duration::from_millis(500), handle.next()).await;
        assert!(
            quiet.is_err(),
            "the refused rename must not end the watch: {quiet:?}"
        );
        handle.close();
    });
}

#[test]
fn deleting_the_parent_ends_the_stream() {
    let (root, watched) = fixture();
    let fs = provider();
    let watched_path = vpath(&watched);
    let parent = root.path().to_path_buf();
    runtime().block_on(async {
        let mut handle = fs
            .watch(&watched_path, WatchOptions::default())
            .await
            .expect("watch must open");
        // `TempDir` owns the parent; keep the path so its `Drop` does not try
        // to clean up a directory this test deletes itself.
        let parent_copy = root.keep();
        assert_eq!(parent_copy, parent);
        fs::remove_dir_all(&parent_copy).expect("deleting the parent must not be blocked");
        expect_gone(&mut handle, &watched_path, "the parent was deleted").await;
    });
}

#[test]
fn setting_the_hidden_attribute_reports_one_modified_with_hidden() {
    let (_root, watched) = fixture();
    let fs = provider();
    let watched_path = vpath(&watched);
    let target = watched.join("f.txt");
    let target_path = vpath(&target);
    runtime().block_on(async {
        let target_id = fs.stat(&target_path).await.expect("stat of the target").id;
        let mut handle = fs
            .watch(&watched_path, WatchOptions::default())
            .await
            .expect("watch must open");

        let status = Command::new("attrib")
            .arg("+h")
            .arg(&target)
            .status()
            .expect("attrib must be available");
        assert!(status.success(), "attrib +h failed: {status}");

        let events = wait_for(
            &mut handle,
            |event| matches!(event, ChangeEvent::Modified { entry } if entry.hidden),
            "Modified with hidden",
        )
        .await;
        let modified: Vec<&ChangeEvent> = events
            .iter()
            .filter(
                |event| matches!(event, ChangeEvent::Modified { entry } if entry.id == target_id),
            )
            .collect();
        assert_eq!(modified.len(), 1, "expected one Modified: {events:?}");
    });
}

// ---------------------------------------------------------------------------
// Exploratory: logged, never asserted (V4–V8)
// ---------------------------------------------------------------------------

/// Runs the checks whose answer only needs recording, and prints each answer
/// as `CHECKLIST Vn: ...` so the VM log carries it.
#[test]
fn exploratory_checklist_answers_are_logged() {
    let (_root, watched) = fixture();
    let fs = provider();
    let watched_path = vpath(&watched);

    runtime().block_on(async {
        // V4: does a non-recursive watch report a subdirectory change?
        let sub = watched.join("sub");
        fs::create_dir(&sub).expect("create sub");
        let mut handle = fs
            .watch(&watched_path, WatchOptions::default())
            .await
            .expect("watch must open");
        fs::write(sub.join("inner.txt"), b"x").expect("write inner");
        let seen = drain(&mut handle, Duration::from_millis(500)).await;
        eprintln!("CHECKLIST V4: subdirectory change reported as {seen:?}");

        // V5: are the two halves of a same-folder rename adjacent? Rename
        // *pre-existing* files, so each rename is a rename and not a
        // create-then-remove, and read while renaming so the bounded queue
        // cannot drop the answers.
        for index in 0..200 {
            fs::write(watched.join(format!("a{index}.txt")), b"x").expect("write");
            if index % 50 == 49 {
                let _ = drain(&mut handle, Duration::from_millis(80)).await;
            }
        }
        let _ = drain(&mut handle, Duration::from_millis(300)).await;
        let mut renames = 0usize;
        for index in 0..200 {
            let from = watched.join(format!("a{index}.txt"));
            let to = watched.join(format!("b{index}.txt"));
            fs::rename(&from, &to).expect("rename");
            if index % 10 == 9 {
                let seen = drain(&mut handle, Duration::from_millis(60)).await;
                renames += seen
                    .iter()
                    .filter(|event| matches!(event, ChangeEvent::Renamed { .. }))
                    .count();
            }
        }
        let seen = drain(&mut handle, Duration::from_millis(300)).await;
        renames += seen
            .iter()
            .filter(|event| matches!(event, ChangeEvent::Renamed { .. }))
            .count();
        eprintln!("CHECKLIST V5: {renames} of 200 renames paired as Renamed");

        // V6: raw events for a rename over an existing file.
        fs::write(watched.join("over-target.txt"), b"old").expect("write");
        let mut raw_handle = fs
            .watch(&watched_path, WatchOptions::default())
            .await
            .expect("watch must open");
        fs::write(watched.join("over-source.txt"), b"new").expect("write");
        fs::rename(
            watched.join("over-source.txt"),
            watched.join("over-target.txt"),
        )
        .expect("rename over");
        let seen = drain(&mut raw_handle, Duration::from_millis(1000)).await;
        eprintln!("CHECKLIST V6: rename over an existing file produced {seen:?}");

        // V7: overflow with an adapter that is not read.
        for index in 0..5000 {
            fs::write(watched.join(format!("burst{index:05}.txt")), b"x").expect("write");
        }
        let seen = drain(&mut handle, Duration::from_millis(1500)).await;
        let rescanned = seen
            .iter()
            .any(|event| matches!(event, ChangeEvent::RescanRequired { .. }));
        eprintln!("CHECKLIST V7: forced burst rescanned = {rescanned}");

        // V8: is the event name in on-disk case? A fresh directory, so paging
        // cannot hide the entry behind thousands of earlier files.
        let case_dir = tempfile::TempDir::new().expect("temp dir");
        let case_path = vpath(case_dir.path());
        let mut case_handle = fs
            .watch(&case_path, WatchOptions::default())
            .await
            .expect("watch must open");
        fs::write(case_dir.path().join("MixedCase.TXT"), b"x").expect("write");
        let entries = fs
            .list(
                &case_path,
                engine_core::ListOptions {
                    include_hidden: true,
                    limit: Some(1000),
                    ..engine_core::ListOptions::default()
                },
            )
            .await
            .expect("list");
        let seen = drain(&mut case_handle, Duration::from_millis(1000)).await;
        let listed = entries
            .entries
            .iter()
            .find(|entry| entry.display_name.eq_ignore_ascii_case("mixedcase.txt"))
            .map(|entry| entry.display_name.clone());
        eprintln!(
            "CHECKLIST V8: listing shows {listed:?}, events show {:?}",
            seen.iter()
                .filter_map(|event| match event {
                    ChangeEvent::Created { entry } => Some(entry.display_name.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        );
    });
}

/// Reads events until no event arrives for `quiet`.
async fn drain(handle: &mut WatchHandle, quiet: Duration) -> Vec<ChangeEvent> {
    let mut events = Vec::new();
    loop {
        match tokio::time::timeout(quiet, handle.next()).await {
            Ok(Some(Ok(event))) => events.push(event),
            Ok(Some(Err(err))) => {
                eprintln!("CHECKLIST: watch error {err}");
                return events;
            }
            Ok(None) | Err(_) => return events,
        }
    }
}
