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

use engine_core::IoKind;

use crate::spi::{
    DirCursor, PlatformEntry, PlatformError, PlatformFs, PlatformMeta, PlatformRead,
    PlatformResult, PlatformRoot,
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
    fn pass(&self) -> bool {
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
/// [`Gate`] is closed and counts how many cursors have been dropped.
///
/// The gate starts open, so a fresh `GatedPlatform` behaves like the platform
/// it wraps. Only cursor reads block. Every other method forwards at once.
#[derive(Debug)]
pub struct GatedPlatform<P> {
    inner: P,
    gate: Gate,
    opened: Arc<AtomicUsize>,
    dropped: Arc<AtomicUsize>,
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

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;

    use super::*;
    use crate::testing::FakePlatform;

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
}
