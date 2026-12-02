//! Turning merged net changes into `ChangeEvent`s, with one `lstat` per name.
//!
//! The metadata is read at delivery, after merging, so a burst of fifty
//! notices for one file costs one `lstat`, and the delivered `Entry` reflects
//! the file's latest state. Identity and paths come from the same helper `list`
//! uses, so an event can be applied to a listing without translation.

use std::ffi::OsStr;
use std::path::Path;

use engine_core::{ChangeEvent, EngineError, EntryId, ProviderId, Result, VfsPath};

use crate::error::to_engine;
use crate::identity::entry_id;
use crate::provider::{EntryError, entry_for_name};
use crate::spi::{PlatformError, PlatformFs};
use crate::watch::coalesce::{NetChange, UpsertLabel};
use crate::watch::join_name;

/// Builds the events for one flush.
///
/// - An upsert costs one `lstat`; `NotFound` becomes `Removed`, because the
///   entry vanished before it could be described.
/// - A rename costs one `lstat` on its destination; `NotFound` becomes
///   `Removed` of the source.
/// - A delete costs no platform call.
/// - Any other `lstat` failure turns the whole flush into one
///   `RescanRequired`, and drops every other event of that flush.
/// - A name that cannot be joined or identified (a platform breach) becomes
///   one `Err(Internal)` for that flush.
pub(crate) fn materialize<P: PlatformFs + ?Sized>(
    platform: &P,
    provider: &ProviderId,
    dir: &VfsPath,
    canonical_dir: &Path,
    changes: Vec<NetChange>,
) -> Vec<Result<ChangeEvent>> {
    let mut events: Vec<Result<ChangeEvent>> = Vec::with_capacity(changes.len());
    for change in changes {
        let event = match change {
            NetChange::Rescan => {
                events.clear();
                events.push(Ok(rescan(dir)));
                return events;
            }
            NetChange::Upsert { name, label } => {
                match entry_for_name(platform, provider, dir, canonical_dir, &name, None) {
                    Ok(entry) => match label {
                        UpsertLabel::Created => ChangeEvent::Created { entry },
                        UpsertLabel::Modified => ChangeEvent::Modified { entry },
                    },
                    // The entry vanished between the notice and the delivery
                    // `lstat`. Reporting it as removed is idempotent for a
                    // consumer: deleting an id it never had does nothing.
                    Err(EntryError::Platform(PlatformError::NotFound)) => {
                        match gone_event(provider, dir, canonical_dir, &name) {
                            Ok(event) => event,
                            Err(err) => {
                                events.clear();
                                events.push(Err(err));
                                // The rest of the flush was dropped; a rescan heals the
                                // consumer's map instead of leaving it stale.
                                events.push(Ok(rescan(dir)));
                                return events;
                            }
                        }
                    }
                    Err(EntryError::Platform(_)) => {
                        events.clear();
                        events.push(Ok(rescan(dir)));
                        return events;
                    }
                    Err(EntryError::Invalid(err)) => {
                        events.clear();
                        events.push(Err(err));
                        // The rest of the flush was dropped; a rescan heals the
                        // consumer's map instead of leaving it stale.
                        events.push(Ok(rescan(dir)));
                        return events;
                    }
                }
            }
            NetChange::Delete { name } => match gone_event(provider, dir, canonical_dir, &name) {
                Ok(event) => event,
                Err(err) => {
                    events.clear();
                    events.push(Err(err));
                    // The rest of the flush was dropped; a rescan heals the
                    // consumer's map instead of leaving it stale.
                    events.push(Ok(rescan(dir)));
                    return events;
                }
            },
            NetChange::Rename { from, to } => {
                match entry_for_name(platform, provider, dir, canonical_dir, &to, None) {
                    Ok(new_entry) => match old_identity(provider, dir, canonical_dir, &from) {
                        Ok((old_id, old_path)) => ChangeEvent::Renamed {
                            old_id,
                            old_path,
                            new_entry,
                        },
                        Err(err) => {
                            events.clear();
                            events.push(Err(err));
                            // The rest of the flush was dropped; a rescan heals the
                            // consumer's map instead of leaving it stale.
                            events.push(Ok(rescan(dir)));
                            return events;
                        }
                    },
                    // The destination vanished; the source is simply gone.
                    Err(EntryError::Platform(PlatformError::NotFound)) => {
                        match gone_event(provider, dir, canonical_dir, &from) {
                            Ok(event) => event,
                            Err(err) => {
                                events.clear();
                                events.push(Err(err));
                                // The rest of the flush was dropped; a rescan heals the
                                // consumer's map instead of leaving it stale.
                                events.push(Ok(rescan(dir)));
                                return events;
                            }
                        }
                    }
                    Err(EntryError::Platform(_)) => {
                        events.clear();
                        events.push(Ok(rescan(dir)));
                        return events;
                    }
                    Err(EntryError::Invalid(err)) => {
                        events.clear();
                        events.push(Err(err));
                        // The rest of the flush was dropped; a rescan heals the
                        // consumer's map instead of leaving it stale.
                        events.push(Ok(rescan(dir)));
                        return events;
                    }
                }
            }
        };
        events.push(Ok(event));
    }
    events
}

/// `RescanRequired` for the watched directory, in the caller's spelling.
fn rescan(dir: &VfsPath) -> ChangeEvent {
    ChangeEvent::RescanRequired { path: dir.clone() }
}

/// The path and id of `name`, without touching the platform.
fn old_identity(
    provider: &ProviderId,
    dir: &VfsPath,
    canonical_dir: &Path,
    name: &OsStr,
) -> Result<(EntryId, VfsPath)> {
    let path = join_name(dir, name)?;
    let id = entry_id(provider, canonical_dir, name)?;
    Ok((id, path))
}

/// A `Removed` event for `name`, with no platform call.
fn gone_event(
    provider: &ProviderId,
    dir: &VfsPath,
    canonical_dir: &Path,
    name: &OsStr,
) -> Result<ChangeEvent> {
    let (id, path) = old_identity(provider, dir, canonical_dir, name)?;
    Ok(ChangeEvent::Removed { id, path })
}

/// Sends every event, stopping at the first full slot.
///
/// Returns `false` when an item could not be placed, either because the queue
/// is full or because the consumer closed it. The caller then drops the rest of
/// the flush and schedules one `RescanRequired`. Never waits.
pub(crate) fn send_all(
    tx: &tokio::sync::mpsc::Sender<Result<ChangeEvent>>,
    events: Vec<Result<ChangeEvent>>,
) -> bool {
    for event in events {
        if tx.try_send(event).is_err() {
            return false;
        }
    }
    true
}

/// Tries to place one `RescanRequired` without waiting.
pub(crate) fn try_send_rescan(
    tx: &tokio::sync::mpsc::Sender<Result<ChangeEvent>>,
    dir: &VfsPath,
) -> bool {
    tx.try_send(Ok(rescan(dir))).is_ok()
}

/// Maps a platform error found while running a watch.
pub(crate) fn engine_error(err: PlatformError, dir: &VfsPath) -> EngineError {
    to_engine(err, "watch", dir)
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use engine_core::EntryKind;

    use super::*;
    use crate::spi::{DirCursor, PlatformMeta, PlatformRead, PlatformResult, PlatformRoot};
    use crate::testing::FakePlatform;

    /// `lstat` results in order, one per call; everything else is unused by
    /// delivery and panics if reached.
    struct Scripted {
        results: Mutex<VecDeque<PlatformResult<PlatformMeta>>>,
        calls: AtomicUsize,
    }

    impl Scripted {
        fn new(results: Vec<PlatformResult<PlatformMeta>>) -> Self {
            Self {
                results: Mutex::new(results.into()),
                calls: AtomicUsize::new(0),
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl PlatformFs for Scripted {
        fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
            unreachable!("roots is not part of delivery")
        }

        fn open_dir(&self, _path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
            unreachable!("open_dir is not part of delivery")
        }

        fn lstat(&self, _path: &Path) -> PlatformResult<PlatformMeta> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.results
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .pop_front()
                .unwrap_or(Err(PlatformError::NotFound))
        }

        fn read_at(&self, _path: &Path, _offset: u64, _max: u64) -> PlatformResult<PlatformRead> {
            unreachable!("read_at is not part of delivery")
        }

        fn canonicalize(&self, _path: &Path) -> PlatformResult<PathBuf> {
            unreachable!("canonicalize is not part of delivery")
        }
    }

    fn meta() -> PlatformMeta {
        PlatformMeta {
            kind: EntryKind::File,
            size: Some(1),
            modified: None,
            created: None,
            accessed: None,
            readonly: false,
            hidden: false,
            link_target: None,
            details: Default::default(),
            on_disk_name: None,
        }
    }

    fn provider() -> ProviderId {
        ProviderId::new("local")
    }

    fn watched() -> (VfsPath, PathBuf) {
        let native = FakePlatform::path("watched");
        let path = VfsPath::new(provider(), &native).expect("fixture path");
        (path, native)
    }

    fn name(text: &str) -> std::ffi::OsString {
        text.into()
    }

    fn run(platform: &Scripted, changes: Vec<NetChange>) -> Vec<Result<ChangeEvent>> {
        let (dir, canonical) = watched();
        materialize(platform, &provider(), &dir, &canonical, changes)
    }

    #[test]
    fn an_upsert_that_vanished_becomes_one_removed() {
        let platform = Scripted::new(vec![Err(PlatformError::NotFound)]);
        let events = run(
            &platform,
            vec![NetChange::Upsert {
                name: name("gone.txt"),
                label: UpsertLabel::Created,
            }],
        );
        let (dir, canonical) = watched();
        assert_eq!(platform.calls(), 1);
        assert_eq!(events.len(), 1, "{events:?}");
        let Ok(ChangeEvent::Removed { id, path }) = &events[0] else {
            panic!("expected Removed, got {:?}", events[0]);
        };
        assert_eq!(path, &dir.join("gone.txt").expect("join"));
        assert_eq!(
            id,
            &entry_id(&provider(), &canonical, &name("gone.txt")).expect("id")
        );
    }

    #[test]
    fn a_rename_whose_destination_vanished_removes_the_source() {
        let platform = Scripted::new(vec![Err(PlatformError::NotFound)]);
        let events = run(
            &platform,
            vec![NetChange::Rename {
                from: name("source.txt"),
                to: name("target.txt"),
            }],
        );
        let (dir, canonical) = watched();
        assert_eq!(platform.calls(), 1, "only the destination is read");
        assert_eq!(events.len(), 1, "{events:?}");
        let Ok(ChangeEvent::Removed { id, path }) = &events[0] else {
            panic!("expected Removed of the source, got {:?}", events[0]);
        };
        assert_eq!(path, &dir.join("source.txt").expect("join"));
        assert_eq!(
            id,
            &entry_id(&provider(), &canonical, &name("source.txt")).expect("id")
        );
    }

    #[test]
    fn a_delete_makes_no_platform_call() {
        let platform = Scripted::new(Vec::new());
        let events = run(
            &platform,
            vec![NetChange::Delete {
                name: name("gone.txt"),
            }],
        );
        assert_eq!(platform.calls(), 0);
        assert_eq!(events.len(), 1, "{events:?}");
        assert!(matches!(events[0], Ok(ChangeEvent::Removed { .. })));
    }

    #[test]
    fn a_delivered_entry_matches_the_lists_rule() {
        let platform = Scripted::new(vec![Ok(meta())]);
        let events = run(
            &platform,
            vec![NetChange::Upsert {
                name: name("kept.txt"),
                label: UpsertLabel::Modified,
            }],
        );
        let (dir, canonical) = watched();
        assert_eq!(platform.calls(), 1);
        let Ok(ChangeEvent::Modified { entry }) = &events[0] else {
            panic!("expected Modified, got {:?}", events[0]);
        };
        assert_eq!(entry.path, dir.join("kept.txt").expect("join"));
        assert_eq!(
            entry.id,
            entry_id(&provider(), &canonical, &name("kept.txt")).expect("id")
        );
        assert_eq!(entry.display_name, "kept.txt");
    }

    #[test]
    fn an_unidentifiable_name_keeps_the_error_and_adds_a_rescan() {
        // A platform that returns a relative canonical directory breaks the
        // identity contract; the consumer's map must still be healed.
        let platform = Scripted::new(vec![Ok(meta())]);
        let (dir, _) = watched();
        let events = materialize(
            &platform,
            &provider(),
            &dir,
            Path::new("relative"),
            vec![NetChange::Upsert {
                name: name("kept.txt"),
                label: UpsertLabel::Created,
            }],
        );
        assert_eq!(events.len(), 2, "{events:?}");
        assert!(matches!(events[0], Err(EngineError::Internal { .. })));
        assert_eq!(events[1], Ok(ChangeEvent::RescanRequired { path: dir }));
    }

    #[test]
    fn a_rescan_change_is_one_rescan_event() {
        let platform = Scripted::new(Vec::new());
        let events = run(&platform, vec![NetChange::Rescan]);
        let (dir, _) = watched();
        assert_eq!(platform.calls(), 0);
        assert_eq!(events, [Ok(ChangeEvent::RescanRequired { path: dir })]);
    }
}
