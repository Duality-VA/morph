//! Shared test Vfs builders.

#![allow(dead_code)] // Each test binary uses a different subset.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use async_trait::async_trait;
use engine_core::{
    DirectoryPage, Entry, FileReadResult, ListOptions, ProviderId, ReadOptions, Result, Root, Vfs,
    VfsPath, WatchHandle, WatchOptions,
};
use engine_fs_local::{provider::LocalFs, testing::FakePlatform};
use plugin_host::FsAccess;

pub struct Harness {
    pub access: FsAccess,
    pub _runtime: tokio::runtime::Runtime,
    pub provider: ProviderId,
    pub calls: Arc<AtomicUsize>,
    /// The in-memory platform, when the Vfs is the fake one, so a test can
    /// change the tree after the harness started.
    pub platform: Option<Arc<FakePlatform>>,
}

impl Harness {
    pub fn fake(platform: FakePlatform) -> Self {
        let provider = ProviderId::new("fake");
        let platform = Arc::new(platform);
        let local: Arc<LocalFs<FakePlatform>> =
            Arc::new(LocalFs::new(provider.clone(), Arc::clone(&platform)));
        let calls = Arc::new(AtomicUsize::new(0));
        let vfs: Arc<dyn Vfs> = Arc::new(CountingVfs {
            inner: local,
            calls: Arc::clone(&calls),
        });
        let runtime = runtime();
        let handle = runtime.handle().clone();
        Self {
            access: FsAccess { vfs, handle },
            _runtime: runtime,
            provider,
            calls,
            platform: Some(platform),
        }
    }

    /// Changes the fake tree after the harness started.
    pub fn apply(&self, change: &engine_fs_local::testing::FixtureChange) {
        self.platform
            .as_ref()
            .expect("not a fake platform")
            .apply(change)
            .expect("fixture change");
    }

    /// A Vfs that delays every call by `delay` before delegating to `platform`.
    pub fn delaying(platform: FakePlatform, delay: std::time::Duration) -> Self {
        let platform = Arc::new(platform);
        let provider = ProviderId::new("fake");
        let local: Arc<LocalFs<FakePlatform>> = Arc::new(LocalFs::new(provider.clone(), platform));
        let calls = Arc::new(AtomicUsize::new(0));
        let vfs: Arc<dyn Vfs> = Arc::new(DelayingVfs {
            inner: local,
            calls: Arc::clone(&calls),
            delay,
        });
        let runtime = runtime();
        let handle = runtime.handle().clone();
        Self {
            access: FsAccess { vfs, handle },
            _runtime: runtime,
            provider,
            calls,
            platform: None,
        }
    }

    /// A Vfs that stalls its first call and then delegates to `platform`.
    pub fn stalling_once(platform: FakePlatform) -> Self {
        let platform = Arc::new(platform);
        let provider = ProviderId::new("fake");
        let local: Arc<LocalFs<FakePlatform>> = Arc::new(LocalFs::new(provider.clone(), platform));
        let calls = Arc::new(AtomicUsize::new(0));
        let vfs: Arc<dyn Vfs> = Arc::new(StallingOnceVfs {
            inner: local,
            calls: Arc::clone(&calls),
            stalled: AtomicBool::new(false),
        });
        let runtime = runtime();
        let handle = runtime.handle().clone();
        Self {
            access: FsAccess { vfs, handle },
            _runtime: runtime,
            provider,
            calls,
            platform: None,
        }
    }

    pub fn path(&self, relative: impl AsRef<std::path::Path>) -> VfsPath {
        VfsPath::new(self.provider.clone(), FakePlatform::path(relative))
            .expect("fake path is absolute")
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("test runtime")
}

struct CountingVfs {
    inner: Arc<dyn Vfs>,
    calls: Arc<AtomicUsize>,
}

#[async_trait]
impl Vfs for CountingVfs {
    fn provider_id(&self) -> &ProviderId {
        self.inner.provider_id()
    }

    async fn roots(&self) -> Result<Vec<Root>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.roots().await
    }

    async fn list(&self, path: &VfsPath, options: ListOptions) -> Result<DirectoryPage> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.list(path, options).await
    }

    async fn stat(&self, path: &VfsPath) -> Result<Entry> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.stat(path).await
    }

    async fn read(&self, path: &VfsPath, options: ReadOptions) -> Result<FileReadResult> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.read(path, options).await
    }

    async fn watch(&self, path: &VfsPath, options: WatchOptions) -> Result<WatchHandle> {
        self.inner.watch(path, options).await
    }
}

struct StallingOnceVfs {
    inner: Arc<dyn Vfs>,
    calls: Arc<AtomicUsize>,
    stalled: AtomicBool,
}

struct DelayingVfs {
    inner: Arc<dyn Vfs>,
    calls: Arc<AtomicUsize>,
    delay: std::time::Duration,
}

impl DelayingVfs {
    fn count(&self) {
        self.calls.fetch_add(1, Ordering::SeqCst);
    }

    async fn slow(&self) {
        tokio::time::sleep(self.delay).await;
    }
}

#[async_trait]
impl Vfs for DelayingVfs {
    fn provider_id(&self) -> &ProviderId {
        self.inner.provider_id()
    }

    async fn roots(&self) -> Result<Vec<Root>> {
        self.count();
        self.slow().await;
        self.inner.roots().await
    }

    async fn list(&self, path: &VfsPath, options: ListOptions) -> Result<DirectoryPage> {
        self.count();
        self.slow().await;
        self.inner.list(path, options).await
    }

    async fn stat(&self, path: &VfsPath) -> Result<Entry> {
        self.count();
        self.slow().await;
        self.inner.stat(path).await
    }

    async fn read(&self, path: &VfsPath, options: ReadOptions) -> Result<FileReadResult> {
        self.count();
        self.slow().await;
        self.inner.read(path, options).await
    }

    async fn watch(&self, path: &VfsPath, options: WatchOptions) -> Result<WatchHandle> {
        self.inner.watch(path, options).await
    }
}

impl StallingOnceVfs {
    fn should_stall(&self) -> bool {
        self.calls.fetch_add(1, Ordering::SeqCst);
        !self.stalled.swap(true, Ordering::SeqCst)
    }
}

#[async_trait]
impl Vfs for StallingOnceVfs {
    fn provider_id(&self) -> &ProviderId {
        self.inner.provider_id()
    }

    async fn roots(&self) -> Result<Vec<Root>> {
        if self.should_stall() {
            std::future::pending::<()>().await;
        }
        self.inner.roots().await
    }

    async fn list(&self, path: &VfsPath, options: ListOptions) -> Result<DirectoryPage> {
        if self.should_stall() {
            stall().await;
        }
        self.inner.list(path, options).await
    }

    async fn stat(&self, path: &VfsPath) -> Result<Entry> {
        if self.should_stall() {
            stall().await;
        }
        self.inner.stat(path).await
    }

    async fn read(&self, path: &VfsPath, options: ReadOptions) -> Result<FileReadResult> {
        if self.should_stall() {
            stall().await;
        }
        self.inner.read(path, options).await
    }

    async fn watch(&self, path: &VfsPath, options: WatchOptions) -> Result<WatchHandle> {
        self.inner.watch(path, options).await
    }
}

async fn stall() {
    std::future::pending::<()>().await
}

#[allow(dead_code)]
fn _future_is_send(_: impl Future<Output = ()> + Send) {}
