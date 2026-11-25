//! The fake-only operation tests: cancellation, faults, gates, and progress.
//!
//! These need behaviour a real disk cannot produce on demand, so they run on
//! `FakePlatform`. The contract suite covers what both platforms must do; this
//! file covers what only the fake can force.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;

use engine_core::{
    DirectoryPage, EngineError, Entry, FileReadResult, ListOptions, OperationEvent, OperationKind,
    OperationRequest, OperationSummary, ProviderId, ReadOptions, Result, Root, RootKind, Vfs,
    VfsPath, WatchHandle, WatchOptions,
};
use engine_fs_local::provider::{LocalFs, LocalFsConfig};
use engine_fs_local::spi::{
    DirCursor, LinkKind, PlatformError, PlatformFs, PlatformLink, PlatformMeta, PlatformRead,
    PlatformReader, PlatformResult, PlatformRoot, PlatformWriter,
};
use engine_fs_local::testing::{FakePlatform, Fault, Gate, PlatformOp};

/// The fake root.
fn root() -> PathBuf {
    FakePlatform::root()
}

/// A path under the fake root.
fn p(relative: &str) -> PathBuf {
    root().join(relative)
}

/// A provider over `platform`, with operation settings for a fast test.
fn provider_with(
    platform: &FakePlatform,
    chunk: u64,
    interval: Duration,
    capacity: usize,
) -> LocalFs<FakePlatform> {
    let config = LocalFsConfig {
        operation_chunk_size: chunk,
        operation_progress_interval: interval,
        operation_queue_capacity: capacity,
        ..LocalFsConfig::default()
    };
    LocalFs::with_config(
        ProviderId::new("operations-fake"),
        Arc::new(platform.clone()),
        config,
    )
}

/// A provider with every progress event and a 4 KiB chunk.
fn provider(platform: &FakePlatform) -> LocalFs<FakePlatform> {
    provider_with(platform, 4096, Duration::ZERO, 64)
}

/// A copy request into `dest`.
fn copy_into(sources: Vec<VfsPath>, dest: VfsPath) -> OperationRequest {
    OperationRequest {
        kind: OperationKind::Copy,
        sources,
        destination: Some(dest),
    }
}

/// A move request into `dest`.
fn move_into(sources: Vec<VfsPath>, dest: VfsPath) -> OperationRequest {
    OperationRequest {
        kind: OperationKind::Move,
        sources,
        destination: Some(dest),
    }
}

/// The `VfsPath` of `path`.
fn vpath(fs: &LocalFs<FakePlatform>, path: &Path) -> VfsPath {
    VfsPath::new(fs.provider_id().clone(), path).unwrap_or_else(|err| {
        panic!("cannot build a path for {}: {err}", path.display());
    })
}

/// A path's `VfsPath`, for a provider of another type.
fn npath(path: &Path) -> VfsPath {
    VfsPath::new(ProviderId::new("operations-fake"), path).unwrap_or_else(|err| {
        panic!("cannot build a path for {}: {err}", path.display());
    })
}

/// Reads events until `Finished`, failing the test at the deadline.
async fn drain(handle: &mut engine_core::OperationHandle) -> Vec<OperationEvent> {
    let mut events = Vec::new();
    loop {
        match tokio::time::timeout(Duration::from_secs(10), handle.next()).await {
            Ok(Some(event)) => {
                let finished = matches!(event, OperationEvent::Finished(_));
                events.push(event);
                if finished {
                    return events;
                }
            }
            Ok(None) => return events,
            Err(_) => panic!("the operation did not finish; events: {events:?}"),
        }
    }
}

/// Starts a request and drains it.
async fn run(fs: &LocalFs<FakePlatform>, request: OperationRequest) -> Vec<OperationEvent> {
    let mut handle = fs
        .start(request)
        .await
        .unwrap_or_else(|err| panic!("start failed: {err}"));
    drain(&mut handle).await
}

/// The single `Finished` summary, which must be the last event.
fn summary(events: &[OperationEvent]) -> OperationSummary {
    let mut found = None;
    for event in events {
        if let OperationEvent::Finished(value) = event {
            assert!(found.is_none(), "two Finished events: {events:?}");
            found = Some(value.clone());
        }
    }
    assert!(
        matches!(events.last(), Some(OperationEvent::Finished(_))),
        "Finished is not last: {events:?}"
    );
    found.unwrap_or_else(|| panic!("no Finished event: {events:?}"))
}

/// The names in `dir`, sorted.
async fn names(fs: &LocalFs<FakePlatform>, dir: &VfsPath) -> Vec<String> {
    let page = fs
        .list(
            dir,
            ListOptions {
                include_hidden: true,
                follow_symlinks: false,
                cursor: None,
                limit: None,
            },
        )
        .await
        .unwrap_or_else(|err| panic!("list {dir}: {err}"));
    let mut names: Vec<String> = page
        .entries
        .iter()
        .map(|e| e.display_name.clone())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn cancel_during_a_large_file_stops_within_one_chunk() {
    let bytes = vec![b'x'; 4096 * 4 + 1];
    let fake = FakePlatform::builder()
        .dir("src")
        .file("src/big", &bytes)
        .dir("dst")
        .build();
    let fs = provider(&fake);
    let gate = fake.hold_write(3);

    let mut handle = fs
        .start(copy_into(
            vec![vpath(&fs, &p("src/big"))],
            vpath(&fs, &p("dst")),
        ))
        .await
        .unwrap_or_else(|err| panic!("start: {err}"));
    assert!(
        gate.wait_for_waiter(Duration::from_secs(5)),
        "the third write never blocked"
    );
    handle.cancel();
    gate.release();
    let events = drain(&mut handle).await;

    let summary = summary(&events);
    assert!(
        summary.cancelled,
        "the summary is not cancelled: {events:?}"
    );
    assert_eq!(summary.failed, 1, "failed items in {events:?}");
    assert!(
        events.iter().any(|event| matches!(
            event,
            OperationEvent::ItemFailed {
                error: EngineError::Cancelled,
                ..
            }
        )),
        "no ItemFailed(Cancelled) in {events:?}"
    );

    // The third write was already in flight; the loop stops before a fourth.
    let writes = fake
        .call_log()
        .into_iter()
        .filter(|(op, path, _)| *op == PlatformOp::WriteChunk && path == &p("dst/big"))
        .count();
    assert_eq!(writes, 3, "chunks written after cancellation");

    // Rollback removed the partial file.
    assert_eq!(
        names(&fs, &vpath(&fs, &p("dst"))).await,
        Vec::<String>::new()
    );
}

#[tokio::test]
async fn cancel_keeps_completed_items_and_starts_no_new_one() {
    let fake = FakePlatform::builder()
        .dir("src")
        .file("src/a", b"a")
        .file("src/b", vec![b'b'; 4096 * 4])
        .dir("dst")
        .build();
    let fs = provider(&fake);
    // The first write is `a`; hold the second, which is `b`'s first chunk.
    let gate = fake.hold_write(2);

    let mut handle = fs
        .start(copy_into(
            vec![vpath(&fs, &p("src/a")), vpath(&fs, &p("src/b"))],
            vpath(&fs, &p("dst")),
        ))
        .await
        .unwrap_or_else(|err| panic!("start: {err}"));

    // Wait until the first Item is done and the second is blocked on its first
    // write, then cancel.
    let mut events = Vec::new();
    loop {
        let event = tokio::time::timeout(Duration::from_secs(10), handle.next())
            .await
            .unwrap_or_else(|_| panic!("no event while waiting for items_done 1: {events:?}"))
            .unwrap_or_else(|| panic!("the stream ended early: {events:?}"));
        let done = matches!(event, OperationEvent::Progress { items_done: 1, .. });
        events.push(event);
        if done {
            break;
        }
    }
    assert!(
        gate.wait_for_waiter(Duration::from_secs(5)),
        "the second Item never blocked"
    );
    handle.cancel();
    gate.release();
    events.extend(drain(&mut handle).await);

    let summary = summary(&events);
    assert_eq!(
        summary
            .completed
            .iter()
            .map(|item| item
                .source
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned())
            .collect::<Vec<_>>(),
        vec!["a".to_owned()],
        "completed items in {events:?}"
    );
    assert!(
        summary.cancelled,
        "the summary is not cancelled: {events:?}"
    );
    assert_eq!(
        names(&fs, &vpath(&fs, &p("dst"))).await,
        vec!["a".to_owned()],
        "the destination after cancelling the second Item"
    );
}

#[tokio::test]
async fn cross_device_move_with_a_failed_source_delete_keeps_both() {
    let fake = FakePlatform::builder()
        .dir("dst")
        .device("src")
        .file("src/f.txt", b"hello")
        .build();
    let fs = provider(&fake);
    fake.inject_fault(Fault::on(PlatformOp::RemoveFile).under(p("src")).always());

    let events = run(
        &fs,
        move_into(vec![vpath(&fs, &p("src/f.txt"))], vpath(&fs, &p("dst"))),
    )
    .await;
    let summary = summary(&events);
    assert_eq!(summary.failed, 1, "failed items in {events:?}");

    let failed = events
        .iter()
        .find_map(|event| match event {
            OperationEvent::ItemFailed {
                error, remaining, ..
            } => Some((error, remaining)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no ItemFailed in {events:?}"));
    assert_eq!(failed.1.len(), 1, "remaining entries in {events:?}");
    assert_eq!(
        failed.1[0].file_name().unwrap().to_string_lossy(),
        "f.txt",
        "the remaining entry names the copy"
    );

    // Both copies are complete: the source is intact and the copy is kept.
    assert!(fake.lstat(&p("src/f.txt")).is_ok());
    assert!(fake.lstat(&p("dst/f.txt")).is_ok());
}

#[tokio::test]
async fn cross_device_move_with_a_skip_fails_and_keeps_the_source() {
    let fake = FakePlatform::builder()
        .dir("dst")
        .device("src")
        .file("src/a", b"a")
        .special("src/fifo")
        .build();
    let fs = provider(&fake);

    let events = run(
        &fs,
        move_into(vec![vpath(&fs, &p("src"))], vpath(&fs, &p("dst"))),
    )
    .await;
    let summary = summary(&events);
    assert_eq!(summary.failed, 1, "failed items in {events:?}");
    assert!(
        events.iter().any(|event| matches!(
            event,
            OperationEvent::ItemFailed {
                error: EngineError::Unsupported { .. },
                ..
            }
        )),
        "the failure is not the skipped special file: {events:?}"
    );
    assert!(fake.lstat(&p("src/a")).is_ok(), "the source file is gone");
    assert!(
        fake.lstat(&p("src/fifo")).is_ok(),
        "the source special file is gone"
    );
    assert_eq!(
        names(&fs, &vpath(&fs, &p("dst"))).await,
        Vec::<String>::new(),
        "the destination after a rolled-back move"
    );
}

#[tokio::test]
async fn cross_device_move_flushes_before_deleting() {
    let fake = FakePlatform::builder()
        .dir("dst")
        .device("src")
        .file("src/f.txt", b"hello")
        .build();
    let fs = provider(&fake);

    let events = run(
        &fs,
        move_into(vec![vpath(&fs, &p("src/f.txt"))], vpath(&fs, &p("dst"))),
    )
    .await;
    assert_eq!(summary(&events).failed, 0, "failed items in {events:?}");

    let log = fake.call_log();
    let flushed = log
        .iter()
        .position(|(op, path, durable)| {
            *op == PlatformOp::FinishWrite && path == &p("dst/f.txt") && *durable == Some(true)
        })
        .unwrap_or_else(|| panic!("no durable finish in {log:?}"));
    let removed = log
        .iter()
        .position(|(op, path, _)| *op == PlatformOp::RemoveFile && path == &p("src/f.txt"))
        .unwrap_or_else(|| panic!("no source removal in {log:?}"));
    assert!(
        flushed < removed,
        "the source was removed before the copy was flushed: {log:?}"
    );
}

#[tokio::test]
async fn rollback_reports_entries_it_could_not_remove() {
    let fake = FakePlatform::builder()
        .dir("dst")
        .device("src")
        .file("src/a.txt", b"a")
        .special("src/fifo")
        .build();
    let fs = provider(&fake);
    // The copy fails on the special file, and rollback cannot remove the file
    // it already created.
    fake.inject_fault(Fault::on(PlatformOp::RemoveFile).under(p("dst")).always());

    let events = run(
        &fs,
        move_into(vec![vpath(&fs, &p("src"))], vpath(&fs, &p("dst"))),
    )
    .await;
    let remaining = events
        .iter()
        .find_map(|event| match event {
            OperationEvent::ItemFailed { remaining, .. } => Some(remaining.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no ItemFailed in {events:?}"));
    assert!(
        remaining
            .iter()
            .any(|path| path.as_path() == p("dst/src/a.txt")),
        "rollback did not report the file it could not remove: {remaining:?}"
    );
    assert!(
        fake.lstat(&p("dst/src/a.txt")).is_ok(),
        "the file reported as remaining is gone"
    );
}

#[tokio::test]
async fn rollback_never_touches_entries_it_did_not_create() {
    let fake = FakePlatform::builder()
        .dir("src")
        .file("src/a.txt", b"a")
        .dir("dst")
        .build();
    let fs = provider(&fake);
    let gate = fake.hold_write(1);

    let mut handle = fs
        .start(copy_into(
            vec![vpath(&fs, &p("src"))],
            vpath(&fs, &p("dst")),
        ))
        .await
        .unwrap_or_else(|err| panic!("start: {err}"));
    assert!(
        gate.wait_for_waiter(Duration::from_secs(5)),
        "the first write never blocked"
    );

    // Someone else puts a file inside the directory the engine created.
    let mut writer = fake
        .create_new(&p("dst/src/not-mine.txt"))
        .unwrap_or_else(|err| panic!("create_new: {err}"));
    writer
        .write_chunk(b"mine")
        .unwrap_or_else(|err| panic!("write: {err}"));
    writer
        .finish(false)
        .unwrap_or_else(|err| panic!("finish: {err}"));

    handle.cancel();
    gate.release();
    let events = drain(&mut handle).await;
    assert!(summary(&events).cancelled, "not cancelled: {events:?}");

    assert!(
        fake.lstat(&p("dst/src/not-mine.txt")).is_ok(),
        "rollback removed a file it did not create"
    );
    assert!(
        fake.lstat(&p("dst/src/a.txt")).is_err(),
        "rollback kept the file it created"
    );
}

#[tokio::test]
async fn trash_refuses_removable_and_network_roots() {
    let fake = FakePlatform::builder()
        .dir("usb")
        .file("usb/f.txt", b"u")
        .add_root("usb", Some("USB"), RootKind::Removable)
        .dir("share")
        .file("share/f.txt", b"s")
        .add_root("share", Some("Share"), RootKind::Network)
        .build();
    let fs = provider(&fake);

    for relative in ["usb/f.txt", "share/f.txt"] {
        let events = run(
            &fs,
            OperationRequest {
                kind: OperationKind::Trash,
                sources: vec![vpath(&fs, &p(relative))],
                destination: None,
            },
        )
        .await;
        let summary = summary(&events);
        assert_eq!(summary.failed, 1, "failed items for {relative}: {events:?}");
        assert!(
            events.iter().any(|event| matches!(
                event,
                OperationEvent::ItemFailed {
                    error: EngineError::Unsupported { operation, .. },
                    ..
                } if operation == "trash"
            )),
            "the refusal is not Unsupported(trash): {events:?}"
        );
        assert!(fake.lstat(&p(relative)).is_ok(), "{relative} was removed");
    }
    assert!(fake.trashed().is_empty(), "something was trashed");
}

#[tokio::test]
async fn trash_cancel_waits_for_the_current_item() {
    let fake = FakePlatform::builder().file("f.txt", b"f").build();
    let gate = Gate::new();
    gate.close();
    let platform = Override::new(fake.clone(), Mode::BlockTrash(gate.clone()));
    let fs = LocalFs::new(ProviderId::new("operations-fake"), Arc::new(platform));

    let mut handle = fs
        .start(OperationRequest {
            kind: OperationKind::Trash,
            sources: vec![npath(&p("f.txt"))],
            destination: None,
        })
        .await
        .unwrap_or_else(|err| panic!("start: {err}"));
    assert!(
        gate.wait_for_waiter(Duration::from_secs(5)),
        "trash never blocked"
    );
    handle.cancel();
    gate.release();
    let events = drain(&mut handle).await;

    let summary = summary(&events);
    assert_eq!(
        summary.completed.len(),
        1,
        "the current Item was abandoned: {events:?}"
    );
    assert!(
        !summary.cancelled,
        "the finished item was reported cancelled"
    );
}

#[tokio::test]
async fn a_panicking_item_is_reported_and_finishes() {
    let fake = FakePlatform::builder()
        .dir("src")
        .file("src/a.txt", b"a")
        .dir("dst")
        .build();
    let platform = Override::new(fake.clone(), Mode::PanicOnReadChunk);
    let fs = LocalFs::new(ProviderId::new("operations-fake"), Arc::new(platform));

    let events = run_with_any(&fs, npath(&p("src")), npath(&p("dst"))).await;
    let summary = summary(&events);
    assert_eq!(summary.failed, 1, "failed items in {events:?}");
    assert!(
        events.iter().any(|event| matches!(
            event,
            OperationEvent::ItemFailed {
                error: EngineError::Internal { .. },
                ..
            }
        )),
        "the panic is not reported as Internal: {events:?}"
    );
}

/// Copy one source into `dest` through any provider.
async fn run_with_any<P: PlatformFs>(
    fs: &LocalFs<P>,
    source: VfsPath,
    dest: VfsPath,
) -> Vec<OperationEvent> {
    let mut handle = fs
        .start(OperationRequest {
            kind: OperationKind::Copy,
            sources: vec![source],
            destination: Some(dest),
        })
        .await
        .unwrap_or_else(|err| panic!("start: {err}"));
    drain(&mut handle).await
}

#[tokio::test]
async fn progress_is_throttled_and_lossy_when_full() {
    let fake = FakePlatform::builder()
        .dir("src")
        .file("src/a", vec![b'a'; 4096 * 3])
        .dir("dst")
        .build();
    // One hour between progress events, so only the first one is due.
    let fs = provider_with(&fake, 4096, Duration::from_secs(3600), 1);
    let events = run(
        &fs,
        copy_into(vec![vpath(&fs, &p("src/a"))], vpath(&fs, &p("dst"))),
    )
    .await;
    summary(&events);
    let progress = events
        .iter()
        .filter(|event| matches!(event, OperationEvent::Progress { .. }))
        .count();
    assert!(
        progress <= 1,
        "the throttle sent {progress} progress events"
    );
}

#[tokio::test]
async fn progress_totals_never_decrease() {
    let fake = FakePlatform::builder()
        .dir("src")
        .file("src/a", vec![b'a'; 4096 * 2])
        .file("src/b", vec![b'b'; 10])
        .dir("dst")
        .build();
    let fs = provider(&fake);
    let events = run(
        &fs,
        copy_into(vec![vpath(&fs, &p("src"))], vpath(&fs, &p("dst"))),
    )
    .await;
    summary(&events);

    let mut last_bytes = 0u64;
    let mut last_items = 0u64;
    let mut seen = 0usize;
    for event in &events {
        if let OperationEvent::Progress {
            items_done,
            bytes_done,
            bytes_total,
            ..
        } = event
        {
            seen += 1;
            assert!(
                *bytes_done >= last_bytes,
                "bytes_done decreased: {events:?}"
            );
            assert!(
                *items_done >= last_items,
                "items_done decreased: {events:?}"
            );
            assert!(
                *bytes_done <= *bytes_total,
                "bytes_done above total: {events:?}"
            );
            last_bytes = *bytes_done;
            last_items = *items_done;
        }
    }
    assert!(seen > 0, "no progress was reported: {events:?}");
    let progress = events
        .iter()
        .rev()
        .find_map(|event| match event {
            OperationEvent::Progress {
                bytes_done,
                bytes_total,
                ..
            } => Some((*bytes_done, *bytes_total)),
            _ => None,
        })
        .unwrap();
    assert_eq!(progress.0, 4096 * 2 + 10, "the final bytes_done");
    assert!(progress.1 >= progress.0, "the final bytes_total");
}

#[tokio::test]
async fn move_fallback_adds_to_bytes_total() {
    let fake = FakePlatform::builder()
        .dir("dst")
        .device("src")
        .file("src/f.txt", vec![b'f'; 4096 * 3])
        .build();
    let fs = provider(&fake);
    let events = run(
        &fs,
        move_into(vec![vpath(&fs, &p("src/f.txt"))], vpath(&fs, &p("dst"))),
    )
    .await;
    summary(&events);

    let total = events
        .iter()
        .filter_map(|event| match event {
            OperationEvent::Progress { bytes_total, .. } => Some(*bytes_total),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    assert_eq!(total, 4096 * 3, "the fallback did not raise bytes_total");
}

#[tokio::test]
async fn read_only_provider_reports_unsupported() {
    let provider = ReadOnlyProvider;

    let start = provider
        .start(OperationRequest {
            kind: OperationKind::Copy,
            sources: Vec::new(),
            destination: None,
        })
        .await;
    match start {
        Err(EngineError::Unsupported { operation }) => assert_eq!(operation, "start"),
        other => panic!("expected Unsupported(start), got {other:?}"),
    }
}

#[tokio::test]
async fn copy_of_a_junction_is_skipped() {
    let fake = FakePlatform::builder()
        .dir("src")
        .symlink_of_kind("src/j", "target", LinkKind::Junction)
        .dir("dst")
        .build();
    let fs = provider(&fake);
    let events = run(
        &fs,
        copy_into(vec![vpath(&fs, &p("src"))], vpath(&fs, &p("dst"))),
    )
    .await;
    let summary = summary(&events);
    assert_eq!(summary.failed, 0, "failed items in {events:?}");
    assert_eq!(summary.skipped, 1, "skipped entries in {events:?}");
    assert_eq!(
        names(&fs, &vpath(&fs, &p("dst/src"))).await,
        Vec::<String>::new(),
        "the copied folder"
    );
}

#[tokio::test]
async fn copy_of_a_link_without_privilege_is_skipped() {
    let fake = FakePlatform::builder()
        .dir("src")
        .file("src/a.txt", b"a")
        .symlink("src/l", "a.txt")
        .dir("dst")
        .build();
    let fs = provider(&fake);
    fake.inject_fault(Fault::on(PlatformOp::CreateSymlink).error(PlatformError::PermissionDenied));
    let events = run(
        &fs,
        copy_into(vec![vpath(&fs, &p("src"))], vpath(&fs, &p("dst"))),
    )
    .await;
    let summary = summary(&events);
    assert_eq!(summary.failed, 0, "failed items in {events:?}");
    assert_eq!(summary.skipped, 1, "skipped entries in {events:?}");
    assert_eq!(
        names(&fs, &vpath(&fs, &p("dst/src"))).await,
        vec!["a.txt".to_owned()],
        "the copied folder"
    );
}

#[tokio::test]
async fn metadata_failure_is_a_skip_not_a_failure() {
    let fake = FakePlatform::builder()
        .dir("src")
        .file("src/a.txt", b"a")
        .dir("dst")
        .build();
    let fs = provider(&fake);
    fake.inject_fault(Fault::on(PlatformOp::SetCopiedMeta).always());
    let events = run(
        &fs,
        copy_into(vec![vpath(&fs, &p("src"))], vpath(&fs, &p("dst"))),
    )
    .await;
    let summary = summary(&events);
    assert_eq!(summary.failed, 0, "failed items in {events:?}");
    assert!(summary.skipped >= 1, "no skip was reported: {events:?}");
    assert_eq!(summary.completed.len(), 1, "completed items in {events:?}");
}

#[tokio::test]
async fn a_swapped_directory_fails_the_item() {
    let fake = FakePlatform::builder()
        .dir("src")
        .dir("src/sub")
        .file("src/sub/f.txt", b"f")
        .dir("dst")
        .build();
    let platform = Override::new(
        fake.clone(),
        Mode::SwapCanonical {
            target: p("src/sub"),
            replacement: p("elsewhere"),
        },
    );
    let fs = LocalFs::new(ProviderId::new("operations-fake"), Arc::new(platform));

    let events = run_with_any(&fs, npath(&p("src")), npath(&p("dst"))).await;
    let summary = summary(&events);
    assert_eq!(summary.failed, 1, "failed items in {events:?}");
    assert!(
        events.iter().any(|event| matches!(
            event,
            OperationEvent::ItemFailed {
                error: EngineError::Internal { message },
                ..
            } if message.contains("changed")
        )),
        "the swap is not reported as a changed directory: {events:?}"
    );
    assert!(
        fake.lstat(&p("dst/src")).is_err(),
        "rollback left the partially copied directory"
    );
}

/// A provider with the read methods and every `Vfs` default.
struct ReadOnlyProvider;

#[async_trait]
impl Vfs for ReadOnlyProvider {
    fn provider_id(&self) -> &ProviderId {
        static ID: std::sync::OnceLock<ProviderId> = std::sync::OnceLock::new();
        ID.get_or_init(|| ProviderId::new("read-only"))
    }

    async fn roots(&self) -> Result<Vec<Root>> {
        Ok(Vec::new())
    }

    async fn list(&self, _path: &VfsPath, _options: ListOptions) -> Result<DirectoryPage> {
        Err(EngineError::unsupported("list"))
    }

    async fn stat(&self, _path: &VfsPath) -> Result<Entry> {
        Err(EngineError::unsupported("stat"))
    }

    async fn read(&self, _path: &VfsPath, _options: ReadOptions) -> Result<FileReadResult> {
        Err(EngineError::unsupported("read"))
    }

    async fn watch(&self, _path: &VfsPath, _options: WatchOptions) -> Result<WatchHandle> {
        Err(EngineError::unsupported("watch"))
    }
}

/// What [`Override`] changes about its inner platform.
#[derive(Clone)]
enum Mode {
    /// Panic in the first reader's `read_chunk`.
    PanicOnReadChunk,
    /// Report `replacement` for `target`, and the truth for everything else.
    SwapCanonical {
        target: PathBuf,
        replacement: PathBuf,
    },
    /// Block in `trash` until the gate opens.
    BlockTrash(Gate),
}

/// A platform that forwards everything, changing only what [`Mode`] says.
#[derive(Clone)]
struct Override<P> {
    inner: P,
    mode: Mode,
}

impl<P> Override<P> {
    fn new(inner: P, mode: Mode) -> Self {
        Self { inner, mode }
    }
}

impl<P: PlatformFs> PlatformFs for Override<P> {
    fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
        self.inner.roots()
    }

    fn open_dir(&self, path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
        self.inner.open_dir(path)
    }

    fn lstat(&self, path: &Path) -> PlatformResult<PlatformMeta> {
        self.inner.lstat(path)
    }

    fn read_at(&self, path: &Path, offset: u64, max_bytes: u64) -> PlatformResult<PlatformRead> {
        self.inner.read_at(path, offset, max_bytes)
    }

    fn canonicalize(&self, path: &Path) -> PlatformResult<PathBuf> {
        if let Mode::SwapCanonical {
            target,
            replacement,
        } = &self.mode
            && path == target
        {
            return Ok(replacement.clone());
        }
        self.inner.canonicalize(path)
    }

    fn create_dir(&self, path: &Path) -> PlatformResult<()> {
        self.inner.create_dir(path)
    }

    fn rename_noreplace(&self, from: &Path, to: &Path) -> PlatformResult<()> {
        self.inner.rename_noreplace(from, to)
    }

    fn open_read(&self, path: &Path) -> PlatformResult<Box<dyn PlatformReader>> {
        let reader = self.inner.open_read(path)?;
        match self.mode {
            Mode::PanicOnReadChunk => Ok(Box::new(PanickingReader(reader))),
            _ => Ok(reader),
        }
    }

    fn create_new(&self, path: &Path) -> PlatformResult<Box<dyn PlatformWriter>> {
        self.inner.create_new(path)
    }

    fn read_link(&self, path: &Path) -> PlatformResult<PlatformLink> {
        self.inner.read_link(path)
    }

    fn create_symlink(&self, link: &PlatformLink, path: &Path) -> PlatformResult<()> {
        self.inner.create_symlink(link, path)
    }

    fn set_copied_meta(&self, source: &Path, copy: &Path) -> PlatformResult<()> {
        self.inner.set_copied_meta(source, copy)
    }

    fn remove_file(&self, path: &Path) -> PlatformResult<()> {
        self.inner.remove_file(path)
    }

    fn remove_dir(&self, path: &Path) -> PlatformResult<()> {
        self.inner.remove_dir(path)
    }

    fn trash(&self, path: &Path) -> PlatformResult<()> {
        if let Mode::BlockTrash(gate) = &self.mode
            && !gate.pass()
        {
            return Err(PlatformError::Io {
                kind: engine_core::IoKind::TimedOut,
                message: "the trash gate was not released in time".to_owned(),
            });
        }
        self.inner.trash(path)
    }

    fn validate_name(
        &self,
        name: &std::ffi::OsStr,
    ) -> std::result::Result<(), engine_core::NameRule> {
        self.inner.validate_name(name)
    }
}

/// A reader that panics in `read_chunk`, to test the panic guard.
struct PanickingReader(Box<dyn PlatformReader>);

impl PlatformReader for PanickingReader {
    fn read_chunk(&mut self, buf: &mut [u8]) -> PlatformResult<usize> {
        let _ = buf;
        let _ = &mut self.0;
        panic!("injected reader panic");
    }
}
