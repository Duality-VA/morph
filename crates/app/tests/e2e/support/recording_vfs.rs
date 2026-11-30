//! A `Vfs` wrapper that records which thread made every call.
//!
//! Requirement 25 says the whole shell must keep the filesystem off the thread
//! that drives the `Update_Function`. Wrapping a provider in this type proves
//! it: each method, and each step of a watch or operation stream, records
//! `std::thread::current().id()`, and a call on the driving thread fails the
//! test by name.

use std::sync::{Arc, Mutex, PoisonError};
use std::thread::ThreadId;

use async_trait::async_trait;
use engine_core::{
    ChangeEvent, DirectoryPage, Entry, FileReadResult, ListOptions, OperationEvent,
    OperationHandle, OperationRequest, OperationStream, ProviderId, ReadOptions, Result, Root, Vfs,
    VfsPath, WatchHandle, WatchOptions, WatchStream, WriteMode,
};

/// One call a provider received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedCall {
    /// The `Vfs` method, or the stream step, that the call reached.
    pub method: &'static str,
    /// The thread that made it.
    pub thread: ThreadId,
}

/// Every call a [`RecordingVfs`] and its streams have seen.
#[derive(Debug, Default)]
pub struct CallLog {
    calls: Mutex<Vec<RecordedCall>>,
}

impl CallLog {
    /// Records one call on the current thread.
    fn record(&self, method: &'static str) {
        let call = RecordedCall {
            method,
            thread: std::thread::current().id(),
        };
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
    }

    /// A copy of every call so far, in order.
    #[must_use]
    pub fn calls(&self) -> Vec<RecordedCall> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The calls made on `thread`, in order.
    #[must_use]
    pub fn calls_on(&self, thread: ThreadId) -> Vec<RecordedCall> {
        self.calls()
            .into_iter()
            .filter(|call| call.thread == thread)
            .collect()
    }

    /// The names of the calls made on `thread`, in order.
    #[must_use]
    pub fn names_on(&self, thread: ThreadId) -> Vec<&'static str> {
        self.calls_on(thread)
            .into_iter()
            .map(|call| call.method)
            .collect()
    }
}

/// A provider that records the calling thread of every call and forwards it.
///
/// `V` may be a concrete provider or `dyn Vfs`, so a driver can wrap a
/// `LocalFs` over the Fake_Provider or the engine the application itself
/// builds.
pub struct RecordingVfs<V: Vfs + ?Sized> {
    inner: Arc<V>,
    log: Arc<CallLog>,
    /// The update thread, kept so the wrapper can answer for itself when a test
    /// builds it without a driver. The driver asserts through the shared log.
    #[allow(dead_code)]
    driving_thread: ThreadId,
}

impl<V: Vfs + ?Sized> RecordingVfs<V> {
    /// Wraps `inner`, treating `driving_thread` as the update thread.
    pub fn new(inner: Arc<V>, driving_thread: ThreadId) -> Self {
        Self {
            inner,
            log: Arc::new(CallLog::default()),
            driving_thread,
        }
    }

    /// The shared log, so a test can read it after the provider is wrapped in
    /// an `Arc<dyn Vfs>`.
    #[must_use]
    pub fn log(&self) -> Arc<CallLog> {
        Arc::clone(&self.log)
    }

    /// The names of every call made on the driving thread, in order.
    ///
    /// An empty list is the Requirement 25 guarantee.
    #[allow(dead_code)]
    #[must_use]
    pub fn calls_on_driving_thread(&self) -> Vec<&'static str> {
        self.log.names_on(self.driving_thread)
    }

    /// Fails, naming each offending call, when anything touched this provider
    /// on the driving thread (Requirement 25.2, 25.3).
    #[allow(dead_code)]
    pub fn assert_idle_on_driving_thread(&self) {
        let offending = self.calls_on_driving_thread();
        assert!(
            offending.is_empty(),
            "the update thread made engine calls: {offending:?}"
        );
    }
}

#[async_trait]
impl<V: Vfs + ?Sized> Vfs for RecordingVfs<V> {
    fn provider_id(&self) -> &ProviderId {
        self.log.record("provider_id");
        self.inner.provider_id()
    }

    async fn roots(&self) -> Result<Vec<Root>> {
        self.log.record("roots");
        self.inner.roots().await
    }

    async fn list(&self, path: &VfsPath, options: ListOptions) -> Result<DirectoryPage> {
        self.log.record("list");
        self.inner.list(path, options).await
    }

    async fn stat(&self, path: &VfsPath) -> Result<Entry> {
        self.log.record("stat");
        self.inner.stat(path).await
    }

    async fn read(&self, path: &VfsPath, options: ReadOptions) -> Result<FileReadResult> {
        self.log.record("read");
        self.inner.read(path, options).await
    }

    async fn watch(&self, path: &VfsPath, options: WatchOptions) -> Result<WatchHandle> {
        self.log.record("watch");
        let handle = self.inner.watch(path, options).await?;
        Ok(WatchHandle::new(Box::new(RecordingWatch {
            handle,
            log: Arc::clone(&self.log),
        })))
    }

    async fn create_dir(&self, parent: &VfsPath, name: &str) -> Result<Entry> {
        self.log.record("create_dir");
        self.inner.create_dir(parent, name).await
    }

    async fn rename(&self, path: &VfsPath, new_name: &str) -> Result<Entry> {
        self.log.record("rename");
        self.inner.rename(path, new_name).await
    }

    async fn write_file(
        &self,
        parent: &VfsPath,
        name: &str,
        bytes: &[u8],
        mode: WriteMode,
    ) -> Result<Entry> {
        self.log.record("write_file");
        self.inner.write_file(parent, name, bytes, mode).await
    }

    async fn start(&self, request: OperationRequest) -> Result<OperationHandle> {
        self.log.record("start");
        let handle = self.inner.start(request).await?;
        Ok(OperationHandle::new(Box::new(RecordingOperation {
            handle,
            log: Arc::clone(&self.log),
        })))
    }
}

/// The watch stream behind a [`RecordingVfs`] watch.
struct RecordingWatch {
    handle: WatchHandle,
    log: Arc<CallLog>,
}

#[async_trait]
impl WatchStream for RecordingWatch {
    async fn next(&mut self) -> Option<Result<ChangeEvent>> {
        self.log.record("watch.next");
        self.handle.next().await
    }

    fn close(&mut self) {
        self.log.record("watch.close");
        self.handle.close();
    }
}

/// The operation stream behind a [`RecordingVfs`] operation.
struct RecordingOperation {
    handle: OperationHandle,
    log: Arc<CallLog>,
}

#[async_trait]
impl OperationStream for RecordingOperation {
    async fn next(&mut self) -> Option<OperationEvent> {
        self.log.record("operation.next");
        self.handle.next().await
    }

    fn cancel(&self) {
        self.log.record("operation.cancel");
        self.handle.cancel();
    }
}
