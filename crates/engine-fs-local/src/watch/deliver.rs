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
                        return events;
                    }
                }
            }
            NetChange::Delete { name } => match gone_event(provider, dir, canonical_dir, &name) {
                Ok(event) => event,
                Err(err) => {
                    events.clear();
                    events.push(Err(err));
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
