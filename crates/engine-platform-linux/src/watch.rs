//! `LinuxWatch`: one inotify instance, one eventfd, polled together.
//!
//! Every watch owns its own inotify descriptor, so [`LinuxPlatform`] stays a
//! stateless unit struct and two watches on one directory never share a watch
//! descriptor. The raw kernel record is translated to
//! [`RawWatchEvent`](engine_fs_local::spi::RawWatchEvent) here and nowhere
//! else: no merging, no timing, no identity.
//!
//! [`LinuxPlatform`]: crate::LinuxPlatform

use std::collections::VecDeque;
use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use engine_core::IoKind;
use engine_fs_local::spi::{
    GoneReason, PlatformError, PlatformResult, PlatformWatch, RawWatchEvent, RenameKey, WatchWaker,
};
use rustix::event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll};
use rustix::fd::OwnedFd;
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use rustix::io::{Errno, read, write};

/// Size of the buffer one `read` may fill.
///
/// The kernel fills it with as many whole records as fit; a bigger buffer just
/// means fewer reads for a burst.
const READ_BUFFER: usize = 64 * 1024;

/// Upper bound for one `poll` wait, so a huge configured delay cannot exceed
/// the `poll` timeout range.
const MAX_POLL_WAIT: Duration = Duration::from_secs(3600);

/// The inotify mask this crate registers.
///
/// Deliberately absent: `IN_ACCESS`, `IN_OPEN` and `IN_CLOSE_NOWRITE`, so a
/// consumer that reads a file in response to an event cannot trigger another
/// event from its own read. The kernel always adds `IN_Q_OVERFLOW`,
/// `IN_IGNORED` and `IN_UNMOUNT`.
pub(crate) fn watch_mask() -> WatchFlags {
    WatchFlags::CREATE
        | WatchFlags::DELETE
        | WatchFlags::MODIFY
        | WatchFlags::ATTRIB
        | WatchFlags::CLOSE_WRITE
        | WatchFlags::MOVED_FROM
        | WatchFlags::MOVED_TO
        | WatchFlags::DELETE_SELF
        | WatchFlags::MOVE_SELF
        | WatchFlags::ONLYDIR
        | WatchFlags::DONT_FOLLOW
        | WatchFlags::EXCL_UNLINK
}

/// `ENOSPC`
const ENOSPC: i32 = 28;
/// `EMFILE`
const EMFILE: i32 = 24;
/// `ENFILE`
const ENFILE: i32 = 23;
/// `EACCES`
const EACCES: i32 = 13;

/// The message for a full inotify watch limit.
pub(crate) const WATCH_LIMIT_MESSAGE: &str =
    "inotify watch limit reached (fs.inotify.max_user_watches)";

/// The message for a full inotify instance limit or open-file limit.
pub(crate) const INSTANCE_LIMIT_MESSAGE: &str =
    "inotify instance limit (fs.inotify.max_user_instances) or open-file limit reached";

/// Maps one raw errno to a [`PlatformError`], with no panic for any value.
///
/// `ENOSPC`, `EMFILE` and `ENFILE` are mapped explicitly, before the generic
/// mapping, because `std` classifies `ENOSPC` as `StorageFull` and the caller
/// would be told the disk is full. Every value that is not one of the three
/// special cases falls through to [`PlatformError::from_io`], which is total.
pub(crate) fn map_errno_raw(raw: i32) -> PlatformError {
    match raw {
        ENOSPC => PlatformError::Io {
            kind: IoKind::Other,
            message: WATCH_LIMIT_MESSAGE.to_owned(),
        },
        EMFILE | ENFILE => PlatformError::Io {
            kind: IoKind::Other,
            message: INSTANCE_LIMIT_MESSAGE.to_owned(),
        },
        EACCES => PlatformError::PermissionDenied,
        other => PlatformError::from_io(&std::io::Error::from_raw_os_error(other)),
    }
}

/// The error mapping of `inotify_init1`.
///
/// A separate function so the property test can check both mappings.
pub(crate) fn init_error(raw: i32) -> PlatformError {
    map_errno_raw(raw)
}

/// The error mapping of `inotify_add_watch`.
pub(crate) fn add_watch_error(raw: i32) -> PlatformError {
    map_errno_raw(raw)
}

/// One live inotify watch.
pub(crate) struct LinuxWatch {
    /// The inotify instance. Closing it removes the watch.
    inotify: OwnedFd,
    /// The eventfd `wake()` writes to. The watch owns the descriptor; the
    /// wakers hold a `Weak` to it, so it closes with the watch rather than with
    /// the last `WatchWaker` clone (Requirement 2.22).
    wake_fd: Arc<OwnedFd>,
    /// The waker handed to the stream; holds only a `Weak` of `wake_fd`.
    waker: Arc<EventFdWaker>,
    /// Read buffer for the kernel's records.
    buffer: Box<[std::mem::MaybeUninit<u8>]>,
    /// Raw events read but not yet returned.
    backlog: VecDeque<RawWatchEvent>,
    /// Set once `WatchedGone` has been reported or queued: later calls return
    /// an empty vector.
    gone: bool,
}

impl LinuxWatch {
    /// Opens one watch on `dir`.
    ///
    /// Both descriptors are close-on-exec and non-blocking, and both belong to
    /// the returned watch alone. Any failure closes whatever was opened.
    pub(crate) fn open(dir: &Path) -> PlatformResult<Self> {
        let inotify = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)
            .map_err(|errno| init_error(errno.raw_os_error()))?;
        let wake_fd = eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)
            .map_err(|errno| init_error(errno.raw_os_error()))?;
        inotify::add_watch(&inotify, dir, watch_mask())
            .map_err(|errno| add_watch_error(errno.raw_os_error()))?;

        let mut buffer = vec![std::mem::MaybeUninit::<u8>::uninit(); READ_BUFFER];
        buffer.truncate(READ_BUFFER);
        let wake_fd = Arc::new(wake_fd);
        Ok(Self {
            inotify,
            waker: Arc::new(EventFdWaker {
                fd: Arc::downgrade(&wake_fd),
            }),
            wake_fd,
            buffer: buffer.into_boxed_slice(),
            backlog: VecDeque::new(),
            gone: false,
        })
    }

    /// Reads every pending inotify record into the backlog.
    ///
    /// `EAGAIN` and `EINTR` mean "no more events now", never an error.
    fn drain(&mut self) -> PlatformResult<()> {
        let mut translated: Vec<RawWatchEvent> = Vec::new();
        let mut saw_gone = false;
        {
            let mut reader = inotify::Reader::new(&self.inotify, &mut self.buffer);
            loop {
                // Requirement 2.19: `WatchedGone` is the last event of the
                // batch. `IN_MOVE_SELF` keeps the watch active, so named
                // records for the moved directory can follow in this read.
                if self.gone || saw_gone {
                    break;
                }
                match reader.next() {
                    Ok(event) => {
                        if let Some(raw) = translate(&event, false) {
                            if matches!(raw, RawWatchEvent::WatchedGone { .. }) {
                                saw_gone = true;
                            }
                            translated.push(raw);
                        }
                    }
                    Err(Errno::AGAIN) | Err(Errno::INTR) => break,
                    Err(errno) => return Err(map_errno_raw(errno.raw_os_error())),
                }
            }
        }
        if saw_gone {
            self.gone = true;
        }
        self.backlog.extend(translated);
        Ok(())
    }

    /// Takes up to `max` events from the backlog.
    fn take(&mut self, max: usize) -> Vec<RawWatchEvent> {
        let take = max.min(self.backlog.len());
        self.backlog.drain(..take).collect()
    }

    /// Resets the eventfd counter after it became readable.
    fn reset_wake(&self) {
        let mut counter = [0u8; 8];
        // `EAGAIN` and `EINTR` are harmless: the next wake starts a new count.
        let _ = read(&self.wake_fd, &mut counter);
    }
}

/// Translates one kernel record to a [`RawWatchEvent`].
///
/// `gone_already` is true once a `WatchedGone` has been reported or is queued
/// in this batch, so a following `IN_IGNORED` does not report a second cause.
/// The fatal error `poll` reported for one descriptor, if any.
///
/// `POLLERR`, `POLLHUP` and `POLLNVAL` mean the descriptor is broken, not that
/// it has data. `poll` returns them in `revents` with a positive count and
/// without setting `IN`, so a loop that waits for `IN` would spin on the same
/// dead descriptor forever instead of reporting the failure.
///
/// `Ok(0)` from `poll` is a timeout, never this.
pub(crate) fn poll_failure(revents: PollFlags) -> Option<PlatformError> {
    if revents.intersects(PollFlags::ERR | PollFlags::HUP | PollFlags::NVAL) {
        return Some(PlatformError::Io {
            kind: IoKind::Other,
            message: format!("watch: poll reported {revents:?} on a watch descriptor"),
        });
    }
    None
}

fn translate(event: &inotify::Event<'_>, gone_already: bool) -> Option<RawWatchEvent> {
    let flags = event.events();

    if flags.contains(ReadFlags::QUEUE_OVERFLOW) {
        return Some(RawWatchEvent::Overflow);
    }

    if let Some(name) = event.file_name() {
        let name = OsString::from(std::ffi::OsStr::from_bytes(name.to_bytes()));
        let key = RenameKey(u64::from(event.cookie()));
        return if flags.contains(ReadFlags::MOVED_FROM) {
            Some(RawWatchEvent::MovedFrom { name, key })
        } else if flags.contains(ReadFlags::MOVED_TO) {
            Some(RawWatchEvent::MovedTo { name, key })
        } else if flags.contains(ReadFlags::CREATE) {
            Some(RawWatchEvent::Created { name })
        } else if flags.contains(ReadFlags::DELETE) {
            Some(RawWatchEvent::Removed { name })
        } else if flags.contains(ReadFlags::MODIFY)
            || flags.contains(ReadFlags::ATTRIB)
            || flags.contains(ReadFlags::CLOSE_WRITE)
        {
            Some(RawWatchEvent::Modified { name })
        } else {
            // A named record this mask does not ask for, such as `IN_OPEN`.
            None
        };
    }

    // A record without a name is about the watched directory itself.
    if flags.contains(ReadFlags::DELETE_SELF) {
        Some(RawWatchEvent::WatchedGone {
            reason: GoneReason::Deleted,
        })
    } else if flags.contains(ReadFlags::MOVE_SELF) {
        Some(RawWatchEvent::WatchedGone {
            reason: GoneReason::Moved,
        })
    } else if flags.contains(ReadFlags::UNMOUNT) {
        Some(RawWatchEvent::WatchedGone {
            reason: GoneReason::Unmounted,
        })
    } else if flags.contains(ReadFlags::IGNORED) && !gone_already {
        Some(RawWatchEvent::WatchedGone {
            reason: GoneReason::Revoked,
        })
    } else {
        // For example `IN_ATTRIB` on the directory itself.
        None
    }
}

impl PlatformWatch for LinuxWatch {
    fn next_events(
        &mut self,
        max: usize,
        timeout: Option<Duration>,
    ) -> PlatformResult<Vec<RawWatchEvent>> {
        if max == 0 {
            return Ok(Vec::new());
        }
        // Measured from now on each pass rather than stored as one fixed
        // `Instant`: `Instant + Duration` panics on overflow, and a configured
        // timeout is external input that must not crash the watch thread.
        let started = Instant::now();

        loop {
            if !self.backlog.is_empty() {
                return Ok(self.take(max));
            }
            if self.gone {
                return Ok(Vec::new());
            }

            let timespec = match timeout {
                None => None,
                Some(timeout) => {
                    // A zero remaining time still polls once, so records that
                    // are already pending are read now (Requirement 2.11).
                    let left = timeout.saturating_sub(started.elapsed());
                    Some(timespec(left.min(MAX_POLL_WAIT)))
                }
            };

            let mut fds = [
                PollFd::new(&self.inotify, PollFlags::IN),
                PollFd::new(self.wake_fd.as_ref(), PollFlags::IN),
            ];
            match poll(&mut fds, timespec.as_ref()) {
                Ok(0) => return Ok(Vec::new()),
                Ok(_) => {}
                // A signal interrupts the wait; treat it as "no event yet".
                Err(Errno::INTR) => return Ok(Vec::new()),
                Err(errno) => return Err(map_errno_raw(errno.raw_os_error())),
            }

            // `poll` reports a broken descriptor in `revents` and returns a
            // positive count, not an error, so these flags arrive on the normal
            // path. None of them sets `IN`, so ignoring them would spin: the
            // next pass would poll the same dead descriptor and return at once.
            // The descriptors are private and normally healthy, which is why
            // this is a hardening floor rather than a live failure mode.
            for fd in &fds {
                if let Some(err) = poll_failure(fd.revents()) {
                    return Err(err);
                }
            }

            let woken = fds[1].revents().contains(PollFlags::IN);
            let readable = fds[0].revents().contains(PollFlags::IN);

            if woken {
                self.reset_wake();
            }
            if readable {
                self.drain()?;
            }

            // A wake-up returns an empty vector unless an event is pending, and
            // a pending event is returned without waiting.
            if !self.backlog.is_empty() {
                return Ok(self.take(max));
            }
            if self.gone {
                return Ok(Vec::new());
            }
            if woken {
                return Ok(Vec::new());
            }
        }
    }

    fn waker(&self) -> Arc<dyn WatchWaker> {
        Arc::clone(&self.waker) as Arc<dyn WatchWaker>
    }
}

/// The eventfd behind [`LinuxWatch`]'s waker.
///
/// Holds a `Weak` so a `WatchWaker` clone kept by a consumer cannot keep the
/// descriptor open after the watch is gone.
pub(crate) struct EventFdWaker {
    fd: std::sync::Weak<OwnedFd>,
}

impl WatchWaker for EventFdWaker {
    /// Adds one to the eventfd counter, ignoring every error.
    ///
    /// `EAGAIN` means the counter is about to wrap, which wakes the poll
    /// anyway; a watch that has already been dropped is a no-op.
    fn wake(&self) {
        let Some(fd) = self.fd.upgrade() else {
            return;
        };
        let _ = write(&fd, &1u64.to_ne_bytes());
    }
}

/// A `Timespec` for a duration, using whole seconds and nanoseconds.
fn timespec(duration: Duration) -> Timespec {
    Timespec {
        tv_sec: i64::try_from(duration.as_secs()).unwrap_or(i64::MAX),
        tv_nsec: i64::from(duration.subsec_nanos()),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn a_broken_poll_descriptor_is_fatal_rather_than_a_spin() {
        for flag in [PollFlags::ERR, PollFlags::HUP, PollFlags::NVAL] {
            assert!(
                poll_failure(flag).is_some(),
                "{flag:?} must end the watch instead of looping"
            );
        }
        // The flags arrive together with readiness in practice, so a set `ERR`
        // must still be fatal when `IN` is present too.
        assert!(poll_failure(PollFlags::IN).is_none());
        assert!(poll_failure(PollFlags::IN | PollFlags::ERR).is_some());
        assert!(poll_failure(PollFlags::empty()).is_none());
    }

    #[test]
    fn the_mask_excludes_access_only_notices() {
        let mask = watch_mask();
        for excluded in [
            WatchFlags::ACCESS,
            WatchFlags::OPEN,
            WatchFlags::CLOSE_NOWRITE,
        ] {
            assert!(
                !mask.contains(excluded),
                "{excluded:?} must not be registered"
            );
        }
    }

    #[test]
    fn the_mask_contains_every_required_bit() {
        let mask = watch_mask();
        for required in [
            WatchFlags::CREATE,
            WatchFlags::DELETE,
            WatchFlags::MODIFY,
            WatchFlags::ATTRIB,
            WatchFlags::CLOSE_WRITE,
            WatchFlags::MOVED_FROM,
            WatchFlags::MOVED_TO,
            WatchFlags::DELETE_SELF,
            WatchFlags::MOVE_SELF,
            WatchFlags::ONLYDIR,
            WatchFlags::DONT_FOLLOW,
            WatchFlags::EXCL_UNLINK,
        ] {
            assert!(mask.contains(required), "{required:?} is missing");
        }
    }

    #[test]
    fn the_limit_errnos_are_never_disk_full() {
        for (raw, message) in [
            (ENOSPC, WATCH_LIMIT_MESSAGE),
            (EMFILE, INSTANCE_LIMIT_MESSAGE),
            (ENFILE, INSTANCE_LIMIT_MESSAGE),
        ] {
            for error in [init_error(raw), add_watch_error(raw)] {
                assert_eq!(
                    error,
                    PlatformError::Io {
                        kind: IoKind::Other,
                        message: message.to_owned(),
                    },
                    "errno {raw}"
                );
            }
        }
    }

    #[test]
    fn access_denied_is_permission_denied_from_both_mappings() {
        for error in [init_error(EACCES), add_watch_error(EACCES)] {
            assert_eq!(error, PlatformError::PermissionDenied);
        }
    }

    #[test]
    fn a_timespec_splits_seconds_and_nanoseconds() {
        let got = timespec(Duration::new(3, 500));
        assert_eq!((got.tv_sec, got.tv_nsec), (3, 500));
    }

    // Property 11: Watch error mapping totality
    // **Validates: Requirements 19.9, 19.10, 19.11, 19.16, 25.4, 25.7**
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn every_errno_maps_without_panicking(raw in any::<i32>()) {
            let init = init_error(raw);
            let add = add_watch_error(raw);
            // The three limit errnos must be `Io { Other }`, never `DiskFull`.
            if raw == ENOSPC || raw == EMFILE || raw == ENFILE {
                for error in [&init, &add] {
                    let is_other = matches!(
                        error,
                        PlatformError::Io {
                            kind: IoKind::Other,
                            ..
                        }
                    );
                    prop_assert!(is_other, "errno {raw} mapped to {error:?}");
                }
            }
        }
    }
}
