//! Decorators that wrap any [`PlatformFs`] so the contract suite can observe
//! it without knowing which platform it is.
//!
//! - [`CountingPlatform`] records every call with its path. It proves that a
//!   platform was never invoked (foreign-provider paths) and that no call
//!   followed a symlink (no `read_at`, no `canonicalize` on the link path).
//! - [`GatedPlatform`] blocks [`DirCursor::next_batch`] on a [`Gate`] and
//!   counts how many cursors were dropped. It proves that a dropped `list`
//!   future still closes its cursor.
//!
//! Both decorators forward every call unchanged. They can be stacked in either
//! order, and both are `Send + Sync`, so a test keeps an `Arc` to the
//! decorator, hands a clone to `LocalFs`, and inspects the decorator
//! afterwards.
//!
//! None of the code here panics. A poisoned mutex is recovered, because the
//! guarded data stays valid when a test thread panics.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use engine_core::{IoKind, NameRule};

use crate::spi::{
    DirCursor, PlatformDiskSpace, PlatformEntry, PlatformError, PlatformFs, PlatformLink,
    PlatformMeta, PlatformRead, PlatformReader, PlatformResult, PlatformRoot, PlatformWatch,
    PlatformWriter, RawWatchEvent, WatchWaker,
};

/// Locks `mutex`, recovering the data if another thread panicked while
/// holding it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One method of [`PlatformFs`], as recorded by [`CountingPlatform`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlatformOp {
    /// [`PlatformFs::roots`]
    Roots,
    /// [`PlatformFs::open_dir`]
    OpenDir,
    /// [`PlatformFs::lstat`]
    Lstat,
    /// [`PlatformFs::read_at`]
    ReadAt,
    /// [`PlatformFs::canonicalize`]
    Canonicalize,
    /// [`PlatformFs::watch`]
    Watch,
    /// [`PlatformFs::disk_space`]
    DiskSpace,
    /// [`PlatformFs::create_dir`]
    CreateDir,
    /// [`PlatformFs::rename_noreplace`]
    RenameNoReplace,
    /// [`PlatformFs::open_read`]
    OpenRead,
    /// [`PlatformFs::create_new`]
    CreateNew,
    /// [`PlatformFs::replace_file`]
    ReplaceFile,
    /// [`PlatformFs::read_link`]
    ReadLink,
    /// [`PlatformFs::create_symlink`]
    CreateSymlink,
    /// [`PlatformFs::set_copied_meta`]
    SetCopiedMeta,
    /// [`PlatformFs::remove_file`]
    RemoveFile,
    /// [`PlatformFs::remove_dir`]
    RemoveDir,
    /// [`PlatformFs::trash`]
    Trash,
    /// [`PlatformFs::validate_name`]
    ValidateName,
    /// [`PlatformReader::read_chunk`]
    ReadChunk,
    /// [`PlatformWriter::write_chunk`]
    WriteChunk,
    /// [`PlatformWriter::finish`]
    FinishWrite,
}

/// One call that reached a [`CountingPlatform`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedCall {
    /// Which method was called.
    pub op: PlatformOp,
    /// The path argument exactly as the caller passed it. `None` for
    /// [`PlatformOp::Roots`], which takes no path.
    pub path: Option<PathBuf>,
}

/// A [`PlatformFs`] decorator that records every call with its path.
///
/// Calls are recorded before they are forwarded, so a call that fails or
/// blocks is still on record. Cursor calls ([`DirCursor::next_batch`]) are not
/// recorded.
#[derive(Debug)]
pub struct CountingPlatform<P> {
    inner: P,
    calls: Mutex<Vec<RecordedCall>>,
}

impl<P: PlatformFs> CountingPlatform<P> {
    /// Wraps `inner` with an empty call log.
    pub fn new(inner: P) -> Self {
        Self {
            inner,
            calls: Mutex::new(Vec::new()),
        }
    }

    /// The wrapped platform.
    pub fn inner(&self) -> &P {
        &self.inner
    }

    /// Every call so far, oldest first.
    pub fn calls(&self) -> Vec<RecordedCall> {
        lock(&self.calls).clone()
    }

    /// How many calls reached the platform, of any kind.
    pub fn total(&self) -> usize {
        lock(&self.calls).len()
    }

    /// How many calls of kind `op` reached the platform.
    pub fn count(&self, op: PlatformOp) -> usize {
        lock(&self.calls).iter().filter(|c| c.op == op).count()
    }

    /// The paths passed to calls of kind `op`, oldest first.
    pub fn paths(&self, op: PlatformOp) -> Vec<PathBuf> {
        lock(&self.calls)
            .iter()
            .filter(|c| c.op == op)
            .filter_map(|c| c.path.clone())
            .collect()
    }

    /// Forgets every recorded call.
    pub fn clear(&self) {
        lock(&self.calls).clear();
    }

    fn record(&self, op: PlatformOp, path: Option<&Path>) {
        lock(&self.calls).push(RecordedCall {
            op,
            path: path.map(Path::to_path_buf),
        });
    }
}

impl<P: PlatformFs> PlatformFs for CountingPlatform<P> {
    fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
        self.record(PlatformOp::Roots, None);
        self.inner.roots()
    }

    fn open_dir(&self, path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
        self.record(PlatformOp::OpenDir, Some(path));
        self.inner.open_dir(path)
    }

    fn lstat(&self, path: &Path) -> PlatformResult<PlatformMeta> {
        self.record(PlatformOp::Lstat, Some(path));
        self.inner.lstat(path)
    }

    fn read_at(&self, path: &Path, offset: u64, max_bytes: u64) -> PlatformResult<PlatformRead> {
        self.record(PlatformOp::ReadAt, Some(path));
        self.inner.read_at(path, offset, max_bytes)
    }

    fn canonicalize(&self, path: &Path) -> PlatformResult<PathBuf> {
        self.record(PlatformOp::Canonicalize, Some(path));
        self.inner.canonicalize(path)
    }

    fn disk_space(&self, path: &Path) -> PlatformResult<PlatformDiskSpace> {
        self.record(PlatformOp::DiskSpace, Some(path));
        self.inner.disk_space(path)
    }

    /// Records one call with the path as the caller passed it, then forwards.
    ///
    /// Nothing about the returned watch is recorded: `next_events`, `waker`
    /// and `wake` are not platform calls for this decorator.
    fn watch(&self, dir: &Path) -> PlatformResult<Box<dyn PlatformWatch>> {
        self.record(PlatformOp::Watch, Some(dir));
        self.inner.watch(dir)
    }

    fn create_dir(&self, path: &Path) -> PlatformResult<()> {
        self.record(PlatformOp::CreateDir, Some(path));
        self.inner.create_dir(path)
    }

    /// Records the **destination** path, because that is the name a test cares
    /// about when it checks "nothing was replaced".
    fn rename_noreplace(&self, from: &Path, to: &Path) -> PlatformResult<()> {
        self.record(PlatformOp::RenameNoReplace, Some(to));
        let _ = from;
        self.inner.rename_noreplace(from, to)
    }

    fn open_read(&self, path: &Path) -> PlatformResult<Box<dyn PlatformReader>> {
        self.record(PlatformOp::OpenRead, Some(path));
        self.inner.open_read(path)
    }

    fn create_new(&self, path: &Path) -> PlatformResult<Box<dyn PlatformWriter>> {
        self.record(PlatformOp::CreateNew, Some(path));
        self.inner.create_new(path)
    }

    fn replace_file(&self, temp: &Path, target: &Path) -> PlatformResult<()> {
        self.record(PlatformOp::ReplaceFile, Some(target));
        let _ = temp;
        self.inner.replace_file(temp, target)
    }

    fn read_link(&self, path: &Path) -> PlatformResult<PlatformLink> {
        self.record(PlatformOp::ReadLink, Some(path));
        self.inner.read_link(path)
    }

    /// Records the **destination** path.
    fn create_symlink(&self, link: &PlatformLink, path: &Path) -> PlatformResult<()> {
        self.record(PlatformOp::CreateSymlink, Some(path));
        self.inner.create_symlink(link, path)
    }

    /// Records the **copy** path, the entry whose metadata is written.
    fn set_copied_meta(&self, source: &Path, copy: &Path) -> PlatformResult<()> {
        self.record(PlatformOp::SetCopiedMeta, Some(copy));
        self.inner.set_copied_meta(source, copy)
    }

    fn remove_file(&self, path: &Path) -> PlatformResult<()> {
        self.record(PlatformOp::RemoveFile, Some(path));
        self.inner.remove_file(path)
    }

    fn remove_dir(&self, path: &Path) -> PlatformResult<()> {
        self.record(PlatformOp::RemoveDir, Some(path));
        self.inner.remove_dir(path)
    }

    fn trash(&self, path: &Path) -> PlatformResult<()> {
        self.record(PlatformOp::Trash, Some(path));
        self.inner.trash(path)
    }

    fn validate_name(&self, name: &std::ffi::OsStr) -> std::result::Result<(), NameRule> {
        self.record(PlatformOp::ValidateName, Some(Path::new(name)));
        self.inner.validate_name(name)
    }
}

/// How long a thread waits at a closed [`Gate`] before giving up, unless
/// [`Gate::with_max_block`] says otherwise. The limit keeps a failing test
/// from hanging forever.
const DEFAULT_MAX_BLOCK: Duration = Duration::from_secs(30);

#[derive(Debug)]
struct GateState {
    open: bool,
    waiting: usize,
}

#[derive(Debug)]
struct GateShared {
    state: Mutex<GateState>,
    changed: Condvar,
}

/// A shared open/closed switch that blocks threads while it is closed.
///
/// Clones share one switch. A new gate is open, so it blocks nothing until a
/// test calls [`close`](Self::close).
#[derive(Debug, Clone)]
pub struct Gate {
    shared: Arc<GateShared>,
    max_block: Duration,
}

impl Default for Gate {
    fn default() -> Self {
        Self::new()
    }
}

impl Gate {
    /// A new, open gate that holds a blocked thread for at most 30 seconds.
    pub fn new() -> Self {
        Self::with_max_block(DEFAULT_MAX_BLOCK)
    }

    /// A new, open gate that holds a blocked thread for at most `max_block`.
    ///
    /// When the limit passes, the blocked call fails with
    /// [`PlatformError::Io`] instead of waiting on.
    pub fn with_max_block(max_block: Duration) -> Self {
        Self {
            shared: Arc::new(GateShared {
                state: Mutex::new(GateState {
                    open: true,
                    waiting: 0,
                }),
                changed: Condvar::new(),
            }),
            max_block,
        }
    }

    /// Closes the gate. Threads that arrive from now on block.
    pub fn close(&self) {
        lock(&self.shared.state).open = false;
    }

    /// Opens the gate and wakes every blocked thread.
    pub fn release(&self) {
        lock(&self.shared.state).open = true;
        self.shared.changed.notify_all();
    }

    /// Whether the gate is open.
    pub fn is_open(&self) -> bool {
        lock(&self.shared.state).open
    }

    /// How many threads are blocked at the gate right now.
    pub fn waiting(&self) -> usize {
        lock(&self.shared.state).waiting
    }

    /// Waits up to `timeout` until a thread is blocked at the gate. Returns
    /// whether one is.
    ///
    /// A test uses this to know a call has reached the gate before it drops
    /// the future that made the call.
    pub fn wait_for_waiter(&self, timeout: Duration) -> bool {
        let state = lock(&self.shared.state);
        let (state, _) = self
            .shared
            .changed
            .wait_timeout_while(state, timeout, |s| s.waiting == 0)
            .unwrap_or_else(PoisonError::into_inner);
        state.waiting > 0
    }

    /// Blocks while the gate is closed. Returns `false` when the time limit
    /// passed before the gate opened.
    ///
    /// Public so a test decorator outside this module can hold one platform
    /// call, such as `trash`, on a gate.
    pub fn pass(&self) -> bool {
        let deadline = Instant::now() + self.max_block;
        let mut state = lock(&self.shared.state);
        if state.open {
            return true;
        }
        state.waiting += 1;
        self.shared.changed.notify_all();
        let mut opened = true;
        while !state.open {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                opened = false;
                break;
            }
            state = self
                .shared
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        state.waiting = state.waiting.saturating_sub(1);
        opened
    }
}

/// A [`PlatformFs`] decorator that blocks [`DirCursor::next_batch`] while its
/// [`Gate`] is closed and counts how many cursors and watches have been
/// dropped.
///
/// The gate starts open, so a fresh `GatedPlatform` behaves like the platform
/// it wraps. Only cursor reads block. Every other method, `watch` included,
/// forwards at once.
#[derive(Debug)]
pub struct GatedPlatform<P> {
    inner: P,
    gate: Gate,
    opened: Arc<AtomicUsize>,
    dropped: Arc<AtomicUsize>,
    watches_opened: Arc<AtomicUsize>,
    watch_drops: Arc<AtomicUsize>,
}

impl<P: PlatformFs> GatedPlatform<P> {
    /// Wraps `inner` with a new open [`Gate`].
    pub fn new(inner: P) -> Self {
        Self::with_gate(inner, Gate::new())
    }

    /// Wraps `inner` with a caller-supplied gate, for example one with a
    /// short [`Gate::with_max_block`].
    pub fn with_gate(inner: P, gate: Gate) -> Self {
        Self {
            inner,
            gate,
            opened: Arc::new(AtomicUsize::new(0)),
            dropped: Arc::new(AtomicUsize::new(0)),
            watches_opened: Arc::new(AtomicUsize::new(0)),
            watch_drops: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// The wrapped platform.
    pub fn inner(&self) -> &P {
        &self.inner
    }

    /// The gate that guards `next_batch`. Clones share its state.
    pub fn gate(&self) -> &Gate {
        &self.gate
    }

    /// How many cursors `open_dir` has handed out.
    pub fn cursors_opened(&self) -> usize {
        self.opened.load(Ordering::SeqCst)
    }

    /// How many handed-out cursors have been dropped. The count rises after
    /// the wrapped cursor has been dropped, so it means the inner handle is
    /// closed.
    pub fn cursor_drops(&self) -> usize {
        self.dropped.load(Ordering::SeqCst)
    }

    /// How many watches `watch` has handed out.
    ///
    /// A value above 1 for one open watch means the Provider opened more than
    /// one Platform_Watch for it.
    pub fn watches_opened(&self) -> usize {
        self.watches_opened.load(Ordering::SeqCst)
    }

    /// How many handed-out watches have been dropped.
    ///
    /// This is the cross-platform leak proof: after `close()` or a dropped
    /// handle it reaches 1, and it never exceeds [`watches_opened`](
    /// Self::watches_opened).
    pub fn watch_drops(&self) -> usize {
        self.watch_drops.load(Ordering::SeqCst)
    }
}

impl<P: PlatformFs> PlatformFs for GatedPlatform<P> {
    fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
        self.inner.roots()
    }

    fn open_dir(&self, path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
        let cursor = self.inner.open_dir(path)?;
        self.opened.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(GatedCursor {
            inner: Some(cursor),
            gate: self.gate.clone(),
            dropped: Arc::clone(&self.dropped),
        }))
    }

    fn lstat(&self, path: &Path) -> PlatformResult<PlatformMeta> {
        self.inner.lstat(path)
    }

    fn read_at(&self, path: &Path, offset: u64, max_bytes: u64) -> PlatformResult<PlatformRead> {
        self.inner.read_at(path, offset, max_bytes)
    }

    fn canonicalize(&self, path: &Path) -> PlatformResult<PathBuf> {
        self.inner.canonicalize(path)
    }

    /// Forwards without waiting on the gate: a capacity query is not a
    /// listing.
    fn disk_space(&self, path: &Path) -> PlatformResult<PlatformDiskSpace> {
        self.inner.disk_space(path)
    }

    /// Forwards without waiting on the gate.
    ///
    /// An `Ok` is wrapped in a [`GatedWatch`], which counts its own drop, and
    /// `watches_opened` rises before this returns. An `Err` passes through
    /// unchanged and raises neither counter.
    fn watch(&self, dir: &Path) -> PlatformResult<Box<dyn PlatformWatch>> {
        let watch = self.inner.watch(dir)?;
        self.watches_opened.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(GatedWatch {
            inner: Some(watch),
            drops: Arc::clone(&self.watch_drops),
        }))
    }

    // The operation methods forward unchanged: the gate guards enumeration,
    // and an operation must keep making progress while a test holds a
    // listing.

    fn create_dir(&self, path: &Path) -> PlatformResult<()> {
        self.inner.create_dir(path)
    }

    fn rename_noreplace(&self, from: &Path, to: &Path) -> PlatformResult<()> {
        self.inner.rename_noreplace(from, to)
    }

    fn open_read(&self, path: &Path) -> PlatformResult<Box<dyn PlatformReader>> {
        self.inner.open_read(path)
    }

    fn create_new(&self, path: &Path) -> PlatformResult<Box<dyn PlatformWriter>> {
        self.inner.create_new(path)
    }

    fn replace_file(&self, temp: &Path, target: &Path) -> PlatformResult<()> {
        self.inner.replace_file(temp, target)
    }

    fn read_link(&self, path: &Path) -> PlatformResult<PlatformLink> {
        self.inner.read_link(path)
    }

    fn create_symlink(&self, link: &PlatformLink, path: &Path) -> PlatformResult<()> {
        self.inner.create_symlink(link, path)
    }

    fn set_copied_meta(&self, source: &Path, copy: &Path) -> PlatformResult<()> {
        self.inner.set_copied_meta(source, copy)
    }

    fn remove_file(&self, path: &Path) -> PlatformResult<()> {
        self.inner.remove_file(path)
    }

    fn remove_dir(&self, path: &Path) -> PlatformResult<()> {
        self.inner.remove_dir(path)
    }

    fn trash(&self, path: &Path) -> PlatformResult<()> {
        self.inner.trash(path)
    }

    fn validate_name(&self, name: &std::ffi::OsStr) -> std::result::Result<(), NameRule> {
        self.inner.validate_name(name)
    }
}

/// A cursor that waits at the gate before each batch and reports its drop.
struct GatedCursor {
    /// `None` only while `drop` runs, so the inner cursor is released before
    /// the drop is counted.
    inner: Option<Box<dyn DirCursor>>,
    gate: Gate,
    dropped: Arc<AtomicUsize>,
}

impl DirCursor for GatedCursor {
    fn next_batch(&mut self, max: usize) -> PlatformResult<Vec<PlatformEntry>> {
        if !self.gate.pass() {
            return Err(PlatformError::Io {
                kind: IoKind::TimedOut,
                message: "gate was not released within its time limit".to_owned(),
            });
        }
        match self.inner.as_mut() {
            Some(cursor) => cursor.next_batch(max),
            None => Ok(Vec::new()),
        }
    }
}

impl Drop for GatedCursor {
    fn drop(&mut self) {
        drop(self.inner.take());
        self.dropped.fetch_add(1, Ordering::SeqCst);
    }
}

/// A platform watch that reports its own drop.
///
/// It forwards both calls unchanged and never waits on the gate: a closed gate
/// belongs to enumeration, and a watch must keep draining the OS queue while a
/// test holds a listing.
struct GatedWatch {
    /// `None` only while `drop` runs, so the inner watch is released before the
    /// drop is counted.
    inner: Option<Box<dyn PlatformWatch>>,
    drops: Arc<AtomicUsize>,
}

impl PlatformWatch for GatedWatch {
    fn next_events(
        &mut self,
        max: usize,
        timeout: Option<Duration>,
    ) -> PlatformResult<Vec<RawWatchEvent>> {
        match self.inner.as_mut() {
            Some(watch) => watch.next_events(max, timeout),
            None => Ok(Vec::new()),
        }
    }

    fn waker(&self) -> Arc<dyn WatchWaker> {
        match self.inner.as_ref() {
            Some(watch) => watch.waker(),
            None => Arc::new(NoopWaker),
        }
    }
}

impl Drop for GatedWatch {
    fn drop(&mut self) {
        drop(self.inner.take());
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

/// A waker that does nothing, used only for the impossible state after a
/// `GatedWatch`'s inner watch has been taken.
struct NoopWaker;

impl WatchWaker for NoopWaker {
    fn wake(&self) {}
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::mpsc;
    use std::thread;

    use super::*;
    use crate::spi::{LinkKind, RenameKey};
    use crate::testing::FakePlatform;

    /// The `(max, timeout)` arguments a scripted watch was called with.
    type RecordedWatchCalls = Arc<Mutex<Vec<(usize, Option<Duration>)>>>;

    fn ok<T>(result: PlatformResult<T>) -> T {
        match result {
            Ok(value) => value,
            Err(e) => panic!("expected Ok, got {e}"),
        }
    }

    fn fake() -> FakePlatform {
        FakePlatform::builder()
            .file("a/x.txt", b"12345678")
            .file("a/y.txt", b"")
            .build()
    }

    fn p(relative: &str) -> PathBuf {
        FakePlatform::path(relative)
    }

    #[test]
    fn counting_records_each_call_with_its_path_in_order() {
        let fs = CountingPlatform::new(fake());
        let _ = ok(fs.roots());
        let _ = ok(fs.lstat(&p("a/x.txt")));
        let _ = ok(fs.read_at(&p("a/x.txt"), 0, 4));
        let _ = ok(fs.canonicalize(&p("a")));
        let _ = ok(fs.open_dir(&p("a")));

        assert_eq!(
            fs.calls(),
            [
                RecordedCall {
                    op: PlatformOp::Roots,
                    path: None
                },
                RecordedCall {
                    op: PlatformOp::Lstat,
                    path: Some(p("a/x.txt"))
                },
                RecordedCall {
                    op: PlatformOp::ReadAt,
                    path: Some(p("a/x.txt"))
                },
                RecordedCall {
                    op: PlatformOp::Canonicalize,
                    path: Some(p("a"))
                },
                RecordedCall {
                    op: PlatformOp::OpenDir,
                    path: Some(p("a"))
                },
            ]
        );
        assert_eq!(fs.total(), 5);
        assert_eq!(fs.count(PlatformOp::Lstat), 1);
        assert_eq!(fs.paths(PlatformOp::ReadAt), [p("a/x.txt")]);
    }

    #[test]
    fn counting_forwards_results_and_records_failed_calls() {
        let fs = CountingPlatform::new(fake());
        assert_eq!(ok(fs.read_at(&p("a/x.txt"), 2, 3)).bytes, b"345");
        assert_eq!(fs.lstat(&p("missing")).err(), Some(PlatformError::NotFound));
        assert_eq!(fs.count(PlatformOp::Lstat), 1);
        assert_eq!(fs.paths(PlatformOp::Lstat), [p("missing")]);
    }

    #[test]
    fn counting_clear_forgets_calls_and_total_starts_at_zero() {
        let fs = CountingPlatform::new(fake());
        assert_eq!(fs.total(), 0);
        let _ = ok(fs.roots());
        fs.clear();
        assert_eq!(fs.total(), 0);
        assert!(fs.calls().is_empty());
    }

    #[test]
    fn disk_space_is_forwarded_through_both_decorators_and_recorded() {
        let inner = FakePlatform::builder()
            .file("a/x.txt", b"x")
            .volume("a", 1_000, 400)
            .build();
        let fs = GatedPlatform::new(CountingPlatform::new(inner));
        assert_eq!(
            ok(fs.disk_space(&p("a/x.txt"))),
            PlatformDiskSpace {
                total: 1_000,
                available: 400,
            }
        );
        assert_eq!(fs.inner().paths(PlatformOp::DiskSpace), [p("a/x.txt")]);
    }

    #[test]
    fn counting_works_behind_a_shared_trait_object() {
        let counting = Arc::new(CountingPlatform::new(fake()));
        let shared: Arc<dyn PlatformFs> = counting.clone();
        let _ = ok(shared.lstat(&p("a")));
        assert_eq!(counting.count(PlatformOp::Lstat), 1);
    }

    fn drain(cursor: &mut Box<dyn DirCursor>) -> Vec<String> {
        let mut names = Vec::new();
        loop {
            let batch = ok(cursor.next_batch(8));
            if batch.is_empty() {
                names.sort();
                return names;
            }
            names.extend(batch.iter().map(|e| e.name.to_string_lossy().into_owned()));
        }
    }

    #[test]
    fn gated_passes_everything_through_while_open() {
        let fs = GatedPlatform::new(fake());
        assert!(fs.gate().is_open());
        let mut cursor = ok(fs.open_dir(&p("a")));
        assert_eq!(drain(&mut cursor), ["x.txt", "y.txt"]);
        assert_eq!(ok(fs.lstat(&p("a/x.txt"))).size, Some(8));
        assert_eq!(ok(fs.read_at(&p("a/x.txt"), 0, 3)).bytes, b"123");
        assert_eq!(ok(fs.canonicalize(&p("a"))), p("a"));
        assert_eq!(ok(fs.roots()).len(), 1);
    }

    #[test]
    fn gated_counts_cursor_opens_and_drops() {
        let fs = GatedPlatform::new(fake());
        assert_eq!((fs.cursors_opened(), fs.cursor_drops()), (0, 0));
        let first = ok(fs.open_dir(&p("a")));
        let second = ok(fs.open_dir(&p("a")));
        assert_eq!((fs.cursors_opened(), fs.cursor_drops()), (2, 0));
        drop(first);
        assert_eq!(fs.cursor_drops(), 1);
        drop(second);
        assert_eq!((fs.cursors_opened(), fs.cursor_drops()), (2, 2));
    }

    #[test]
    fn gated_does_not_count_a_failed_open() {
        let fs = GatedPlatform::new(fake());
        assert_eq!(
            fs.open_dir(&p("a/x.txt")).err(),
            Some(PlatformError::NotDirectory)
        );
        assert_eq!(fs.cursors_opened(), 0);
        assert_eq!(fs.cursor_drops(), 0);
    }

    #[test]
    fn closed_gate_blocks_next_batch_until_released() {
        let fs = GatedPlatform::new(fake());
        let mut cursor = ok(fs.open_dir(&p("a")));
        fs.gate().close();

        let (tx, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            let batch = cursor.next_batch(8);
            let _ = tx.send(batch.map(|b| b.len()));
            cursor
        });

        assert!(fs.gate().wait_for_waiter(Duration::from_secs(5)));
        assert_eq!(fs.gate().waiting(), 1);
        assert!(
            rx.recv_timeout(Duration::from_millis(50)).is_err(),
            "next_batch must not return while the gate is closed"
        );

        fs.gate().release();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(Ok(2)));
        let cursor = worker.join();
        assert!(cursor.is_ok());
        assert_eq!(fs.gate().waiting(), 0);
        drop(cursor);
        assert_eq!(fs.cursor_drops(), 1);
    }

    #[test]
    fn closed_gate_does_not_block_other_methods() {
        let fs = GatedPlatform::new(fake());
        fs.gate().close();
        assert_eq!(ok(fs.lstat(&p("a/x.txt"))).size, Some(8));
        let cursor = ok(fs.open_dir(&p("a")));
        assert_eq!(fs.gate().waiting(), 0);
        drop(cursor);
    }

    #[test]
    fn blocked_next_batch_fails_after_the_time_limit() {
        let gate = Gate::with_max_block(Duration::from_millis(30));
        let fs = GatedPlatform::with_gate(fake(), gate);
        let mut cursor = ok(fs.open_dir(&p("a")));
        fs.gate().close();
        let started = Instant::now();
        assert!(matches!(
            cursor.next_batch(8),
            Err(PlatformError::Io { .. })
        ));
        assert!(started.elapsed() >= Duration::from_millis(30));
        assert_eq!(fs.gate().waiting(), 0);
    }

    #[test]
    fn gate_clones_share_state() {
        let gate = Gate::new();
        let other = gate.clone();
        gate.close();
        assert!(!other.is_open());
        other.release();
        assert!(gate.is_open());
    }

    #[test]
    fn wait_for_waiter_times_out_when_nobody_blocks() {
        let gate = Gate::new();
        assert!(!gate.wait_for_waiter(Duration::from_millis(10)));
    }

    #[test]
    fn decorators_stack() {
        let stacked = CountingPlatform::new(GatedPlatform::new(fake()));
        let mut cursor = ok(stacked.open_dir(&p("a")));
        assert_eq!(drain(&mut cursor), ["x.txt", "y.txt"]);
        drop(cursor);
        assert_eq!(stacked.count(PlatformOp::OpenDir), 1);
        assert_eq!(stacked.inner().cursor_drops(), 1);
    }

    // ---- operation forwarding ----

    fn link(target: &str) -> PlatformLink {
        PlatformLink {
            target: p(target),
            kind: LinkKind::Unspecified,
        }
    }

    #[test]
    fn counting_records_each_operation_method_with_its_path() {
        let fs = CountingPlatform::new(fake());
        ok(fs.create_dir(&p("a/new")));
        let mut reader = ok(fs.open_read(&p("a/x.txt")));
        let mut buf = [0u8; 4];
        let _ = reader.read_chunk(&mut buf);
        ok(fs.create_symlink(&link("a/new"), &p("a/l2")));
        ok(fs.read_link(&p("a/l2")));
        ok(fs.set_copied_meta(&p("a/l2"), &p("a/new")));
        let mut writer = ok(fs.create_new(&p("a/w.txt")));
        ok(writer.write_chunk(b"b"));
        ok(writer.finish(false));
        ok(fs.rename_noreplace(&p("a/w.txt"), &p("a/w2.txt")));
        ok(fs.remove_file(&p("a/w2.txt")));
        ok(fs.create_dir(&p("a/empty")));
        ok(fs.remove_dir(&p("a/empty")));
        ok(fs.trash(&p("a/l2")));
        assert_eq!(fs.validate_name(std::ffi::OsStr::new("ok")), Ok(()));

        for op in [
            PlatformOp::CreateDir,
            PlatformOp::OpenRead,
            PlatformOp::CreateSymlink,
            PlatformOp::ReadLink,
            PlatformOp::SetCopiedMeta,
            PlatformOp::CreateNew,
            PlatformOp::RenameNoReplace,
            PlatformOp::RemoveFile,
            PlatformOp::RemoveDir,
            PlatformOp::Trash,
            PlatformOp::ValidateName,
        ] {
            let expected = if op == PlatformOp::CreateDir { 2 } else { 1 };
            assert_eq!(fs.count(op), expected, "{op:?}");
        }
        // A reader and a writer pass through unwrapped, so their chunk calls
        // are not platform calls for this decorator.
        assert_eq!(fs.count(PlatformOp::ReadChunk), 0);
        assert_eq!(fs.count(PlatformOp::WriteChunk), 0);
        assert_eq!(fs.count(PlatformOp::FinishWrite), 0);

        assert_eq!(fs.paths(PlatformOp::RenameNoReplace), [p("a/w2.txt")]);
        assert_eq!(fs.paths(PlatformOp::CreateSymlink), [p("a/l2")]);
        assert_eq!(fs.paths(PlatformOp::SetCopiedMeta), [p("a/new")]);
        assert_eq!(fs.paths(PlatformOp::RemoveDir), [p("a/empty")]);
    }

    #[test]
    fn counting_forwards_operation_results_unchanged() {
        let fs = CountingPlatform::new(fake());
        assert_eq!(
            fs.create_dir(&p("a/x.txt")).err(),
            Some(PlatformError::AlreadyExists)
        );
        assert_eq!(
            fs.remove_file(&p("missing")).err(),
            Some(PlatformError::NotFound)
        );
        assert_eq!(fs.count(PlatformOp::CreateDir), 1);
        assert_eq!(fs.count(PlatformOp::RemoveFile), 1);
    }

    #[test]
    fn gated_forwards_operations_even_with_the_gate_closed() {
        let fs = GatedPlatform::new(fake());
        fs.gate().close();
        ok(fs.create_dir(&p("a/new")));
        ok(fs.rename_noreplace(&p("a/new"), &p("a/new2")));
        ok(fs.remove_dir(&p("a/new2")));
        assert_eq!(fs.gate().waiting(), 0);
    }

    // ---- watch forwarding ----

    /// What a [`ScriptPlatform`] answers for `watch`.
    enum WatchAnswer {
        Ok,
        Unsupported,
    }

    /// A watch with scripted events that records the arguments it was given.
    struct ScriptWatch {
        events: Arc<Mutex<VecDeque<RawWatchEvent>>>,
        calls: RecordedWatchCalls,
        logger: Arc<Mutex<Vec<&'static str>>>,
        /// The decorator counter, read at drop time to observe drop order.
        drops_at_drop: Arc<AtomicUsize>,
        dropped: Arc<AtomicUsize>,
    }

    impl PlatformWatch for ScriptWatch {
        fn next_events(
            &mut self,
            max: usize,
            timeout: Option<Duration>,
        ) -> PlatformResult<Vec<RawWatchEvent>> {
            lock(&self.calls).push((max, timeout));
            let mut events = lock(&self.events);
            let take = max.min(events.len());
            Ok(events.drain(..take).collect())
        }

        fn waker(&self) -> Arc<dyn WatchWaker> {
            Arc::new(NoopWaker)
        }
    }

    impl Drop for ScriptWatch {
        fn drop(&mut self) {
            lock(&self.logger).push("inner dropped");
            self.dropped.fetch_add(1, Ordering::SeqCst);
            // The decorator must count its own drop after this one.
            lock(&self.logger).push(if self.drops_at_drop.load(Ordering::SeqCst) == 0 {
                "counter still 0"
            } else {
                "counter already 1"
            });
        }
    }

    /// A platform whose `watch` returns a [`ScriptWatch`].
    struct ScriptPlatform {
        answer: WatchAnswer,
        events: Arc<Mutex<VecDeque<RawWatchEvent>>>,
        calls: RecordedWatchCalls,
        logger: Arc<Mutex<Vec<&'static str>>>,
        watches: Arc<AtomicUsize>,
        drops: Arc<AtomicUsize>,
        opens: Arc<AtomicUsize>,
        watch_calls: Arc<Mutex<Vec<PathBuf>>>,
    }

    impl ScriptPlatform {
        fn new(answer: WatchAnswer) -> Self {
            Self {
                answer,
                events: Arc::new(Mutex::new(VecDeque::new())),
                calls: Arc::new(Mutex::new(Vec::new())),
                logger: Arc::new(Mutex::new(Vec::new())),
                watches: Arc::new(AtomicUsize::new(0)),
                drops: Arc::new(AtomicUsize::new(0)),
                opens: Arc::new(AtomicUsize::new(0)),
                watch_calls: Arc::new(Mutex::new(Vec::new())),
            }
        }

        fn queue(&self, events: impl IntoIterator<Item = RawWatchEvent>) {
            lock(&self.events).extend(events);
        }
    }

    impl PlatformFs for ScriptPlatform {
        fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
            Ok(Vec::new())
        }

        fn open_dir(&self, _path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
            Err(PlatformError::NotFound)
        }

        fn lstat(&self, _path: &Path) -> PlatformResult<PlatformMeta> {
            Err(PlatformError::NotFound)
        }

        fn read_at(&self, _: &Path, _: u64, _: u64) -> PlatformResult<PlatformRead> {
            Err(PlatformError::NotFound)
        }

        fn canonicalize(&self, _path: &Path) -> PlatformResult<PathBuf> {
            Err(PlatformError::NotFound)
        }

        fn watch(&self, dir: &Path) -> PlatformResult<Box<dyn PlatformWatch>> {
            lock(&self.watch_calls).push(dir.to_path_buf());
            match self.answer {
                WatchAnswer::Unsupported => Err(PlatformError::Unsupported {
                    operation: "watch.network_filesystem".to_owned(),
                }),
                WatchAnswer::Ok => {
                    self.opens.fetch_add(1, Ordering::SeqCst);
                    Ok(Box::new(ScriptWatch {
                        events: Arc::clone(&self.events),
                        calls: Arc::clone(&self.calls),
                        logger: Arc::clone(&self.logger),
                        drops_at_drop: Arc::clone(&self.drops),
                        dropped: Arc::clone(&self.watches),
                    }))
                }
            }
        }
    }

    #[test]
    fn counting_records_watch_once_with_the_callers_path_and_forwards() {
        let platform = ScriptPlatform::new(WatchAnswer::Ok);
        platform.queue([RawWatchEvent::Created { name: "x".into() }]);
        let fs = CountingPlatform::new(platform);

        let mut watch = ok(fs.watch(Path::new("/a")));
        assert_eq!(
            fs.calls(),
            [RecordedCall {
                op: PlatformOp::Watch,
                path: Some(PathBuf::from("/a")),
            }]
        );
        assert_eq!(fs.inner().opens.load(Ordering::SeqCst), 1);

        // Watch calls are not platform calls for the decorator.
        let events = ok(watch.next_events(4, Some(Duration::ZERO)));
        assert_eq!(events.len(), 1);
        let _ = watch.waker();
        assert_eq!(fs.total(), 1);
        assert_eq!(fs.count(PlatformOp::Watch), 1);
    }

    #[test]
    fn counting_forwards_a_watch_error_unchanged() {
        let fs = CountingPlatform::new(ScriptPlatform::new(WatchAnswer::Unsupported));
        assert_eq!(
            fs.watch(Path::new("/a")).err(),
            Some(PlatformError::Unsupported {
                operation: "watch.network_filesystem".to_owned(),
            })
        );
        assert_eq!(fs.count(PlatformOp::Watch), 1);
    }

    #[test]
    fn gated_wraps_an_ok_watch_and_counts_open_and_drop() {
        let fs = GatedPlatform::new(ScriptPlatform::new(WatchAnswer::Ok));
        assert_eq!((fs.watches_opened(), fs.watch_drops()), (0, 0));
        let watch = ok(fs.watch(Path::new("/a")));
        assert_eq!((fs.watches_opened(), fs.watch_drops()), (1, 0));
        drop(watch);
        assert_eq!((fs.watches_opened(), fs.watch_drops()), (1, 1));
    }

    #[test]
    fn gated_passes_a_watch_error_through_without_counting() {
        let fs = GatedPlatform::new(ScriptPlatform::new(WatchAnswer::Unsupported));
        assert_eq!(
            fs.watch(Path::new("/a")).err(),
            Some(PlatformError::Unsupported {
                operation: "watch.network_filesystem".to_owned(),
            })
        );
        assert_eq!((fs.watches_opened(), fs.watch_drops()), (0, 0));
    }

    #[test]
    fn gated_watch_forwards_arguments_results_and_waker_without_the_gate() {
        let platform = ScriptPlatform::new(WatchAnswer::Ok);
        let events = Arc::clone(&platform.events);
        let calls = Arc::clone(&platform.calls);
        platform.queue([
            RawWatchEvent::Created { name: "a".into() },
            RawWatchEvent::MovedTo {
                name: "b".into(),
                key: RenameKey(3),
            },
        ]);
        let fs = GatedPlatform::new(platform);
        fs.gate().close();

        let mut watch = ok(fs.watch(Path::new("/a")));
        assert_eq!(fs.gate().waiting(), 0, "watch must not wait on the gate");

        let first = ok(watch.next_events(1, Some(Duration::from_millis(7))));
        assert_eq!(first.len(), 1);
        assert_eq!(first[0], RawWatchEvent::Created { name: "a".into() });
        let second = ok(watch.next_events(8, None));
        assert_eq!(second.len(), 1);
        assert_eq!(
            second[0],
            RawWatchEvent::MovedTo {
                name: "b".into(),
                key: RenameKey(3)
            }
        );
        assert_eq!(
            lock(&calls).as_slice(),
            [(1, Some(Duration::from_millis(7))), (8, None),]
        );
        assert!(lock(&events).is_empty());
        let _ = watch.waker();
        assert_eq!(fs.gate().waiting(), 0);
    }

    #[test]
    fn gated_watch_drops_the_inner_watch_before_counting() {
        let platform = ScriptPlatform::new(WatchAnswer::Ok);
        let logger = Arc::clone(&platform.logger);
        let inner_drops = Arc::clone(&platform.watches);
        let fs = GatedPlatform::new(platform);

        let watch = ok(fs.watch(Path::new("/a")));
        drop(watch);

        assert_eq!(inner_drops.load(Ordering::SeqCst), 1);
        assert_eq!(fs.watch_drops(), 1);
        assert_eq!(
            lock(&logger).as_slice(),
            ["inner dropped", "counter still 0"],
            "the inner watch must be released before the drop is counted"
        );
    }

    #[test]
    fn gated_does_not_report_a_failed_watch_as_a_drop() {
        let fs = GatedPlatform::new(ScriptPlatform::new(WatchAnswer::Unsupported));
        assert!(fs.watch(Path::new("/a")).is_err());
        assert_eq!(fs.watch_drops(), 0);
        assert_eq!(fs.watches_opened(), 0);
    }
}
