//! `WindowsWatch`: an adapter over one `notify` 9.0 `ReadDirectoryChangesWatcher`.
//!
//! The `notify` handler runs on notify's own loop thread, inside a completion
//! routine, so it only pushes a message into a bounded channel without
//! blocking. Everything else — translating an event, remembering a rename's
//! key, reporting loss — happens on the watch thread when the message is read.
//!
//! No `notify` type appears in a public item, and the `unsafe` that
//! `ReadDirectoryChangesW` needs stays inside the dependency.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::time::{Duration, Instant};

use engine_core::IoKind;
use engine_fs_local::spi::{
    GoneReason, PlatformError, PlatformResult, PlatformWatch, RawWatchEvent, RenameKey, WatchWaker,
};
use notify::{
    Config, Event, EventKind, EventKindMask, ReadDirectoryChangesWatcher, RecursiveMode, Watcher,
    event::ModifyKind, event::RenameMode,
};

use crate::error::platform_error;
use crate::path::to_verbatim;

/// How many messages the handler may queue before it starts reporting loss.
///
/// A burst larger than this is reported as one `Overflow`, which makes the
/// consumer re-read the directory instead of silently missing notices.
const CHANNEL_CAPACITY: usize = 4096;

/// `ERROR_INVALID_FUNCTION`, the error a filesystem that cannot notify returns.
const ERROR_INVALID_FUNCTION: i32 = 1;

/// One message from the `notify` handler to the watch thread.
enum Msg {
    /// One event, or the error that ended the backend's stream.
    Event(notify::Result<Event>),
    /// A wake-up requested by [`ChannelWaker::wake`].
    Wake,
}

/// The `notify` configuration one watch uses.
fn watch_config() -> Config {
    Config::default()
        .with_event_kinds(EventKindMask::CORE)
        .with_follow_symlinks(false)
}

/// One live `ReadDirectoryChangesW` watch.
pub(crate) struct WindowsWatch {
    rx: Receiver<Msg>,
    waker: Arc<ChannelWaker>,
    /// Set by the handler when the channel was full; reported once as
    /// `Overflow` per full episode.
    overflowed: Arc<AtomicBool>,
    /// The directory the watch was opened on, in its verbatim (`\\?\`) form.
    ///
    /// `notify` builds every reported path as "the registered path joined with
    /// the entry name", so the verbatim form is both what `ReadDirectoryChangesW`
    /// is given and what each reported path is compared against.
    dir: PathBuf,
    backlog: VecDeque<RawWatchEvent>,
    /// Set once `WatchedGone` has been reported: later calls return nothing.
    gone: bool,
    /// Rename keying state, advanced once per mapped event.
    keys: KeyState,
    /// Dropped last: `notify`'s `Drop` sends `Stop` to its loop thread and does
    /// not join it.
    _watcher: ReadDirectoryChangesWatcher,
}

impl WindowsWatch {
    /// Opens one non-recursive watch on `dir`.
    ///
    /// `dir` is a plain absolute path, as the engine keeps them. It is converted
    /// to the verbatim form for the operating-system call, because `notify`
    /// hands its path straight to `CreateFileW` and adds no extended-length
    /// prefix; a directory beyond `MAX_PATH` cannot be opened otherwise.
    ///
    /// On failure, nothing stays open: the watcher and both channel ends are
    /// dropped before this returns.
    pub(crate) fn open(dir: &Path) -> PlatformResult<Self> {
        let (tx, rx) = sync_channel(CHANNEL_CAPACITY);
        let overflowed = Arc::new(AtomicBool::new(false));
        let waker = Arc::new(ChannelWaker { tx: tx.clone() });

        let handler = {
            let tx = tx.clone();
            let overflowed = Arc::clone(&overflowed);
            move |result: notify::Result<Event>| match tx.try_send(Msg::Event(result)) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => overflowed.store(true, Ordering::SeqCst),
                Err(TrySendError::Disconnected(_)) => {}
            }
        };

        let native = to_verbatim(dir);

        let mut watcher = ReadDirectoryChangesWatcher::new(handler, watch_config())
            .map_err(|err| map_error(&err))?;
        watcher
            .watch(native.as_ref(), RecursiveMode::NonRecursive)
            .map_err(|err| map_error(&err))?;

        Ok(Self {
            rx,
            waker,
            overflowed,
            dir: native.into_owned(),
            backlog: VecDeque::new(),
            gone: false,
            keys: KeyState::default(),
            _watcher: watcher,
        })
    }

    /// Moves the loss flag, when set, to one `Overflow` at the front.
    fn take_overflow(&mut self) {
        if self.overflowed.swap(false, Ordering::SeqCst) {
            self.backlog.push_front(RawWatchEvent::Overflow);
        }
    }

    /// Takes up to `max` events from the backlog, marking the end of the watch
    /// when a `WatchedGone` leaves.
    fn take(&mut self, max: usize) -> Vec<RawWatchEvent> {
        let take = max.min(self.backlog.len());
        let events: Vec<RawWatchEvent> = self.backlog.drain(..take).collect();
        if events
            .iter()
            .any(|event| matches!(event, RawWatchEvent::WatchedGone { .. }))
        {
            self.gone = true;
        }
        events
    }
}

impl PlatformWatch for WindowsWatch {
    fn next_events(
        &mut self,
        max: usize,
        timeout: Option<Duration>,
    ) -> PlatformResult<Vec<RawWatchEvent>> {
        if max == 0 {
            return Ok(Vec::new());
        }
        // The wait is bounded by `timeout` from now. The bound is measured on
        // each pass with `saturating_duration_since` instead of being fixed once
        // as an `Instant`: `Instant + Duration` panics on overflow, and a
        // configured timeout is external input that must not crash the thread.
        let started = Instant::now();

        loop {
            self.take_overflow();
            if !self.backlog.is_empty() {
                return Ok(self.take(max));
            }
            if self.gone {
                return Ok(Vec::new());
            }

            let msg = match timeout {
                None => self.rx.recv().ok(),
                Some(timeout) => {
                    let left = timeout.saturating_sub(started.elapsed());
                    if left.is_zero() {
                        return Ok(Vec::new());
                    }
                    match self.rx.recv_timeout(left) {
                        Ok(msg) => Some(msg),
                        Err(RecvTimeoutError::Timeout) => return Ok(Vec::new()),
                        Err(RecvTimeoutError::Disconnected) => None,
                    }
                }
            };

            match msg {
                // The handler end is gone: report no events and end the watch
                // quietly; the platform watch is being dropped anyway.
                None => return Ok(Vec::new()),
                Some(Msg::Wake) => {
                    self.take_overflow();
                    if !self.backlog.is_empty() {
                        return Ok(self.take(max));
                    }
                    return Ok(Vec::new());
                }
                Some(Msg::Event(result)) => match result {
                    Err(err) => {
                        // V1: on Windows 11 build 26300, deleting the watched
                        // directory (or an ancestor of it) makes the next
                        // `ReadDirectoryChangesW` fail with access denied
                        // instead of reporting a removal. When the directory
                        // is no longer there, that is the end of the watch,
                        // not a recoverable error: report `WatchedGone` so the
                        // stream ends with `RescanRequired` then `None`
                        // (Requirements 15.1 and 20.7).
                        if !self.dir.is_dir() {
                            self.gone = true;
                            return Ok(vec![RawWatchEvent::WatchedGone {
                                reason: GoneReason::Deleted,
                            }]);
                        }
                        // notify reports a malformed notification record as
                        // `InvalidData` and keeps watching: it emits a rescan
                        // right after. That is a loss of records, not a dead
                        // watch, so report `Overflow` (Requirement 13.5).
                        if is_loss(&err) {
                            self.overflowed.store(true, Ordering::SeqCst);
                            continue;
                        }
                        // Any other backend error is fatal for this watch.
                        return Err(map_error(&err));
                    }
                    Ok(event) => {
                        if let Some(raw) = map_event(&event, &self.dir, &mut self.keys) {
                            self.backlog.push_back(raw);
                        }
                        self.take_overflow();
                        if !self.backlog.is_empty() {
                            return Ok(self.take(max));
                        }
                    }
                },
            }
        }
    }

    fn waker(&self) -> Arc<dyn WatchWaker> {
        Arc::clone(&self.waker) as Arc<dyn WatchWaker>
    }
}

/// The channel end behind [`WindowsWatch`]'s waker.
struct ChannelWaker {
    tx: SyncSender<Msg>,
}

impl WatchWaker for ChannelWaker {
    /// Places a wake message without waiting, ignoring a full or disconnected
    /// channel.
    fn wake(&self) {
        let _ = self.tx.try_send(Msg::Wake);
    }
}

/// Rename keying for one watch.
///
/// `ReadDirectoryChangesW` reports the two halves of a rename as adjacent
/// events in one buffer, so one remembered key is enough: `Name(From)` takes a
/// fresh key and remembers it, `Name(To)` consumes it, and any other event
/// forgets it.
#[derive(Debug, Default)]
pub(crate) struct KeyState {
    last_from: Option<RenameKey>,
    counter: u64,
}

impl KeyState {
    fn fresh(&mut self) -> RenameKey {
        self.counter = self.counter.wrapping_add(1);
        RenameKey(self.counter)
    }
}

/// Whether a `notify` error means "some records were lost", which notify
/// follows with a rescan while it keeps watching, rather than "the watch is
/// dead".
pub(crate) fn is_loss(err: &notify::Error) -> bool {
    matches!(
        &err.kind,
        notify::ErrorKind::Io(io) if io.kind() == std::io::ErrorKind::InvalidData
    )
}

/// Maps one `notify` event, applying the rows of the mapping table top to
/// bottom; the first matching row wins.
///
/// Returns `None` for events that carry no news (`Access`, and `Other`
/// without a rescan), which are dropped before the parent check so that they
/// never become `Overflow`.
pub(crate) fn map_event(
    event: &Event,
    watched: &Path,
    keys: &mut KeyState,
) -> Option<RawWatchEvent> {
    // A rescan request — a zero-byte completion or `ERROR_NOTIFY_ENUM_DIR` —
    // is the first row, ahead of every mapping below.
    if event.need_rescan() {
        keys.last_from = None;
        return Some(RawWatchEvent::Overflow);
    }

    match &event.kind {
        // Access-only notices are never reported, but they still forget the
        // remembered rename key (Requirement 20.5).
        EventKind::Access(_) => {
            keys.last_from = None;
            return None;
        }
        EventKind::Other => {
            keys.last_from = None;
            return None;
        }
        _ => {}
    }

    // A removal of the watched directory itself ends the watch, and this check
    // comes before the parent check below.
    if matches!(event.kind, EventKind::Remove(_)) && event.paths.iter().any(|path| path == watched)
    {
        keys.last_from = None;
        return Some(RawWatchEvent::WatchedGone {
            reason: GoneReason::Deleted,
        });
    }

    // Anything else the backend reports for a path outside the watched
    // directory is unexpected: re-read rather than guess.
    let Some(path) = event.paths.first() else {
        keys.last_from = None;
        return Some(RawWatchEvent::Overflow);
    };
    if path.parent() != Some(watched) {
        keys.last_from = None;
        return Some(RawWatchEvent::Overflow);
    }
    // A path with no final component has no name to report.
    let Some(name) = path.file_name().map(OsString::from) else {
        keys.last_from = None;
        return Some(RawWatchEvent::Overflow);
    };

    match &event.kind {
        EventKind::Create(_) => {
            keys.last_from = None;
            Some(RawWatchEvent::Created { name })
        }
        EventKind::Remove(_) => {
            keys.last_from = None;
            Some(RawWatchEvent::Removed { name })
        }
        EventKind::Modify(ModifyKind::Name(RenameMode::From)) => {
            let key = keys.fresh();
            keys.last_from = Some(key);
            Some(RawWatchEvent::MovedFrom { name, key })
        }
        EventKind::Modify(ModifyKind::Name(RenameMode::To)) => {
            let key = keys.last_from.take().unwrap_or_else(|| keys.fresh());
            Some(RawWatchEvent::MovedTo { name, key })
        }
        EventKind::Modify(_) => {
            keys.last_from = None;
            Some(RawWatchEvent::Modified { name })
        }
        // notify 9 does not emit `Any` on Windows, so this arm cannot fire
        // today. Mapping it to `Overflow` keeps the backend conservative if a
        // later version starts emitting it: a re-read is the only safe reading
        // of "something changed, kind unknown", and dropping it would lose the
        // change silently.
        EventKind::Any => {
            keys.last_from = None;
            Some(RawWatchEvent::Overflow)
        }
        // The `Access` and `Other` kinds already returned above.
        _ => None,
    }
}

/// Maps a `notify` error to a [`PlatformError`].
///
/// Raw OS error 1 (`ERROR_INVALID_FUNCTION`) means the filesystem cannot
/// notify, which is an `Unsupported` operation rather than a failure.
pub(crate) fn map_error(err: &notify::Error) -> PlatformError {
    match &err.kind {
        notify::ErrorKind::Io(io) => map_io_error(io),
        // `MaxFilesWatch` is a limit, not a full disk.
        _ => PlatformError::Io {
            kind: IoKind::Other,
            message: err.to_string(),
        },
    }
}

/// Maps one I/O error, with the raw-error-1 special case.
pub(crate) fn map_io_error(err: &std::io::Error) -> PlatformError {
    if err.raw_os_error() == Some(ERROR_INVALID_FUNCTION) {
        return PlatformError::Unsupported {
            operation: "watch.filesystem".to_owned(),
        };
    }
    platform_error(err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, CreateKind, RemoveKind};

    fn dir() -> PathBuf {
        PathBuf::from(r"C:\watched")
    }

    fn event(kind: EventKind, path: &str) -> Event {
        Event::new(kind).add_path(dir().join(path))
    }

    fn key_state() -> KeyState {
        KeyState::default()
    }

    #[test]
    fn a_malformed_record_is_a_loss_not_a_dead_watch() {
        let malformed = notify::Error::io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid directory notification record",
        ));
        assert!(is_loss(&malformed));
        let denied = notify::Error::io(std::io::Error::from_raw_os_error(5));
        assert!(!is_loss(&denied));
    }

    #[test]
    fn an_access_or_other_event_forgets_the_rename_key() {
        let mut keys = key_state();
        assert_eq!(
            map_event(
                &event(EventKind::Create(CreateKind::File), "a.txt"),
                &dir(),
                &mut keys
            ),
            Some(RawWatchEvent::Created {
                name: "a.txt".into()
            })
        );
        assert_eq!(
            map_event(
                &event(
                    EventKind::Modify(notify::event::ModifyKind::Name(
                        notify::event::RenameMode::From
                    )),
                    "a.txt"
                ),
                &dir(),
                &mut keys
            ),
            Some(RawWatchEvent::MovedFrom {
                name: "a.txt".into(),
                key: RenameKey(1)
            })
        );
        assert!(keys.last_from.is_some(), "the key must be remembered");
        assert_eq!(
            map_event(
                &event(EventKind::Access(AccessKind::Any), "a.txt"),
                &dir(),
                &mut keys
            ),
            None
        );
        assert!(
            keys.last_from.is_none(),
            "an access notice must forget the remembered key"
        );
    }

    #[test]
    fn an_unknown_event_kind_is_a_rescan_not_a_silent_drop() {
        let mut keys = key_state();
        assert_eq!(
            map_event(&event(EventKind::Any, "a.txt"), &dir(), &mut keys),
            Some(RawWatchEvent::Overflow)
        );
    }

    #[test]
    fn a_rescan_request_maps_to_overflow_before_anything_else() {
        let mut keys = key_state();
        let rescan = event(EventKind::Other, "x.txt").set_flag(notify::event::Flag::Rescan);
        assert_eq!(
            map_event(&rescan, &dir(), &mut keys),
            Some(RawWatchEvent::Overflow)
        );
    }

    #[test]
    fn a_remove_of_the_watched_directory_is_watched_gone() {
        let mut keys = key_state();
        let mut removed = Event::new(EventKind::Remove(RemoveKind::Any));
        removed.paths.push(dir());
        assert_eq!(
            map_event(&removed, &dir(), &mut keys),
            Some(RawWatchEvent::WatchedGone {
                reason: GoneReason::Deleted
            })
        );
    }

    #[test]
    fn create_and_remove_map_to_created_and_removed() {
        let mut keys = key_state();
        assert_eq!(
            map_event(
                &event(EventKind::Create(CreateKind::File), "a.txt"),
                &dir(),
                &mut keys
            ),
            Some(RawWatchEvent::Created {
                name: "a.txt".into()
            })
        );
        assert_eq!(
            map_event(
                &event(EventKind::Remove(RemoveKind::File), "a.txt"),
                &dir(),
                &mut keys
            ),
            Some(RawWatchEvent::Removed {
                name: "a.txt".into()
            })
        );
    }

    #[test]
    fn a_rename_pair_shares_one_key() {
        let mut keys = key_state();
        let from = map_event(
            &event(
                EventKind::Modify(ModifyKind::Name(RenameMode::From)),
                "a.txt",
            ),
            &dir(),
            &mut keys,
        );
        let to = map_event(
            &event(EventKind::Modify(ModifyKind::Name(RenameMode::To)), "b.txt"),
            &dir(),
            &mut keys,
        );
        let (
            Some(RawWatchEvent::MovedFrom { key: a, .. }),
            Some(RawWatchEvent::MovedTo { key: b, .. }),
        ) = (from, to)
        else {
            panic!("expected a rename pair");
        };
        assert_eq!(a, b);
    }

    #[test]
    fn an_unpaired_destination_gets_a_fresh_key() {
        let mut keys = key_state();
        let to = map_event(
            &event(EventKind::Modify(ModifyKind::Name(RenameMode::To)), "b.txt"),
            &dir(),
            &mut keys,
        );
        let Some(RawWatchEvent::MovedTo { key, .. }) = to else {
            panic!("expected MovedTo");
        };
        assert_ne!(key, RenameKey(0));
    }

    #[test]
    fn other_modifications_are_modified() {
        let mut keys = key_state();
        assert_eq!(
            map_event(
                &event(
                    EventKind::Modify(ModifyKind::Data(notify::event::DataChange::Any)),
                    "a.txt"
                ),
                &dir(),
                &mut keys
            ),
            Some(RawWatchEvent::Modified {
                name: "a.txt".into()
            })
        );
    }

    #[test]
    fn access_events_and_other_events_are_dropped() {
        let mut keys = key_state();
        assert_eq!(
            map_event(
                &event(EventKind::Access(AccessKind::Any), "a.txt"),
                &dir(),
                &mut keys
            ),
            None
        );
        assert_eq!(
            map_event(&event(EventKind::Other, "a.txt"), &dir(), &mut keys),
            None
        );
    }

    #[test]
    fn a_foreign_parent_maps_to_overflow() {
        let mut keys = key_state();
        let mut elsewhere = Event::new(EventKind::Create(CreateKind::File));
        elsewhere.paths.push(PathBuf::from(r"C:\other\a.txt"));
        assert_eq!(
            map_event(&elsewhere, &dir(), &mut keys),
            Some(RawWatchEvent::Overflow)
        );
    }

    #[test]
    fn a_non_to_event_forgets_the_remembered_key() {
        let mut keys = key_state();
        let from = map_event(
            &event(
                EventKind::Modify(ModifyKind::Name(RenameMode::From)),
                "a.txt",
            ),
            &dir(),
            &mut keys,
        );
        assert!(matches!(from, Some(RawWatchEvent::MovedFrom { .. })));
        let _ = map_event(
            &event(EventKind::Create(CreateKind::File), "c.txt"),
            &dir(),
            &mut keys,
        );
        let to = map_event(
            &event(EventKind::Modify(ModifyKind::Name(RenameMode::To)), "b.txt"),
            &dir(),
            &mut keys,
        );
        let Some(RawWatchEvent::MovedTo { key, .. }) = to else {
            panic!("expected MovedTo");
        };
        // A fresh key, different from the one the `MovedFrom` carried.
        assert_ne!(key, RenameKey(1));
    }

    #[test]
    fn the_raw_error_one_maps_to_unsupported_watch_filesystem() {
        let io = std::io::Error::from_raw_os_error(ERROR_INVALID_FUNCTION);
        assert_eq!(
            map_io_error(&io),
            PlatformError::Unsupported {
                operation: "watch.filesystem".to_owned()
            }
        );
        let wrapped = notify::Error::io(io);
        assert_eq!(
            map_error(&wrapped),
            PlatformError::Unsupported {
                operation: "watch.filesystem".to_owned()
            }
        );
    }

    #[test]
    fn access_denied_maps_to_permission_denied() {
        let io = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert_eq!(map_io_error(&io), PlatformError::PermissionDenied);
        assert_eq!(
            map_error(&notify::Error::io(io)),
            PlatformError::PermissionDenied
        );
    }

    /// V5/V6 probe: logs the raw `notify` events for a same-folder rename and a
    /// rename over an existing file. Asserts nothing; the VM log records the
    /// answer.
    #[test]
    fn exploratory_raw_notify_events_for_renames() {
        let dir = std::env::temp_dir().join(format!("morph-raw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch dir");

        let (tx, rx) = std::sync::mpsc::channel::<notify::Result<Event>>();
        let mut watcher = ReadDirectoryChangesWatcher::new(
            move |result| {
                let _ = tx.send(result);
            },
            watch_config(),
        )
        .expect("watcher");
        watcher
            .watch(&dir, RecursiveMode::NonRecursive)
            .expect("watch");

        std::fs::write(dir.join("a.txt"), b"x").expect("write a");
        std::fs::write(dir.join("b.txt"), b"y").expect("write b");
        std::fs::rename(dir.join("a.txt"), dir.join("c.txt")).expect("rename within");
        std::fs::rename(dir.join("b.txt"), dir.join("c.txt")).expect("rename over");
        std::thread::sleep(Duration::from_millis(400));

        while let Ok(result) = rx.try_recv() {
            match result {
                Ok(event) => eprintln!("RAW EVENT: kind={:?} paths={:?}", event.kind, event.paths),
                Err(err) => eprintln!("RAW ERROR: {err:?}"),
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_non_io_notify_error_is_io_other() {
        let err = notify::Error::generic("something odd");
        match map_error(&err) {
            PlatformError::Io { kind, .. } => assert_eq!(kind, IoKind::Other),
            other => panic!("expected Io, got {other:?}"),
        }
    }
}
