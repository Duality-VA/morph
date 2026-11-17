//! Parked directory listings: single-use cursor tokens with idle expiry and
//! capacity eviction.
//!
//! A listing that has more entries than one page parks its [`CursorState`] in
//! the [`CursorTable`] and hands the caller a token. Presenting the token
//! removes the state from the table ([`CursorTable::checkout`]), so a token can
//! resume a listing only once, and two concurrent requests with the same token
//! cannot both win. Each continuation page parks the state again under a fresh
//! token ([`CursorTable::checkin`]).
//!
//! The table needs no background task. Every call sweeps entries that have been
//! idle longer than the TTL, and a full table evicts its least recently used
//! entry. Evicted states are dropped after the lock is released, because
//! dropping a [`DirCursor`] closes an OS handle and may block.

use std::collections::hash_map::RandomState;
use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasher, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

// MOR-5: `Entry`, `EngineError`, `Result`, and `VfsPath` come from engine-core.
use engine_core::{EngineError, Entry, Result, VfsPath};

use crate::spi::DirCursor;

/// Reason returned for a token that is unknown, used, expired, or evicted.
const REASON_UNKNOWN: &str = "unknown or expired cursor";
/// Reason returned for a token presented with a different directory or filter.
const REASON_MISMATCH: &str = "cursor belongs to a different listing";

/// Source of monotonic time for idle expiry.
///
/// Production code uses [`SystemClock`]. Tests use a manual clock so that TTL
/// behaviour needs no sleeping.
pub(crate) trait Clock: Send + Sync + 'static {
    /// The current instant.
    fn now(&self) -> Instant;
}

/// The operating system's monotonic clock.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// A directory listing parked between pages.
pub(crate) struct CursorState {
    /// The directory exactly as the caller spelled it. Tokens are bound to it.
    pub(crate) dir: VfsPath,
    /// The directory with every symlink resolved, computed once per listing.
    pub(crate) canonical_dir: PathBuf,
    /// The hidden filter this listing started with. Tokens are bound to it.
    pub(crate) include_hidden: bool,
    /// The open platform enumeration. Dropping it releases the OS handle.
    pub(crate) cursor: Box<dyn DirCursor>,
    /// Visible entries already read from `cursor` but not yet returned.
    pub(crate) pending: VecDeque<Entry>,
    /// Whether `cursor` has returned an empty batch.
    pub(crate) exhausted: bool,
    /// When the state was last parked. [`CursorTable::checkin`] sets it.
    pub(crate) last_used: Instant,
}

/// Bounded table of parked listings keyed by single-use token.
pub(crate) struct CursorTable {
    entries: Mutex<HashMap<String, CursorState>>,
    ttl: Duration,
    max_open: usize,
    clock: Arc<dyn Clock>,
    counter: AtomicU64,
    hasher: RandomState,
}

impl CursorTable {
    /// A table on the system clock.
    ///
    /// `max_open` below 1 is treated as 1 so that a parked listing can always
    /// be resumed.
    pub(crate) fn new(ttl: Duration, max_open: usize) -> Self {
        Self::with_clock(ttl, max_open, Arc::new(SystemClock))
    }

    /// A table that reads time from `clock`.
    pub(crate) fn with_clock(ttl: Duration, max_open: usize, clock: Arc<dyn Clock>) -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            ttl,
            max_open: max_open.max(1),
            clock,
            counter: AtomicU64::new(0),
            hasher: RandomState::new(),
        }
    }

    /// The table clock's current instant.
    pub(crate) fn now(&self) -> Instant {
        self.clock.now()
    }

    /// Takes the listing parked under `token`, removing it from the table.
    ///
    /// The token is consumed even when the request does not match, so a failed
    /// resume never leaves a cursor open. A token that is unknown, already
    /// used, expired, or evicted returns `InvalidPath` with the reason
    /// `unknown or expired cursor`. A token issued for another directory or
    /// another `include_hidden` value returns `InvalidPath` with the reason
    /// `cursor belongs to a different listing`.
    pub(crate) fn checkout(
        &self,
        token: &str,
        dir: &VfsPath,
        include_hidden: bool,
    ) -> Result<CursorState> {
        let now = self.clock.now();
        let (found, expired) = {
            let mut entries = self.lock();
            let expired = self.sweep(&mut entries, now);
            (entries.remove(token), expired)
        };
        // Dropped here, outside the lock.
        drop(expired);

        let Some(state) = found else {
            return Err(EngineError::invalid_path(dir.display(), REASON_UNKNOWN));
        };
        if state.dir != *dir || state.include_hidden != include_hidden {
            drop(state);
            return Err(EngineError::invalid_path(dir.display(), REASON_MISMATCH));
        }
        Ok(state)
    }

    /// Parks `state` under a fresh single-use token and returns the token.
    ///
    /// Stamps `last_used` with the current time. Idle entries are dropped
    /// first. If the table is still full, the least recently used entry is
    /// evicted until there is room.
    pub(crate) fn checkin(&self, mut state: CursorState) -> String {
        let now = self.clock.now();
        state.last_used = now;
        let token = self.mint_token();

        let evicted = {
            let mut entries = self.lock();
            let mut evicted = self.sweep(&mut entries, now);
            while entries.len() >= self.max_open {
                match Self::least_recently_used(&entries) {
                    Some(key) => evicted.extend(entries.remove(&key)),
                    None => break,
                }
            }
            entries.insert(token.clone(), state);
            evicted
        };
        // Dropped here, outside the lock.
        drop(evicted);
        token
    }

    /// Removes every entry idle longer than the TTL and returns them so the
    /// caller can drop them after releasing the lock.
    fn sweep(&self, entries: &mut HashMap<String, CursorState>, now: Instant) -> Vec<CursorState> {
        let ttl = self.ttl;
        let stale: Vec<String> = entries
            .iter()
            .filter(|(_, s)| now.saturating_duration_since(s.last_used) > ttl)
            .map(|(k, _)| k.clone())
            .collect();
        stale
            .into_iter()
            .filter_map(|key| entries.remove(&key))
            .collect()
    }

    /// The token of the entry parked longest ago. Ties go to the earlier token,
    /// because tokens start with an increasing counter.
    fn least_recently_used(entries: &HashMap<String, CursorState>) -> Option<String> {
        entries
            .iter()
            .min_by(|(ka, a), (kb, b)| a.last_used.cmp(&b.last_used).then_with(|| ka.cmp(kb)))
            .map(|(k, _)| k.clone())
    }

    /// A fresh 32-character lowercase hex token: a 64-bit counter followed by
    /// a 64-bit hash of it under this table's random keys.
    ///
    /// Tokens are opaque, single-use, and never encode a path. They are not a
    /// security boundary.
    fn mint_token(&self) -> String {
        let n = self.counter.fetch_add(1, Ordering::Relaxed);
        let mut hasher = self.hasher.build_hasher();
        hasher.write_u64(n);
        format!("{n:016x}{:016x}", hasher.finish())
    }

    /// Locks the table, recovering the data if another thread panicked while
    /// holding the lock. Every mutation leaves the map consistent, so the
    /// contents stay valid.
    fn lock(&self) -> MutexGuard<'_, HashMap<String, CursorState>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Number of parked listings.
    #[cfg(test)]
    fn len(&self) -> usize {
        self.lock().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spi::{PlatformEntry, PlatformResult};
    use engine_core::ProviderId;
    use std::collections::HashSet;
    use std::sync::atomic::AtomicUsize;

    const TTL: Duration = Duration::from_secs(60);

    /// A clock that moves only when told to.
    struct ManualClock {
        base: Instant,
        offset_ms: AtomicU64,
    }

    impl ManualClock {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                base: Instant::now(),
                offset_ms: AtomicU64::new(0),
            })
        }

        fn advance(&self, by: Duration) {
            let ms = u64::try_from(by.as_millis()).unwrap_or(u64::MAX);
            self.offset_ms.fetch_add(ms, Ordering::SeqCst);
        }
    }

    impl Clock for ManualClock {
        fn now(&self) -> Instant {
            self.base + Duration::from_millis(self.offset_ms.load(Ordering::SeqCst))
        }
    }

    /// A cursor that counts how many times it is dropped.
    struct Probe {
        drops: Arc<AtomicUsize>,
    }

    impl DirCursor for Probe {
        fn next_batch(&mut self, _max: usize) -> PlatformResult<Vec<PlatformEntry>> {
            Ok(Vec::new())
        }
    }

    impl Drop for Probe {
        fn drop(&mut self) {
            self.drops.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// A cursor that records whether the table lock was free when it dropped.
    struct LockProbe {
        table: Arc<CursorTable>,
        lock_was_free: Arc<AtomicUsize>,
    }

    impl DirCursor for LockProbe {
        fn next_batch(&mut self, _max: usize) -> PlatformResult<Vec<PlatformEntry>> {
            Ok(Vec::new())
        }
    }

    impl Drop for LockProbe {
        fn drop(&mut self) {
            if self.table.entries.try_lock().is_ok() {
                self.lock_was_free.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    fn dir(name: &str) -> VfsPath {
        let root = if cfg!(windows) { r"C:\" } else { "/" };
        match VfsPath::new(ProviderId::new("local"), format!("{root}{name}")) {
            Ok(p) => p,
            Err(e) => panic!("fixture path rejected: {e}"),
        }
    }

    fn state_with(
        name: &str,
        include_hidden: bool,
        cursor: Box<dyn DirCursor>,
        now: Instant,
    ) -> CursorState {
        CursorState {
            dir: dir(name),
            canonical_dir: PathBuf::from(name),
            include_hidden,
            cursor,
            pending: VecDeque::new(),
            exhausted: false,
            last_used: now,
        }
    }

    fn state(name: &str, include_hidden: bool, drops: &Arc<AtomicUsize>) -> CursorState {
        state_with(
            name,
            include_hidden,
            Box::new(Probe {
                drops: Arc::clone(drops),
            }),
            Instant::now(),
        )
    }

    fn counter() -> Arc<AtomicUsize> {
        Arc::new(AtomicUsize::new(0))
    }

    fn table_with_clock(max_open: usize) -> (CursorTable, Arc<ManualClock>) {
        let clock = ManualClock::new();
        let table = CursorTable::with_clock(TTL, max_open, clock.clone());
        (table, clock)
    }

    /// Unwraps a checkout that must succeed. `CursorState` is not `Debug`, so
    /// `Result::expect` is unavailable.
    fn resumed(result: Result<CursorState>) -> CursorState {
        match result {
            Ok(state) => state,
            Err(e) => panic!("checkout failed: {e}"),
        }
    }

    fn reason(err: EngineError) -> String {
        match err {
            EngineError::InvalidPath { reason, .. } => reason,
            other => panic!("expected InvalidPath, got {other:?}"),
        }
    }

    #[test]
    fn tokens_are_32_lowercase_hex_and_unique() {
        let table = CursorTable::new(TTL, 1000);
        let drops = counter();
        let mut seen = HashSet::new();
        for _ in 0..200 {
            let token = table.checkin(state("a", false, &drops));
            assert_eq!(token.len(), 32);
            assert!(
                token
                    .chars()
                    .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
            );
            assert!(seen.insert(token), "token repeated");
        }
    }

    #[test]
    fn token_is_single_use() {
        let table = CursorTable::new(TTL, 8);
        let drops = counter();
        let token = table.checkin(state("a", false, &drops));

        assert!(table.checkout(&token, &dir("a"), false).is_ok());
        let err = table
            .checkout(&token, &dir("a"), false)
            .err()
            .expect("second use must fail");
        assert_eq!(reason(err), "unknown or expired cursor");
    }

    #[test]
    fn checkout_returns_the_parked_state() {
        let table = CursorTable::new(TTL, 8);
        let drops = counter();
        let mut parked = state("a", true, &drops);
        parked.exhausted = true;
        let token = table.checkin(parked);

        let back = resumed(table.checkout(&token, &dir("a"), true));
        assert!(back.exhausted);
        assert_eq!(back.canonical_dir, PathBuf::from("a"));
        assert_eq!(drops.load(Ordering::SeqCst), 0, "cursor must stay open");
        assert_eq!(table.len(), 0);
    }

    #[test]
    fn unknown_token_is_rejected_with_the_dir_in_the_error() {
        let table = CursorTable::new(TTL, 8);
        match table.checkout("nope", &dir("a"), false).err() {
            Some(EngineError::InvalidPath { path, reason }) => {
                assert_eq!(path, dir("a").display());
                assert_eq!(reason, "unknown or expired cursor");
            }
            other => panic!("expected InvalidPath, got {other:?}"),
        }
    }

    #[test]
    fn mismatched_dir_is_rejected_and_the_cursor_is_dropped() {
        let table = CursorTable::new(TTL, 8);
        let drops = counter();
        let token = table.checkin(state("a", false, &drops));

        let err = table
            .checkout(&token, &dir("b"), false)
            .err()
            .expect("different dir must fail");
        assert_eq!(reason(err), "cursor belongs to a different listing");
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert_eq!(table.len(), 0);
        // The token stays invalid afterwards.
        let again = table
            .checkout(&token, &dir("a"), false)
            .err()
            .expect("gone");
        assert_eq!(reason(again), "unknown or expired cursor");
    }

    #[test]
    fn mismatched_include_hidden_is_rejected() {
        let table = CursorTable::new(TTL, 8);
        let drops = counter();
        let token = table.checkin(state("a", false, &drops));

        let err = table
            .checkout(&token, &dir("a"), true)
            .err()
            .expect("different filter must fail");
        assert_eq!(reason(err), "cursor belongs to a different listing");
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn abandoned_cursor_expires_after_ttl() {
        let (table, clock) = table_with_clock(8);
        let drops = counter();
        let token = table.checkin(state("a", false, &drops));

        // Exactly at the TTL the cursor is still valid; "longer than" expires.
        clock.advance(TTL);
        let still = table.checkin(state("b", false, &drops));
        assert_eq!(table.len(), 2);

        clock.advance(Duration::from_millis(1));
        let err = table
            .checkout(&token, &dir("a"), false)
            .err()
            .expect("idle cursor must expire");
        assert_eq!(reason(err), "unknown or expired cursor");
        assert_eq!(drops.load(Ordering::SeqCst), 1, "expired cursor is dropped");
        // The younger entry survives the sweep.
        assert!(table.checkout(&still, &dir("b"), false).is_ok());
    }

    #[test]
    fn checkin_sweeps_idle_entries_without_a_checkout() {
        let (table, clock) = table_with_clock(8);
        let drops = counter();
        table.checkin(state("a", false, &drops));
        table.checkin(state("b", false, &drops));

        clock.advance(TTL + Duration::from_secs(1));
        table.checkin(state("c", false, &drops));

        assert_eq!(table.len(), 1);
        assert_eq!(drops.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn full_table_evicts_the_least_recently_used() {
        let (table, clock) = table_with_clock(2);
        let drops = counter();

        let first = table.checkin(state("a", false, &drops));
        clock.advance(Duration::from_secs(1));
        let second = table.checkin(state("b", false, &drops));
        clock.advance(Duration::from_secs(1));
        let third = table.checkin(state("c", false, &drops));

        assert_eq!(table.len(), 2);
        assert_eq!(drops.load(Ordering::SeqCst), 1, "oldest cursor is dropped");
        let err = table
            .checkout(&first, &dir("a"), false)
            .err()
            .expect("evicted token must fail");
        assert_eq!(reason(err), "unknown or expired cursor");
        assert!(table.checkout(&second, &dir("b"), false).is_ok());
        assert!(table.checkout(&third, &dir("c"), false).is_ok());
    }

    #[test]
    fn re_parking_refreshes_recency() {
        let (table, clock) = table_with_clock(2);
        let drops = counter();

        let a = table.checkin(state("a", false, &drops));
        clock.advance(Duration::from_secs(1));
        let b = table.checkin(state("b", false, &drops));
        clock.advance(Duration::from_secs(1));

        // Resume and re-park "a" so that "b" becomes the oldest.
        let a2 = table.checkin(resumed(table.checkout(&a, &dir("a"), false)));
        clock.advance(Duration::from_secs(1));
        let c = table.checkin(state("c", false, &drops));

        assert!(table.checkout(&b, &dir("b"), false).is_err());
        assert!(table.checkout(&a2, &dir("a"), false).is_ok());
        assert!(table.checkout(&c, &dir("c"), false).is_ok());
    }

    #[test]
    fn zero_capacity_is_treated_as_one() {
        let table = CursorTable::new(TTL, 0);
        let drops = counter();
        let token = table.checkin(state("a", false, &drops));
        assert!(table.checkout(&token, &dir("a"), false).is_ok());
    }

    #[test]
    fn evicted_states_are_dropped_outside_the_lock() {
        let clock = ManualClock::new();
        let table = Arc::new(CursorTable::with_clock(TTL, 1, clock.clone()));
        let free = counter();
        let probe = |name: &str| {
            state_with(
                name,
                false,
                Box::new(LockProbe {
                    table: Arc::clone(&table),
                    lock_was_free: Arc::clone(&free),
                }),
                clock.now(),
            )
        };

        // Capacity eviction.
        let first = table.checkin(probe("a"));
        clock.advance(Duration::from_secs(1));
        table.checkin(probe("b"));
        assert_eq!(free.load(Ordering::SeqCst), 1);

        // TTL expiry during checkout.
        clock.advance(TTL + Duration::from_secs(1));
        assert!(table.checkout(&first, &dir("a"), false).is_err());
        assert_eq!(free.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn poisoned_lock_is_recovered() {
        let table = Arc::new(CursorTable::new(TTL, 8));
        let drops = counter();
        let token = table.checkin(state("a", false, &drops));

        let poisoner = Arc::clone(&table);
        let joined = std::thread::spawn(move || {
            let _guard = poisoner.entries.lock();
            panic!("poison the cursor table");
        })
        .join();
        assert!(joined.is_err());
        assert!(table.entries.is_poisoned());

        assert!(table.checkout(&token, &dir("a"), false).is_ok());
        let next = table.checkin(state("b", false, &drops));
        assert!(table.checkout(&next, &dir("b"), false).is_ok());
    }
}
