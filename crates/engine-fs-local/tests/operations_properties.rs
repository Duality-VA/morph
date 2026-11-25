//! Property tests for the operation engine, on the fake platform.
//!
//! This file grows with tasks 9.10 to 9.15. It starts with Property 1, which
//! needs only the naming helpers.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};

use engine_core::NameRule;
use engine_fs_local::names::test_support::{KeepBothFailure, conflict_name, keep_both, split_name};
use engine_fs_local::spi::{PlatformError, PlatformFs};
use engine_fs_local::testing::FakePlatform;
use proptest::prelude::*;

/// The fake's rules, as the operation engine sees them.
fn validate(name: &OsStr) -> Result<(), NameRule> {
    let platform = FakePlatform::builder().build();
    platform.validate_name(name)
}

/// An alphabet an NTFS or ext4 name may use: letters, digits, space, dot and
/// hyphen. It deliberately includes no separator, so every generated name is
/// accepted by the fake rules apart from the length limit.
fn name_strategy() -> impl Strategy<Value = String> {
    proptest::collection::vec(
        prop::sample::select(
            "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 .-"
                .chars()
                .collect::<Vec<_>>(),
        ),
        1..40,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(120))]

    // Feature: engine-operations, Property 1: Conflict names are valid, fresh,
    // and keep the extension
    // **Validates: Requirements 15.3, 15.4, 15.5, 15.8, 24.1**
    #[test]
    fn p1_a_conflict_name_is_valid_fresh_and_keeps_the_extension(
        name in name_strategy(),
        is_dir in any::<bool>(),
        taken_variants in proptest::collection::vec(1u32..21, 0..=20),
    ) {
        // The generated name must itself be acceptable evidence for the
        // property; a name the rules refuse proves nothing about naming.
        prop_assume!(validate(OsStr::new(&name)).is_ok());

        let mut taken: BTreeSet<OsString> = BTreeSet::new();
        taken.insert(OsString::from(&name));
        for variant in &taken_variants {
            taken.insert(conflict_name(OsStr::new(&name), *variant, is_dir));
        }

        let chosen = keep_both(
            OsStr::new(&name),
            is_dir,
            validate,
            |candidate| {
                if taken.contains(candidate) {
                    Err(PlatformError::AlreadyExists)
                } else {
                    Ok(candidate.to_os_string())
                }
            },
        );

        let chosen = match chosen {
            Ok(chosen) => chosen,
            Err(KeepBothFailure::Platform(PlatformError::AlreadyExists)) => {
                // Only reachable when all ten thousand names are taken; the
                // generator never builds that set.
                prop_assert!(false, "keep_both exhausted every candidate for {name:?}");
                return Ok(());
            }
            Err(other) => {
                prop_assert!(false, "keep_both failed for {name:?}: {other:?}");
                return Ok(());
            }
        };

        prop_assert!(
            validate(&chosen).is_ok(),
            "the chosen name {chosen:?} breaks a rule: {:?}",
            validate(&chosen)
        );
        prop_assert!(
            !taken.contains(&chosen),
            "the chosen name {chosen:?} is already taken"
        );
        // The suffix is inserted before the original extension. Re-splitting
        // the variant would be wrong: `a.` has no extension, yet `a. (1)` has
        // an interior dot, so the property checks the construction instead.
        let (original_stem, original_ext) = split_name(OsStr::new(&name), is_dir);
        let chosen_text = match chosen.to_str() {
            Some(text) => text,
            None => {
                prop_assert!(false, "a generated name must stay valid UTF-8");
                return Ok(());
            }
        };
        let stem_text = original_stem.to_string_lossy();
        let ext_text = original_ext.to_string_lossy();
        prop_assert!(
            chosen_text.starts_with(stem_text.as_ref()),
            "the chosen name {chosen_text:?} does not keep the stem {stem_text:?}"
        );
        prop_assert!(
            chosen_text.ends_with(ext_text.as_ref()),
            "the chosen name {chosen_text:?} does not keep the extension {ext_text:?}"
        );
        let middle = &chosen_text[stem_text.len()..chosen_text.len() - ext_text.len()];
        let numbered = middle
            .strip_prefix(" (")
            .and_then(|rest| rest.strip_suffix(')'))
            .is_some_and(|digits| {
                !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
            });
        prop_assert!(
            numbered,
            "the chosen name {chosen_text:?} lacks an ` (n)` before {ext_text:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Shared helpers for Properties 2, 3, 7, 8, 9, and 10.
// ---------------------------------------------------------------------------

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use engine_core::{
    EngineError, EntryKind, ListOptions, OperationEvent, OperationKind, OperationRequest,
    OperationSummary, ProviderId, ReadOptions, Vfs, VfsPath,
};
use engine_fs_local::provider::{LocalFs, LocalFsConfig};
use engine_fs_local::testing::{Fault, PlatformOp};

/// One generated tree entry, relative to `src`.
#[derive(Debug, Clone)]
struct Node {
    path: PathBuf,
    kind: NodeKind,
    bytes: Vec<u8>,
    target: String,
}

/// What a generated entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NodeKind {
    Dir,
    File,
    Link,
}

/// One entry of a snapshot, in sorted order.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Snap {
    rel: String,
    kind: &'static str,
    payload: Vec<u8>,
    readonly: bool,
}

/// A tree of at most a dozen entries, depth at most four.
fn tree_nodes() -> impl Strategy<Value = Vec<Node>> {
    proptest::collection::vec(node_strategy(), 0..=12).prop_map(|nodes| {
        let mut seen = BTreeSet::new();
        nodes
            .into_iter()
            .enumerate()
            .filter_map(|(index, mut node)| {
                // A path may be generated twice; the first node keeps it.
                let key = (node.path.clone(), index);
                if seen.insert(node.path.clone()) {
                    node.path = key.0;
                    Some(node)
                } else {
                    None
                }
            })
            .collect()
    })
}

/// One generated entry.
fn node_strategy() -> impl Strategy<Value = Node> {
    (
        0usize..4,
        "[a-z]{1,6}",
        0u8..3,
        proptest::collection::vec(any::<u8>(), 0..=2 * 4096),
        prop::sample::select(vec!["missing".to_owned(), "a.txt".to_owned()]),
    )
        .prop_map(|(depth, name, kind, bytes, target)| {
            let mut path = PathBuf::from("src");
            for level in 0..depth {
                path.push(format!("d{level}"));
            }
            path.push(name);
            let kind = match kind {
                0 => NodeKind::Dir,
                1 => NodeKind::File,
                _ => NodeKind::Link,
            };
            Node {
                path,
                kind,
                bytes,
                target,
            }
        })
}

/// Builds a fake with the generated tree and an empty `dst`.
fn build_fake(nodes: &[Node], other_device: bool) -> FakePlatform {
    let mut builder = FakePlatform::builder().dir("src").dir("dst");
    if other_device {
        builder = builder.device("src");
    }
    for node in nodes {
        builder = match node.kind {
            NodeKind::Dir => builder.dir(&node.path),
            NodeKind::File => builder.file(&node.path, &node.bytes),
            NodeKind::Link => builder.symlink(&node.path, &node.target),
        };
    }
    builder.build()
}

/// The fake's native path for a fixture-relative path.
fn p(relative: &str) -> PathBuf {
    FakePlatform::root().join(relative)
}

/// The `VfsPath` of a fixture-relative path, in the test provider.
fn vp(relative: &str) -> VfsPath {
    VfsPath::new(ProviderId::new("operations-properties"), p(relative))
        .unwrap_or_else(|err| panic!("cannot build a path for {relative}: {err}"))
}

/// A provider over `fake` with a 4 KiB chunk and every progress event.
fn fake_fs(fake: &FakePlatform) -> LocalFs<FakePlatform> {
    LocalFs::with_config(
        ProviderId::new("operations-properties"),
        Arc::new(fake.clone()),
        LocalFsConfig {
            operation_chunk_size: 4096,
            operation_progress_interval: Duration::ZERO,
            operation_queue_capacity: 64,
            ..LocalFsConfig::default()
        },
    )
}

/// A current-thread runtime for one property case.
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("cannot build a tokio runtime")
}

/// A copy of `sources` into `dst`.
fn copy_request(sources: Vec<VfsPath>) -> OperationRequest {
    OperationRequest {
        kind: OperationKind::Copy,
        sources,
        destination: Some(vp("dst")),
    }
}

/// A move of `sources` into `dst`.
fn move_request(sources: Vec<VfsPath>) -> OperationRequest {
    OperationRequest {
        kind: OperationKind::Move,
        sources,
        destination: Some(vp("dst")),
    }
}

/// Starts `request` and drains the stream.
fn run(
    runtime: &tokio::runtime::Runtime,
    fs: &LocalFs<FakePlatform>,
    request: OperationRequest,
) -> Vec<OperationEvent> {
    let mut handle = runtime
        .block_on(fs.start(request))
        .unwrap_or_else(|err| panic!("start failed: {err}"));
    drain(runtime, &mut handle)
}

/// Drains a handle to `Finished`.
fn drain(
    runtime: &tokio::runtime::Runtime,
    handle: &mut engine_core::OperationHandle,
) -> Vec<OperationEvent> {
    runtime.block_on(async {
        let mut events = Vec::new();
        loop {
            match tokio::time::timeout(Duration::from_secs(30), handle.next()).await {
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
    })
}

/// The single `Finished` summary, which must be last.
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

/// Reads every byte of `path`.
async fn read_all(fs: &impl Vfs, path: &VfsPath) -> Result<Vec<u8>, EngineError> {
    let mut bytes = Vec::new();
    loop {
        let result = fs
            .read(
                path,
                ReadOptions {
                    offset: bytes.len() as u64,
                    max_bytes: 4096,
                },
            )
            .await?;
        bytes.extend_from_slice(&result.bytes);
        if result.eof || result.bytes.is_empty() {
            return Ok(bytes);
        }
    }
}

/// A sorted snapshot of everything below `dir`.
async fn snapshot(fs: &impl Vfs, dir: &VfsPath) -> Result<Vec<Snap>, EngineError> {
    let mut entries = Vec::new();
    let mut stack = vec![(dir.clone(), String::new())];
    while let Some((current, prefix)) = stack.pop() {
        let page = fs
            .list(
                &current,
                ListOptions {
                    include_hidden: true,
                    follow_symlinks: false,
                    cursor: None,
                    limit: None,
                },
            )
            .await?;
        for entry in page.entries {
            let rel = if prefix.is_empty() {
                entry.display_name.clone()
            } else {
                format!("{prefix}/{}", entry.display_name)
            };
            match entry.kind {
                EntryKind::Directory => {
                    entries.push(Snap {
                        rel: rel.clone(),
                        kind: "dir",
                        payload: Vec::new(),
                        readonly: false,
                    });
                    stack.push((entry.path.clone(), rel));
                }
                EntryKind::File => {
                    let payload = read_all(fs, &entry.path).await?;
                    entries.push(Snap {
                        rel,
                        kind: "file",
                        payload,
                        readonly: entry.readonly,
                    });
                }
                EntryKind::Symlink => entries.push(Snap {
                    rel,
                    kind: "link",
                    payload: entry.symlink_target.unwrap_or_default().into_bytes(),
                    readonly: entry.readonly,
                }),
                _ => entries.push(Snap {
                    rel,
                    kind: "other",
                    payload: Vec::new(),
                    readonly: entry.readonly,
                }),
            }
        }
    }
    entries.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(entries)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(120))]

    // Feature: engine-operations, Property 2: Rollback restores the
    // destination
    // **Validates: Requirements 13.2, 17.1, 17.2, 17.3, 17.5, 24.2**
    #[test]
    fn p2_a_failed_copy_restores_the_destination(nodes in tree_nodes(), k in 0usize..64) {
        let runtime = runtime();
        let plain = build_fake(&nodes, false);
        let fs = fake_fs(&plain);
        let before = runtime
            .block_on(snapshot(&fs, &vp("dst")))
            .expect("snapshot of an empty destination");

        // A clean copy on a fresh fake gives the number of copy calls.
        let clean = build_fake(&nodes, false);
        let clean_fs = fake_fs(&clean);
        let clean_events = run(&runtime, &clean_fs, copy_request(vec![vp("src")]));
        if summary(&clean_events).failed > 0 {
            // A generated tree the fake refuses proves nothing about rollback.
            return Ok(());
        }
        let calls = clean.call_count(Fault::COPY_OPS);
        if calls == 0 {
            return Ok(());
        }

        plain.inject_fault(Fault::any_of(Fault::COPY_OPS).after(k % calls));
        let events = run(&runtime, &fs, copy_request(vec![vp("src")]));
        let outcome = summary(&events);
        let after = runtime
            .block_on(snapshot(&fs, &vp("dst")))
            .expect("snapshot after a failed copy");
        if outcome.failed > 0 {
            prop_assert!(outcome.failed >= 1);
            prop_assert_eq!(after, before);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(120))]

    // Feature: engine-operations, Property 2: Rollback restores the
    // destination
    // **Validates: Requirements 13.2, 17.1, 17.2, 17.3, 17.5, 24.2**
    #[test]
    fn p2_cancelling_a_copy_restores_the_destination(nodes in tree_nodes(), k in 1usize..16) {
        let runtime = runtime();
        let plain = build_fake(&nodes, false);
        let fs = fake_fs(&plain);
        let before = runtime
            .block_on(snapshot(&fs, &vp("dst")))
            .expect("snapshot of an empty destination");
        let gate = plain.hold_write(k);
        let mut handle = runtime
            .block_on(fs.start(copy_request(vec![vp("src")])))
            .expect("start");
        // Wait until the copy either reaches the held write or finishes first.
        // A tree can generate fewer than `k` writes, and such a copy never
        // touches the gate: blocking on `wait_for_waiter` would burn its full
        // timeout on every such case. So poll both signals instead. The
        // event stream is a cancel-safe `tokio` channel, so timing out one
        // `next` poll drops no event.
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut events = Vec::new();
        let held = loop {
            if gate.waiting() > 0 {
                break true;
            }
            if Instant::now() > deadline {
                prop_assert!(false, "copy reached neither write {k} nor Finished");
            }
            match runtime.block_on(async {
                tokio::time::timeout(Duration::from_millis(5), handle.next()).await
            }) {
                Ok(Some(event)) => {
                    let finished = matches!(event, OperationEvent::Finished(_));
                    events.push(event);
                    if finished {
                        break false;
                    }
                }
                Ok(None) => break false,
                Err(_elapsed) => {} // No event yet: look at the gate again.
            }
        };
        if !held {
            // The copy finished before the held write: nothing to cancel.
            return Ok(());
        }
        handle.cancel();
        gate.release();
        events.extend(drain(&runtime, &mut handle));
        if summary(&events).cancelled {
            let after = runtime
                .block_on(snapshot(&fs, &vp("dst")))
                .expect("snapshot after a cancelled copy");
            prop_assert_eq!(after, before);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(120))]

    // Feature: engine-operations, Property 3: A successful copy is exact
    // **Validates: Requirements 14.1, 14.2, 14.3, 14.9, 24.3**
    #[test]
    fn p3_a_successful_copy_is_exact(nodes in tree_nodes()) {
        let runtime = runtime();
        let plain = build_fake(&nodes, false);
        let fs = fake_fs(&plain);
        let source = runtime
            .block_on(snapshot(&fs, &vp("src")))
            .expect("snapshot of the source");
        let events = run(&runtime, &fs, copy_request(vec![vp("src")]));
        let outcome = summary(&events);
        // A tree the fake refuses (none, today) would not prove exactness.
        prop_assume!(outcome.failed == 0 && outcome.skipped == 0 && !outcome.cancelled);
        let copied = runtime
            .block_on(snapshot(&fs, &vp("dst/src")))
            .expect("snapshot of the copy");
        prop_assert_eq!(copied, source);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(120))]

    // Feature: engine-operations, Property 7: Nothing is overwritten
    // **Validates: Requirements 15.1, 15.2, 16.1, 6.4, 7.2**
    #[test]
    fn p7_nothing_is_overwritten(
        names in proptest::collection::vec(name_strategy(), 1..=4),
        move_not_copy in any::<bool>(),
    ) {
        // The generated names must be accepted, or they cannot collide.
        prop_assume!(names.iter().all(|name| validate(OsStr::new(name)).is_ok()));
        let mut builder = FakePlatform::builder().dir("src").dir("dst");
        for name in &names {
            builder = builder
                .file(format!("src/{name}"), b"new")
                .file(format!("dst/{name}"), b"old")
                .file(
                    format!(
                        "dst/{}",
                        conflict_name(OsStr::new(name), 1, false).to_string_lossy()
                    ),
                    b"older",
                );
        }
        let fake = builder.build();
        let fs = fake_fs(&fake);
        let runtime = runtime();

        let request = if move_not_copy {
            move_request(names.iter().map(|name| vp(&format!("src/{name}"))).collect())
        } else {
            copy_request(names.iter().map(|name| vp(&format!("src/{name}"))).collect())
        };
        let events = run(&runtime, &fs, request);
        let outcome = summary(&events);
        prop_assert_eq!(outcome.failed, 0, "a copy or move failed: {:?}", events);

        for name in &names {
            let kept = runtime
                .block_on(read_all(&fs, &vp(&format!("dst/{name}"))))
                .expect("the original file");
            prop_assert_eq!(
                kept,
                b"old".to_vec(),
                "the destination file {} changed",
                name
            );
            let variant = format!(
                "dst/{}",
                conflict_name(OsStr::new(name), 1, false).to_string_lossy()
            );
            let older = runtime
                .block_on(read_all(&fs, &vp(&variant)))
                .expect("the original numbered file");
            prop_assert_eq!(older, b"older".to_vec(), "the file {} changed", variant);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(120))]

    // Feature: engine-operations, Property 8: A cross-device move keeps one
    // complete copy
    // **Validates: Requirements 16.2, 16.3, 16.4, 16.5**
    #[test]
    fn p8_a_cross_device_move_keeps_one_complete_copy(nodes in tree_nodes(), k in 0usize..64) {
        let runtime = runtime();
        let plain = build_fake(&nodes, true);
        let fs = fake_fs(&plain);
        let source = runtime
            .block_on(snapshot(&fs, &vp("src")))
            .expect("snapshot of the source");

        // A clean move with every call counted, on a fresh fake.
        let clean = build_fake(&nodes, true);
        let clean_fs = fake_fs(&clean);
        let clean_events = run(&runtime, &clean_fs, move_request(vec![vp("src")]));
        if summary(&clean_events).failed > 0 {
            return Ok(());
        }
        let ops: Vec<PlatformOp> = Fault::COPY_OPS
            .iter()
            .copied()
            .chain([PlatformOp::RemoveFile, PlatformOp::RemoveDir])
            .collect();
        let calls = clean.call_count(&ops);
        if calls == 0 {
            return Ok(());
        }

        plain.inject_fault(Fault::any_of(&ops).after(k % calls));
        let _events = run(&runtime, &fs, move_request(vec![vp("src")]));

        let source_left = runtime.block_on(snapshot(&fs, &vp("src"))).ok();
        let copy = runtime.block_on(snapshot(&fs, &vp("dst/src"))).ok();
        match (&source_left, &copy) {
            // The source delete failed after a complete copy was flushed: the
            // copy must be complete, and the source may be partly deleted.
            (Some(_), Some(copied)) => {
                prop_assert_eq!(copied, &source, "the copy is incomplete");
            }
            // No copy: nothing may have been deleted from the source.
            (Some(left), None) => {
                prop_assert_eq!(left, &source, "the source was left incomplete");
            }
            // The source is gone: the copy must be complete.
            (None, Some(copied)) => {
                prop_assert_eq!(copied, &source, "the copy is incomplete");
            }
            (None, None) => {
                prop_assert!(false, "the move lost every copy of the source");
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(120))]

    // Feature: engine-operations, Property 9: The event stream has one shape
    // **Validates: Requirements 11.3, 11.4, 11.5, 11.6, 12.2, 12.5**
    #[test]
    fn p9_the_event_stream_has_one_shape(nodes in tree_nodes()) {
        let runtime = runtime();
        let plain = build_fake(&nodes, false);
        let fs = fake_fs(&plain);
        let sources = vec![vp("src"), vp("missing")];
        let events = run(&runtime, &fs, copy_request(sources.clone()));
        let outcome = summary(&events);
        let expected: Vec<VfsPath> = sources;
        let mut items_done = 0u64;
        let mut bytes_done = 0u64;
        for event in &events[..events.len().saturating_sub(1)] {
            match event {
                OperationEvent::Progress {
                    items_done: done,
                    items_total,
                    bytes_done: bytes,
                    bytes_total,
                    ..
                } => {
                    prop_assert!(*done >= items_done, "items_done decreased: {:?}", events);
                    prop_assert!(*bytes >= bytes_done, "bytes_done decreased: {:?}", events);
                    prop_assert!(*bytes <= *bytes_total, "bytes_done above total: {:?}", events);
                    prop_assert_eq!(*items_total, 2);
                    items_done = *done;
                    bytes_done = *bytes;
                }
                OperationEvent::ItemFailed { source, .. } => {
                    prop_assert!(expected.contains(source));
                }
                OperationEvent::Skipped { path, .. } => {
                    prop_assert!(path.as_path().starts_with(p("dst")));
                }
                OperationEvent::Finished(_) => {
                    prop_assert!(false, "Finished before the last event: {:?}", events);
                }
                _ => {}
            }
        }
        prop_assert_eq!(outcome.failed, 1, "the missing source did not fail: {:?}", events);
        prop_assert!(
            outcome.completed.iter().all(|item| item.source == vp("src")),
            "an unexpected item completed: {:?}",
            outcome.completed
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(120))]

    // Feature: engine-operations, Property 10: A delete stays inside the item
    // **Validates: Requirements 19.1, 19.2, 19.3**
    #[test]
    fn p10_a_delete_stays_inside_the_item(names in proptest::collection::vec(name_strategy(), 1..=4)) {
        prop_assume!(names.iter().all(|name| validate(OsStr::new(name)).is_ok()));
        let mut builder = FakePlatform::builder()
            .dir("gone")
            .file("target.txt", b"keep");
        for name in &names {
            builder = builder
                .file(format!("gone/{name}"), b"inside")
                .symlink(format!("gone/link-{name}"), "../target.txt");
        }
        let fake = builder.build();
        let fs = fake_fs(&fake);
        let runtime = runtime();

        let events = run(
            &runtime,
            &fs,
            OperationRequest {
                kind: OperationKind::DeletePermanently,
                sources: vec![vp("gone")],
                destination: None,
            },
        );
        let outcome = summary(&events);
        prop_assert_eq!(outcome.failed, 0, "the delete failed: {:?}", events);
        prop_assert!(runtime.block_on(snapshot(&fs, &vp("gone"))).is_err());
        let kept = runtime
            .block_on(read_all(&fs, &vp("target.txt")))
            .expect("the link target");
        prop_assert_eq!(kept, b"keep".to_vec());
    }
}
