//! Properties 9, 10 and 12 on the fake platform.
//!
//! Each case runs on its own current-thread runtime with a timer, because
//! collecting "no event for a while" needs `tokio::time` in the *test*, not in
//! the watch pipeline.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use engine_core::{
    ChangeEvent, EngineError, Entry, ProviderId, Vfs, VfsPath, WatchHandle, WatchOptions,
};
use engine_fs_local::provider::{LocalFs, LocalFsConfig};
use engine_fs_local::spi::{GoneReason, RawWatchEvent};
use engine_fs_local::testing::{FakePlatform, FixtureChange};
use proptest::collection::vec as prop_vec;
use proptest::prelude::*;

const QUIET: Duration = Duration::from_millis(250);

fn vpath(path: &str) -> VfsPath {
    VfsPath::new(ProviderId::new("local"), FakePlatform::path(path))
        .unwrap_or_else(|err| panic!("fixture path rejected: {err}"))
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("a test runtime")
}

fn config() -> LocalFsConfig {
    LocalFsConfig {
        watch_debounce_default: Duration::from_millis(10),
        watch_debounce_max: Duration::from_millis(50),
        watch_liveness_interval: Duration::from_secs(60),
        ..LocalFsConfig::default()
    }
}

/// Reads until no event arrives for [`QUIET`] or the stream ends.
async fn drain(handle: &mut WatchHandle) -> Vec<Result<ChangeEvent, EngineError>> {
    let mut events = Vec::new();
    loop {
        match tokio::time::timeout(QUIET, handle.next()).await {
            Ok(Some(event)) => events.push(event),
            Ok(None) | Err(_) => return events,
        }
    }
}

fn ok_events(events: Vec<Result<ChangeEvent, EngineError>>) -> Vec<ChangeEvent> {
    events
        .into_iter()
        .map(|event| event.unwrap_or_else(|err| panic!("watch failed: {err}")))
        .collect()
}

/// One generated model operation, applied through the factory.
#[derive(Debug, Clone)]
enum Op {
    Create(usize),
    Write(usize),
    Remove(usize),
    Rename { from: usize, to: usize },
    MoveOut(usize),
    MoveIn(usize),
}

fn name(index: usize) -> String {
    format!("n{index:02}")
}

/// Turns generated intents into valid operations over `present`.
fn build_ops(initial: Vec<usize>, intents: Vec<(u8, usize, usize)>) -> Vec<Op> {
    let mut present: BTreeSet<usize> = initial.into_iter().collect();
    let mut ops = Vec::new();
    for (kind, x, y) in intents {
        let here: Vec<usize> = present.iter().copied().collect();
        let absent: Vec<usize> = (0..8).filter(|i| !present.contains(i)).collect();
        let pick = |list: &[usize], at: usize| list.get(at % list.len().max(1)).copied();
        match kind {
            0 => {
                if let Some(index) = pick(&absent, x) {
                    present.insert(index);
                    ops.push(Op::Create(index));
                }
            }
            1 => {
                if let Some(index) = pick(&here, x) {
                    ops.push(Op::Write(index));
                }
            }
            2 => {
                if let Some(index) = pick(&here, x) {
                    present.remove(&index);
                    ops.push(Op::Remove(index));
                }
            }
            3 => {
                if let (Some(from), Some(to)) = (pick(&here, x), pick(&absent, y)) {
                    present.remove(&from);
                    present.insert(to);
                    ops.push(Op::Rename { from, to });
                }
            }
            4 => {
                if let Some(index) = pick(&here, x) {
                    present.remove(&index);
                    ops.push(Op::MoveOut(index));
                }
            }
            _ => {
                if let Some(index) = pick(&absent, x) {
                    present.insert(index);
                    ops.push(Op::MoveIn(index));
                }
            }
        }
    }
    ops
}

/// Applies one model operation to the fake and returns the change it made.
fn apply(fake: &FakePlatform, op: &Op, rename_key: u64) -> FixtureChange {
    let change = match op {
        Op::Create(index) | Op::MoveIn(index) => FixtureChange::CreateFile {
            path: format!("w/{}", name(*index)).into(),
            bytes: b"x".to_vec(),
            hidden: false,
        },
        Op::Write(index) => FixtureChange::Write {
            path: format!("w/{}", name(*index)).into(),
            bytes: vec![b'w'],
        },
        Op::Remove(index) | Op::MoveOut(index) => FixtureChange::Remove {
            path: format!("w/{}", name(*index)).into(),
        },
        Op::Rename { from, to } => FixtureChange::Rename {
            from: format!("w/{}", name(*from)).into(),
            to: format!("w/{}", name(*to)).into(),
        },
    };
    // `MoveOut` and `MoveIn` are modelled with `apply` and an injected
    // rename half, so the pipeline sees the half a real platform reports.
    match op {
        Op::MoveOut(index) => {
            fake.apply(&FixtureChange::Remove {
                path: format!("w/{}", name(*index)).into(),
            })
            .expect("the fake accepts the remove");
            fake.inject(
                "w",
                [RawWatchEvent::MovedFrom {
                    name: name(*index).into(),
                    key: engine_fs_local::spi::RenameKey(rename_key),
                }],
            );
        }
        Op::MoveIn(index) => {
            fake.apply(&FixtureChange::CreateFile {
                path: format!("w/{}", name(*index)).into(),
                bytes: b"x".to_vec(),
                hidden: false,
            })
            .expect("the fake accepts the create");
            fake.inject(
                "w",
                [RawWatchEvent::MovedTo {
                    name: name(*index).into(),
                    key: engine_fs_local::spi::RenameKey(rename_key),
                }],
            );
        }
        _ => {
            fake.apply(&change).expect("the fake accepts the change");
        }
    }
    change
}

fn scenario() -> impl Strategy<Value = (Vec<usize>, Vec<Op>)> {
    (
        prop_vec(0usize..8, 0..=4),
        prop_vec((0u8..6, any::<usize>(), any::<usize>()), 0..=8),
    )
        .prop_map(|(initial, intents)| {
            let ops = build_ops(initial.clone(), intents);
            (initial, ops)
        })
}

// Property 9: Identity matches list
// **Validates: Requirements 7.1, 9.1, 9.2, 9.3, 9.4, 9.7, 9.8, 9.9**
proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    #[test]
    fn identity_matches_list((initial, ops) in scenario()) {
        let mut builder = FakePlatform::builder().dir("w");
        for index in initial {
            builder = builder.file(format!("w/{}", name(index)), b"x");
        }
        let fake = builder.build();
        let platform = Arc::new(fake.clone());
        let fs: LocalFs<FakePlatform> = LocalFs::with_config(
            ProviderId::new("local"),
            platform.clone(),
            config(),
        );
        let dir = vpath("w");

        let runtime = runtime();
        runtime.block_on(async {
            let before = fs
                .list(&dir, engine_core::ListOptions::default())
                .await
                .expect("list before the watch");
            let before_map: std::collections::BTreeMap<String, Entry> = before
                .entries
                .iter()
                .cloned()
                .map(|entry| (entry.display_name.clone(), entry))
                .collect();

            let mut handle = fs
                .watch(&dir, WatchOptions::default())
                .await
                .expect("watch must open");
            for op in &ops {
                let _ = apply(&fake, op, 7);
            }
            let events = ok_events(drain(&mut handle).await);

            let after = fs
                .list(&dir, engine_core::ListOptions::default())
                .await
                .expect("list after the changes");
            let after_map: std::collections::BTreeMap<String, Entry> = after
                .entries
                .iter()
                .cloned()
                .map(|entry| (entry.display_name.clone(), entry))
                .collect();

            for event in &events {
                match event {
                    ChangeEvent::Created { entry } | ChangeEvent::Modified { entry } => {
                        let Some(seen) = after_map.get(&entry.display_name) else {
                            continue;
                        };
                        prop_assert_eq!(&entry.id, &seen.id, "id of {}", entry.display_name);
                        prop_assert_eq!(&entry.path, &seen.path, "path of {}", entry.display_name);
                        prop_assert_eq!(entry.kind, seen.kind, "kind of {}", entry.display_name);
                    }
                    ChangeEvent::Renamed { old_id, old_path, new_entry } => {
                        if let Some(seen) = after_map.get(&new_entry.display_name) {
                            prop_assert_eq!(&new_entry.id, &seen.id);
                            let same_kind = new_entry.kind == seen.kind;
                            prop_assert!(same_kind, "kind of the rename destination");
                        }
                        if let Some(was) = before_map.get(
                            old_path
                                .as_path()
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default()
                                .as_str(),
                        ) {
                            prop_assert_eq!(old_id, &was.id);
                        }
                    }
                    ChangeEvent::Removed { id, path } => {
                        if let Some(name) = path
                            .as_path()
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            && let Some(was) = before_map.get(&name)
                        {
                            prop_assert_eq!(id, &was.id, "Removed id of {}", name);
                            prop_assert_eq!(path, &was.path, "Removed path of {}", name);
                        }
                    }
                    _ => {}
                }
            }
            Ok(())
        }).unwrap_or_else(|err: TestCaseError| panic!("{err}"));
    }
}

// Property 10: Bounded queue
// **Validates: Requirements 14.1, 14.2, 14.3, 14.6, 14.7**
proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    #[test]
    fn a_stalled_consumer_receives_one_rescan_and_no_duplicates(
        capacity in 1usize..=4,
        burst in 1usize..=12,
    ) {
        let fake = FakePlatform::builder().dir("w").build();
        let platform = Arc::new(fake.clone());
        let config = LocalFsConfig {
            watch_queue_capacity: capacity,
            ..config()
        };
        let fs: LocalFs<FakePlatform> =
            LocalFs::with_config(ProviderId::new("local"), platform, config);
        let dir = vpath("w");

        let runtime = runtime();
        runtime.block_on(async {
            let mut handle = fs
                .watch(&dir, WatchOptions::default())
                .await
                .expect("watch must open");
            // Do not read while the burst is delivered: the queue fills.
            for index in 0..burst {
                fake.apply(&FixtureChange::CreateFile {
                    path: format!("w/f{index:02}.txt").into(),
                    bytes: b"x".to_vec(),
                    hidden: false,
                })
                .expect("the fake accepts the change");
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;

            let events = ok_events(drain(&mut handle).await);
            let names: Vec<String> = (0..burst).map(|index| format!("f{index:02}.txt")).collect();

            // Requirement 14.3: the received sequence is a prefix of the full
            // sequence, then exactly one `RescanRequired` when anything was
            // dropped, then events from later flushes. A pipeline that
            // silently drops events without a rescan must fail here.
            let rescans: Vec<usize> = events
                .iter()
                .enumerate()
                .filter(|(_, event)| matches!(event, ChangeEvent::RescanRequired { .. }))
                .map(|(index, _)| index)
                .collect();
            prop_assert!(
                rescans.len() <= 1,
                "at most one rescan, got {:?}: {:?}",
                rescans,
                events
            );
            let rescan_at = rescans.first().copied().unwrap_or(events.len());

            let created: Vec<(usize, String)> = events
                .iter()
                .enumerate()
                .filter_map(|(index, event)| match event {
                    ChangeEvent::Created { entry } => Some((index, entry.display_name.clone())),
                    _ => None,
                })
                .collect();

            let before: Vec<&String> = created
                .iter()
                .filter(|(index, _)| *index < rescan_at)
                .map(|(_, name)| name)
                .collect();
            prop_assert!(
                names.iter().take(before.len()).eq(before.iter().copied()),
                "the events before the rescan are not a prefix of the burst: {before:?}"
            );

            let after: Vec<&String> = created
                .iter()
                .filter(|(index, _)| *index > rescan_at)
                .map(|(_, name)| name)
                .collect();
            let mut last = None;
            for name in &after {
                let position = names
                    .iter()
                    .position(|candidate| candidate == *name)
                    .unwrap_or_else(|| panic!("unexpected name {name}"));
                prop_assert!(
                    position >= before.len(),
                    "{} repeats an event from before the rescan: {after:?}",
                    name
                );
                prop_assert!(
                    last.is_none_or(|previous| position > previous),
                    "the events after the rescan are out of order: {after:?}"
                );
                last = Some(position);
            }

            let mut seen: BTreeSet<String> = BTreeSet::new();
            for (_, name) in &created {
                prop_assert!(seen.insert(name.clone()), "{} was delivered twice", name);
            }
            // Every file produced exactly one `Created`; a short count means
            // events were dropped, and that must come with a rescan.
            if created.len() == burst {
                prop_assert!(
                    rescans.is_empty(),
                    "nothing was dropped, so no rescan: {:?}",
                    events
                );
                prop_assert_eq!(
                    created.iter().map(|(_, name)| name).collect::<Vec<_>>(),
                    names.iter().collect::<Vec<_>>(),
                    "the full burst is delivered in order"
                );
            } else {
                prop_assert_eq!(
                    rescans.len(),
                    1,
                    "events were dropped, so exactly one rescan: {:?}",
                    events
                );
            }
            Ok(())
        }).unwrap_or_else(|err: TestCaseError| panic!("{err}"));
    }
}

// Property 12: Gone is final
// **Validates: Requirements 13.9, 15.1, 15.2, 15.8**
proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    #[test]
    fn a_gone_watch_ends_after_exactly_one_final_rescan(
        kinds in prop_vec(0u8..4, 0..=8),
        with_overflow in any::<bool>(),
        reason_pick in any::<u8>(),
    ) {
        let reason = match reason_pick % 4 {
            0 => GoneReason::Deleted,
            1 => GoneReason::Moved,
            2 => GoneReason::Unmounted,
            _ => GoneReason::Revoked,
        };
        let fake = FakePlatform::builder().dir("w").build();
        let platform = Arc::new(fake.clone());
        let fs: LocalFs<FakePlatform> =
            LocalFs::with_config(ProviderId::new("local"), platform, config());
        let dir = vpath("w");

        let runtime = runtime();
        runtime.block_on(async {
            let mut handle = fs
                .watch(&dir, WatchOptions::default())
                .await
                .expect("watch must open");

            let mut events: Vec<RawWatchEvent> = Vec::new();
            for (index, kind) in kinds.iter().enumerate() {
                let name: std::ffi::OsString = format!("f{index:02}").into();
                events.push(match kind {
                    0 => RawWatchEvent::Created { name },
                    1 => RawWatchEvent::Modified { name },
                    2 => RawWatchEvent::Removed { name },
                    _ => RawWatchEvent::MovedFrom {
                        name,
                        key: engine_fs_local::spi::RenameKey(index as u64 + 1),
                    },
                });
            }
            if with_overflow {
                events.push(RawWatchEvent::Overflow);
            }
            events.push(RawWatchEvent::WatchedGone { reason });
            fake.inject("w", events);

            let received = ok_events(drain(&mut handle).await);
            let rescans: Vec<&ChangeEvent> = received
                .iter()
                .filter(|event| matches!(event, ChangeEvent::RescanRequired { .. }))
                .collect();
            prop_assert_eq!(rescans.len(), 1, "exactly one final rescan: {:?}", received);
            let final_path_matches = matches!(
                rescans[0],
                ChangeEvent::RescanRequired { path } if path == &dir
            );
            prop_assert!(final_path_matches, "the rescan path is the watched directory");
            prop_assert_eq!(
                received.last().map(|event| matches!(event, ChangeEvent::RescanRequired { .. })),
                Some(true),
                "the final rescan must be the last item: {:?}",
                received
            );
            // The stream has ended: the next read is `None` at once.
            prop_assert!(handle.next().await.is_none());
            Ok(())
        }).unwrap_or_else(|err: TestCaseError| panic!("{err}"));
    }
}
