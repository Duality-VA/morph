//! The trait every filesystem operation flows through.
//!
//! The trait is object-safe so the application can hold `Box<dyn Vfs>` and
//! swap providers without generics leaking into the UI layer. Async methods are
//! boxed by `async-trait` for exactly that reason.

use std::fmt;

use async_trait::async_trait;

use crate::dto::{
    ChangeEvent, DirectoryPage, Entry, FileReadResult, ListOptions, ProviderId, ReadOptions, Root,
    WatchOptions,
};
use crate::error::Result;
use crate::path::VfsPath;

/// A read-only window onto one filesystem namespace.
///
/// Invariants:
///
/// - Implementations never panic on filesystem input; every failure is a
///   [`Result`].
/// - Implementations never block the caller's async executor with synchronous
///   I/O.
/// - `list` returns entries in platform order; ordering is not part of the
///   contract.
/// - Every path reaching an implementation has already been normalised by
///   [`VfsPath`]; implementations still enforce their own scope.
#[async_trait]
pub trait Vfs: Send + Sync {
    /// The identifier this implementation reports for itself.
    fn provider_id(&self) -> &ProviderId;

    /// The places a user can start browsing from.
    async fn roots(&self) -> Result<Vec<Root>>;

    /// One page of a directory listing.
    async fn list(&self, path: &VfsPath, options: ListOptions) -> Result<DirectoryPage>;

    /// Metadata for a single entry.
    async fn stat(&self, path: &VfsPath) -> Result<Entry>;

    /// A bounded read of raw bytes.
    async fn read(&self, path: &VfsPath, options: ReadOptions) -> Result<FileReadResult>;

    /// Opens a change watch. Providers that cannot watch return
    /// [`crate::EngineError::Unsupported`].
    async fn watch(&self, path: &VfsPath, options: WatchOptions) -> Result<WatchHandle>;
}

/// The stream of events behind a [`WatchHandle`].
///
/// Implementations MUST release the operating-system watch when dropped — an
/// inotify watch descriptor on Linux, a `ReadDirectoryChangesW` request on
/// Windows. A leaked watch is not a small leak: the caller's `next()` loop
/// stops receiving events and never learns why.
#[async_trait]
pub trait WatchStream: Send {
    /// The next change.
    ///
    /// `None` means the stream is finished for good. `Some(Err(_))` means this
    /// step failed and the stream may still produce events; callers decide
    /// whether to keep reading.
    async fn next(&mut self) -> Option<Result<ChangeEvent>>;

    /// Stops watching. Calling it twice is harmless.
    ///
    /// This does not block: it may return before the operating-system watch is
    /// released, which happens shortly afterwards on the provider's own thread.
    fn close(&mut self);
}

/// An open watch.
///
/// Dropping the handle stops the underlying watch, so a caller that forgets to
/// close one still cannot leak it.
pub struct WatchHandle {
    stream: Box<dyn WatchStream>,
}

impl WatchHandle {
    /// Wraps a provider's event stream.
    pub fn new(stream: Box<dyn WatchStream>) -> Self {
        Self { stream }
    }

    /// The next change.
    ///
    /// `None` means the stream is finished for good. A provider may return it
    /// in three cases: on every call after `close()`; after the
    /// `RescanRequired` that follows the watched directory being deleted,
    /// moved, or unmounted, or the provider's liveness check failing; and after
    /// the single `Some(Err(_))` that follows a fatal watch failure.
    pub async fn next(&mut self) -> Option<Result<ChangeEvent>> {
        self.stream.next().await
    }

    /// Stops watching.
    pub fn close(&mut self) {
        self.stream.close();
    }
}

impl fmt::Debug for WatchHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WatchHandle")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SilentWatch;

    #[async_trait]
    impl WatchStream for SilentWatch {
        async fn next(&mut self) -> Option<Result<ChangeEvent>> {
            None
        }

        fn close(&mut self) {}
    }

    #[test]
    fn vfs_is_object_safe() {
        // Compiles only while every `Vfs` method stays dyn-compatible.
        fn takes_provider(_: &dyn Vfs) {}
        let callable: fn(&dyn Vfs) = takes_provider;
        let _ = callable;
    }

    #[test]
    fn watch_handle_can_be_closed_without_events() {
        let mut handle = WatchHandle::new(Box::new(SilentWatch));
        handle.close();
        assert_eq!(format!("{handle:?}"), "WatchHandle");
    }

    #[test]
    fn closing_a_watch_twice_is_harmless() {
        let mut handle = WatchHandle::new(Box::new(SilentWatch));
        handle.close();
        handle.close();
    }
}
