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
use crate::operation::{OperationEvent, OperationRequest};
use crate::path::VfsPath;

/// How [`Vfs::write_file`] treats an existing entry at the target name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteMode {
    /// Create a file that must not already exist.
    ///
    /// An existing entry of any kind, including a folder or a link, is
    /// refused with [`crate::EngineError::AlreadyExists`] and is never
    /// changed.
    CreateNew,
    /// Replace an existing regular file.
    ///
    /// A missing target is refused with [`crate::EngineError::NotFound`], and
    /// a folder or link target is refused with
    /// [`crate::EngineError::IsDirectory`] or
    /// [`crate::EngineError::Unsupported`] respectively. A successful
    /// replacement shows either the old bytes or the new bytes, never a
    /// partially written file.
    Replace,
}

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

    /// Creates the folder `name` inside `parent` and returns its entry.
    ///
    /// Called only by the application shell; plugins have no write access.
    /// A name that breaks the platform's filename rules is refused with
    /// [`crate::EngineError::InvalidName`] before any filesystem call, and an
    /// existing entry of any kind with [`crate::EngineError::AlreadyExists`].
    /// The name is never trimmed or normalised and no other name is chosen.
    /// A provider that cannot create folders returns
    /// [`crate::EngineError::Unsupported`].
    async fn create_dir(&self, parent: &VfsPath, name: &str) -> Result<Entry> {
        let _ = (parent, name);
        Err(crate::EngineError::unsupported("create_dir"))
    }

    /// Renames the entry at `path` within its folder, never replacing another.
    ///
    /// Called only by the application shell; plugins have no write access.
    /// Renaming to the entry's current name exactly is a no-op that creates
    /// nothing. An existing target is refused with
    /// [`crate::EngineError::AlreadyExists`]. A provider that cannot rename
    /// returns [`crate::EngineError::Unsupported`].
    async fn rename(&self, path: &VfsPath, new_name: &str) -> Result<Entry> {
        let _ = (path, new_name);
        Err(crate::EngineError::unsupported("rename"))
    }

    /// Writes `bytes` to the file `name` inside `parent` and returns its entry.
    ///
    /// Called only by the application shell; plugins have no write access.
    ///
    /// The contract is checked before any filesystem call:
    ///
    /// - `parent` and its provider must be in scope for this provider;
    /// - `name` must satisfy the platform's filename rules, unchecked with
    ///   [`crate::EngineError::InvalidName`];
    /// - `bytes` must be at most 1 MiB, otherwise
    ///   [`crate::EngineError::TooLarge`].
    ///
    /// No link is ever followed: a link at the target name is an existing
    /// entry in [`WriteMode::CreateNew`] and a refusal in
    /// [`WriteMode::Replace`]. `CreateNew` never changes an existing entry.
    /// `Replace` publishes the new bytes by replacing the directory entry, so
    /// a reader sees the old bytes or the new bytes and never a partial file.
    /// The returned [`Entry`] describes the written file.
    ///
    /// A provider that cannot write files returns
    /// [`crate::EngineError::Unsupported`].
    async fn write_file(
        &self,
        parent: &VfsPath,
        name: &str,
        bytes: &[u8],
        mode: WriteMode,
    ) -> Result<Entry> {
        let _ = (parent, name, bytes, mode);
        Err(crate::EngineError::unsupported("write_file"))
    }

    /// Puts the Trash item that came from `path` back at `path`.
    ///
    /// Never replaces anything: an entry already at `path` is
    /// [`crate::EngineError::AlreadyExists`]. When several Trash items came
    /// from `path`, the newest is restored. Nothing in the Trash from `path` is
    /// [`crate::EngineError::NotFound`]. A provider with no Trash returns
    /// [`crate::EngineError::Unsupported`].
    async fn restore_from_trash(&self, path: &VfsPath) -> Result<Entry> {
        let _ = path;
        Err(crate::EngineError::unsupported("restore_from_trash"))
    }

    /// The capacity and free space of the volume that holds `path`.
    ///
    /// Read-only. A provider that cannot tell returns
    /// [`crate::EngineError::Unsupported`].
    async fn disk_space(&self, path: &VfsPath) -> Result<crate::DiskSpace> {
        let _ = path;
        Err(crate::EngineError::unsupported("disk_space"))
    }

    /// Starts a copy, move, Trash, or permanent delete and returns at once.
    ///
    /// Called only by the application shell; plugins have no write access.
    /// Validation runs before the returned handle produces any event, so an
    /// impossible request is an `Err` here and a mistake leaves nothing
    /// half-done. A provider that cannot run long operations returns
    /// [`crate::EngineError::Unsupported`].
    async fn start(&self, request: OperationRequest) -> Result<OperationHandle> {
        let _ = request;
        Err(crate::EngineError::unsupported("start"))
    }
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

/// The event stream behind an [`OperationHandle`].
///
/// A provider's implementation reads cancellation from an atomic flag it
/// shares with its operation thread, so `cancel` never blocks and is safe to
/// call while an event is pending.
///
/// The handle that wraps this is `Send` but **not** `Sync` (this trait is
/// `Send` only), and `next` takes `&mut self`, so one task owns the handle and
/// holds it for the whole operation. The usable pattern is
/// `tokio::select!` between `handle.next()` and a cancellation signal: drop
/// the `next` future, then call `handle.cancel()`. A second task cannot call
/// `cancel` while the first awaits `next`, because the borrows cannot be
/// split; a shell that wants a cancel button independent of the event loop
/// needs its own signal that the event task selects on.
#[async_trait]
pub trait OperationStream: Send {
    /// The next event.
    ///
    /// `None` on every call after `Finished` was returned. If the underlying
    /// producer disappears without a `Finished`, an implementation returns one
    /// synthesised `Finished` and then `None`, so a caller always learns how
    /// the operation ended.
    async fn next(&mut self) -> Option<OperationEvent>;

    /// Requests cancellation. Never blocks; harmless to call any number of
    /// times, including after `Finished`.
    fn cancel(&self);
}

/// An operation that started in the background.
///
/// `next` returns `None` on every call after it has returned `Finished`.
/// `cancel` is safe to call any number of times, before or after `Finished`.
/// Dropping the handle cancels the operation: the provider's stream cancels in
/// its `Drop`, and the operation thread rolls back its current Item and ends
/// without delivering further events.
pub struct OperationHandle {
    stream: Box<dyn OperationStream>,
}

impl OperationHandle {
    /// Wraps a provider's event stream.
    pub fn new(stream: Box<dyn OperationStream>) -> Self {
        Self { stream }
    }

    /// The next event.
    ///
    /// `None` on every call after `Finished` was returned.
    pub async fn next(&mut self) -> Option<OperationEvent> {
        self.stream.next().await
    }

    /// Requests cancellation. Never blocks; harmless to call any number of
    /// times.
    pub fn cancel(&self) {
        self.stream.cancel();
    }
}

impl fmt::Debug for OperationHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OperationHandle")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EngineError;

    /// A minimal executor for tests that only poll ready futures.
    ///
    /// `engine-core` deliberately depends on no async runtime, so its own
    /// tests cannot use `#[test]`.
    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        use std::task::{Context, Poll, Waker};

        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        let mut future = std::pin::pin!(future);
        loop {
            if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
                return value;
            }
        }
    }
    use crate::operation::{OperationKind, OperationSummary};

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

    /// A read-only provider needs no code: every new method has a default
    /// body returning `Unsupported` with its own name.
    struct ReadOnly;

    #[async_trait]
    impl Vfs for ReadOnly {
        fn provider_id(&self) -> &ProviderId {
            static ID: std::sync::OnceLock<ProviderId> = std::sync::OnceLock::new();
            ID.get_or_init(|| ProviderId::new("read-only"))
        }

        async fn roots(&self) -> Result<Vec<Root>> {
            Ok(Vec::new())
        }

        async fn list(&self, _path: &VfsPath, _options: ListOptions) -> Result<DirectoryPage> {
            Err(crate::EngineError::unsupported("list"))
        }

        async fn stat(&self, _path: &VfsPath) -> Result<Entry> {
            Err(crate::EngineError::unsupported("stat"))
        }

        async fn read(&self, _path: &VfsPath, _options: ReadOptions) -> Result<FileReadResult> {
            Err(crate::EngineError::unsupported("read"))
        }

        async fn watch(&self, _path: &VfsPath, _options: WatchOptions) -> Result<WatchHandle> {
            Err(crate::EngineError::unsupported("watch"))
        }
    }

    fn test_path() -> VfsPath {
        VfsPath::new(ProviderId::new("read-only"), std::env::temp_dir())
            .expect("temp dir is absolute")
    }

    #[test]
    fn read_only_provider_reports_unsupported() {
        let provider = ReadOnly;
        let path = test_path();

        let created = block_on(provider.create_dir(&path, "new"));
        match created {
            Err(EngineError::Unsupported { operation }) => assert_eq!(operation, "create_dir"),
            other => panic!("expected Unsupported(create_dir), got {other:?}"),
        }

        let renamed = block_on(provider.rename(&path, "new"));
        match renamed {
            Err(EngineError::Unsupported { operation }) => assert_eq!(operation, "rename"),
            other => panic!("expected Unsupported(rename), got {other:?}"),
        }

        let written = block_on(provider.write_file(&path, "new", b"data", WriteMode::CreateNew));
        match written {
            Err(EngineError::Unsupported { operation }) => assert_eq!(operation, "write_file"),
            other => panic!("expected Unsupported(write_file), got {other:?}"),
        }

        let restored = block_on(provider.restore_from_trash(&path));
        match restored {
            Err(EngineError::Unsupported { operation }) => {
                assert_eq!(operation, "restore_from_trash")
            }
            other => panic!("expected Unsupported(restore_from_trash), got {other:?}"),
        }

        let space = block_on(provider.disk_space(&path));
        match space {
            Err(EngineError::Unsupported { operation }) => assert_eq!(operation, "disk_space"),
            other => panic!("expected Unsupported(disk_space), got {other:?}"),
        }

        let started = block_on(provider.start(OperationRequest {
            kind: OperationKind::Trash,
            sources: vec![path.clone()],
            destination: None,
        }));
        match started {
            Err(EngineError::Unsupported { operation }) => assert_eq!(operation, "start"),
            other => panic!("expected Unsupported(start), got {other:?}"),
        }
    }

    /// A stream that yields a fixed script, then `None`.
    struct Scripted {
        events: Vec<OperationEvent>,
    }

    #[async_trait]
    impl OperationStream for Scripted {
        async fn next(&mut self) -> Option<OperationEvent> {
            if self.events.is_empty() {
                None
            } else {
                Some(self.events.remove(0))
            }
        }

        fn cancel(&self) {}
    }

    /// Cancellation is reported back through the stream so the test can prove
    /// `cancel` reaches the provider.
    struct CountingCancel(std::sync::Arc<std::sync::atomic::AtomicU32>);

    #[async_trait]
    impl OperationStream for CountingCancel {
        async fn next(&mut self) -> Option<OperationEvent> {
            Some(OperationEvent::Finished(OperationSummary::default()))
        }

        fn cancel(&self) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[test]
    fn operation_handle_returns_events_then_none() {
        let summary = OperationSummary {
            failed: 1,
            ..OperationSummary::default()
        };
        let stream = Scripted {
            events: vec![OperationEvent::Finished(summary.clone())],
        };
        let mut handle = OperationHandle::new(Box::new(stream));
        assert_eq!(
            block_on(handle.next()),
            Some(OperationEvent::Finished(summary))
        );
        assert_eq!(block_on(handle.next()), None);
        assert_eq!(format!("{handle:?}"), "OperationHandle");
    }

    #[test]
    fn cancelling_an_operation_twice_is_harmless() {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let handle = OperationHandle::new(Box::new(CountingCancel(calls.clone())));
        handle.cancel();
        handle.cancel();
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    }
}
