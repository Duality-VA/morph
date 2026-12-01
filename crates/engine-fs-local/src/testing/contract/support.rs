//! Shared plumbing for the contract cases: the observed provider, result
//! helpers, and paging helpers.
//!
//! A case returns `Result<(), String>`. The runner turns an `Err` into a panic
//! that names the case, so nothing in here panics on platform data.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use engine_core::{
    ChangeEvent, DirectoryPage, DiskSpace, EngineError, Entry, EntryId, EntryKind, FileReadResult,
    ListOptions, OperationEvent, OperationRequest, OperationSummary, ProviderId, ReadOptions, Vfs,
    VfsPath, WatchHandle,
};

use crate::provider::LocalFs;
use crate::spi::PlatformFs;
use crate::testing::{
    CountingPlatform, Fixture, FixtureChange, FixtureEnv, FixtureFactory, GatedPlatform, PlatformOp,
};

/// What every case returns. `Err` carries the failure message.
pub(super) type CaseResult = Result<(), String>;

/// The factory's platform wrapped in both decorators. The gate starts open.
pub(super) type Observed<P> = GatedPlatform<CountingPlatform<P>>;

/// Upper bound on pages in one listing, so a platform that never ends a
/// listing fails the case instead of looping forever.
const MAX_PAGES: usize = 10_000;

/// The provider id every harness uses.
pub(super) const PROVIDER: &str = "contract-local";

/// A provider id that is not [`PROVIDER`].
pub(super) const OTHER_PROVIDER: &str = "contract-other";

pub(super) fn provider() -> ProviderId {
    ProviderId::new(PROVIDER)
}

/// A fixture materialised by the factory, observed by the decorators, and
/// served through a `LocalFs`.
///
/// The factory's own (undecorated) environment stays available, because every
/// watch case changes the fixture through [`FixtureFactory::apply`] on it.
pub(super) struct Harness<P: PlatformFs> {
    plain: FixtureEnv<P>,
    observed: Arc<Observed<P>>,
    fs: LocalFs<Observed<P>>,
}

impl<P: PlatformFs + Clone> Harness<P> {
    pub(super) fn new<F: FixtureFactory<Platform = P>>(factory: &F, fixture: &Fixture) -> Self {
        let plain = factory.build(fixture);
        // Clones share their state, so the decorators observe the same tree,
        // directory, or fake node map the factory applies changes to.
        let observed = Arc::new(GatedPlatform::new(CountingPlatform::new(
            plain.platform().clone(),
        )));
        let fs = LocalFs::new(provider(), Arc::clone(&observed));
        Self {
            plain,
            observed,
            fs,
        }
    }

    /// Applies `change` through the factory, on the undecorated environment.
    pub(super) fn apply<F: FixtureFactory<Platform = P>>(
        &self,
        factory: &F,
        change: &FixtureChange,
    ) -> Result<(), String> {
        factory.apply(&self.plain, change)
    }

    /// Arms `fault` on the undecorated environment.
    pub(super) fn inject_fault<F: FixtureFactory<Platform = P>>(
        &self,
        factory: &F,
        fault: crate::testing::Fault,
    ) -> Result<(), String> {
        factory.inject_fault(&self.plain, fault)
    }

    pub(super) fn fs(&self) -> &LocalFs<Observed<P>> {
        &self.fs
    }

    /// The gate decorator, which also exposes the counting decorator.
    pub(super) fn gated(&self) -> &Observed<P> {
        &self.observed
    }

    pub(super) fn counting(&self) -> &CountingPlatform<P> {
        self.gated().inner()
    }

    /// The native absolute path of the fixture path `relative`.
    pub(super) fn native(&self, relative: &str) -> PathBuf {
        self.plain.path(relative)
    }

    /// The `VfsPath` of the fixture path `relative`, in the harness provider.
    pub(super) fn vpath(&self, relative: &str) -> Result<VfsPath, String> {
        VfsPath::new(provider(), self.native(relative))
            .map_err(|e| format!("cannot build a path for `{relative}`: {e}"))
    }

    /// The `VfsPath` of the environment root.
    pub(super) fn root_vpath(&self) -> Result<VfsPath, String> {
        VfsPath::new(provider(), self.plain.root())
            .map_err(|e| format!("cannot build a path for the environment root: {e}"))
    }

    /// The same location as [`vpath`](Self::vpath), owned by another provider.
    pub(super) fn foreign_vpath(&self, relative: &str) -> Result<VfsPath, String> {
        VfsPath::new(ProviderId::new(OTHER_PROVIDER), self.native(relative))
            .map_err(|e| format!("cannot build a foreign path for `{relative}`: {e}"))
    }
}

impl<P: PlatformFs> Drop for Harness<P> {
    /// A failing case may leave the gate closed, which would hold a blocking
    /// thread until the gate's time limit. Opening it lets that thread finish.
    fn drop(&mut self) {
        self.observed.gate().release();
    }
}

/// Capacity is reported for the volume holding the path, and the provider
/// clamps a platform's available figure to the volume's total.
pub(super) async fn disk_space_reports_volume_and_clamps_free_bytes<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let fixture = Fixture::new()
        .dir("a")
        .file("a/x.txt", b"x")
        .other_device("other")
        .volume("a", 1_000, 400)
        .volume("other", 2_000, 5_000);
    let h = Harness::new(factory, &fixture);

    let root_space = DiskSpace {
        total_bytes: 1_000,
        free_bytes: 400,
    };
    let root = h.root_vpath()?;
    ensure_eq(
        h.fs()
            .disk_space(&root)
            .await
            .map_err(|e| format!("disk_space of {root} failed: {e}"))?,
        root_space,
        "disk_space of the fixture root",
    )?;
    let file = h.vpath("a/x.txt")?;
    ensure_eq(
        h.fs()
            .disk_space(&file)
            .await
            .map_err(|e| format!("disk_space of {file} failed: {e}"))?,
        root_space,
        "disk_space of a file on the root volume",
    )?;
    let other = h.vpath("other")?;
    ensure_eq(
        h.fs()
            .disk_space(&other)
            .await
            .map_err(|e| format!("disk_space of {other} failed: {e}"))?,
        DiskSpace {
            total_bytes: 2_000,
            free_bytes: 2_000,
        },
        "disk_space of the other device, with the free figure clamped",
    )?;
    ensure_eq(
        h.counting().paths(PlatformOp::DiskSpace),
        vec![h.native(""), h.native("a/x.txt"), h.native("other")],
        "the paths passed to the platform",
    )?;

    h.counting().clear();
    let foreign = h.foreign_vpath("a/x.txt")?;
    expect_invalid_path(
        h.fs().disk_space(&foreign).await,
        &[PROVIDER, OTHER_PROVIDER],
        "disk_space of a foreign path",
    )?;
    ensure_eq(
        h.counting().count(PlatformOp::DiskSpace),
        0,
        "disk_space calls for a foreign path",
    )?;

    let missing = h.vpath("missing")?;
    expect_not_found(h.fs().disk_space(&missing).await, &missing, "disk_space")
}

/// `Ok` when `condition` holds, otherwise `Err` with the message from `what`.
pub(super) fn ensure(condition: bool, what: impl FnOnce() -> String) -> CaseResult {
    if condition { Ok(()) } else { Err(what()) }
}

/// `Ok` when the two values are equal, otherwise `Err` naming both.
pub(super) fn ensure_eq<T: PartialEq + Debug>(actual: T, expected: T, what: &str) -> CaseResult {
    if actual == expected {
        Ok(())
    } else {
        Err(format!("{what}: expected {expected:?}, got {actual:?}"))
    }
}

/// List options with the three fields the cases vary. `follow_symlinks` stays
/// off.
pub(super) fn opts(
    include_hidden: bool,
    limit: Option<u32>,
    cursor: Option<String>,
) -> ListOptions {
    ListOptions {
        include_hidden,
        follow_symlinks: false,
        cursor,
        limit,
    }
}

/// `fs.list`, with the error turned into a message.
pub(super) async fn list_ok(
    fs: &impl Vfs,
    dir: &VfsPath,
    options: ListOptions,
) -> Result<DirectoryPage, String> {
    fs.list(dir, options)
        .await
        .map_err(|e| format!("list {dir} failed: {e}"))
}

/// `fs.stat`, with the error turned into a message.
pub(super) async fn stat_ok(fs: &impl Vfs, path: &VfsPath) -> Result<Entry, String> {
    fs.stat(path)
        .await
        .map_err(|e| format!("stat {path} failed: {e}"))
}

/// Runs one operation to its `Finished` and returns every event.
pub(super) async fn run_operation(
    fs: &impl Vfs,
    request: OperationRequest,
) -> Result<Vec<OperationEvent>, String> {
    let mut handle = fs
        .start(request)
        .await
        .map_err(|e| format!("start failed: {e}"))?;
    let mut events = Vec::new();
    loop {
        match tokio::time::timeout(WATCH_TIMEOUT, handle.next()).await {
            Err(_) => {
                return Err(format!(
                    "the operation did not finish within {} s; events: {events:?}",
                    WATCH_TIMEOUT.as_secs()
                ));
            }
            Ok(None) => {
                return Err(format!(
                    "the stream ended before Finished; events: {events:?}"
                ));
            }
            Ok(Some(event)) => {
                let finished = matches!(event, OperationEvent::Finished(_));
                events.push(event);
                if finished {
                    return Ok(events);
                }
            }
        }
    }
}

/// The summary of a run, after proving `Finished` came exactly once and last.
pub(super) fn summary_of(events: &[OperationEvent]) -> Result<OperationSummary, String> {
    let mut finished = None;
    let mut count = 0usize;
    for (index, event) in events.iter().enumerate() {
        if let OperationEvent::Finished(summary) = event {
            count += 1;
            finished = Some(summary.clone());
            ensure_eq(index, events.len() - 1, "the index of Finished")?;
        }
    }
    ensure_eq(count, 1, "the number of Finished events")?;
    finished.ok_or_else(|| "no Finished event".to_owned())
}

/// The completed sources of a summary, by name, sorted.
pub(super) fn completed_names(summary: &OperationSummary) -> Vec<String> {
    let mut names: Vec<String> = summary
        .completed
        .iter()
        .filter_map(|item| item.source.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Every name in `dir`, hidden entries included, sorted.
pub(super) async fn names_in(fs: &impl Vfs, dir: &VfsPath) -> Result<Vec<String>, String> {
    let page = list_ok(fs, dir, opts(true, None, None)).await?;
    Ok(sorted_names(&page.entries))
}

/// `fs.read`, with the error turned into a message.
pub(super) async fn read_ok(
    fs: &impl Vfs,
    path: &VfsPath,
    offset: u64,
    max_bytes: u64,
) -> Result<FileReadResult, String> {
    fs.read(path, ReadOptions { offset, max_bytes })
        .await
        .map_err(|e| format!("read {path} at {offset} for {max_bytes} bytes failed: {e}"))
}

/// Pages `dir` to the end and returns every page.
pub(super) async fn page_all(
    fs: &impl Vfs,
    dir: &VfsPath,
    include_hidden: bool,
    limit: Option<u32>,
) -> Result<Vec<DirectoryPage>, String> {
    let mut pages = Vec::new();
    let mut cursor = None;
    loop {
        let page = list_ok(fs, dir, opts(include_hidden, limit, cursor.take())).await?;
        cursor = page.next_cursor.clone();
        pages.push(page);
        if cursor.is_none() {
            return Ok(pages);
        }
        ensure(pages.len() < MAX_PAGES, || {
            format!("listing {dir} did not end within {MAX_PAGES} pages")
        })?;
    }
}

/// Every entry of `pages`, in page order.
pub(super) fn all_entries(pages: &[DirectoryPage]) -> Vec<Entry> {
    pages
        .iter()
        .flat_map(|p| p.entries.iter().cloned())
        .collect()
}

/// The display names of `entries`, sorted.
pub(super) fn sorted_names(entries: &[Entry]) -> Vec<String> {
    let mut names: Vec<String> = entries.iter().map(|e| e.display_name.clone()).collect();
    names.sort();
    names
}

/// The entry named `name`, or an error that lists what was there.
pub(super) fn entry_named<'a>(entries: &'a [Entry], name: &str) -> Result<&'a Entry, String> {
    entries
        .iter()
        .find(|e| e.display_name == name)
        .ok_or_else(|| format!("no entry named `{name}` among {:?}", sorted_names(entries)))
}

/// Name to id for every entry, failing when two entries share a name or an id.
pub(super) fn ids_by_name(entries: &[Entry]) -> Result<BTreeMap<String, EntryId>, String> {
    let mut map = BTreeMap::new();
    for entry in entries {
        let previous = map.insert(entry.display_name.clone(), entry.id.clone());
        ensure(previous.is_none(), || {
            format!("two entries are named `{}`", entry.display_name)
        })?;
    }
    let mut distinct: Vec<&EntryId> = map.values().collect();
    distinct.sort();
    distinct.dedup();
    ensure_eq(distinct.len(), map.len(), "number of distinct entry ids")?;
    Ok(map)
}

/// Checks that `result` is `NotFound` for exactly `path`.
pub(super) fn expect_not_found<T: Debug>(
    result: Result<T, EngineError>,
    path: &VfsPath,
    op: &str,
) -> CaseResult {
    match result {
        Err(EngineError::NotFound { path: reported }) if &reported == path => Ok(()),
        other => Err(format!(
            "{op} of {path}: expected NotFound for that path, got {other:?}"
        )),
    }
}

/// Checks that `result` is `InvalidPath` and that its reason contains every
/// string in `fragments`.
pub(super) fn expect_invalid_path<T: Debug>(
    result: Result<T, EngineError>,
    fragments: &[&str],
    what: &str,
) -> CaseResult {
    match result {
        Err(EngineError::InvalidPath { reason, .. })
            if fragments.iter().all(|f| reason.contains(f)) =>
        {
            Ok(())
        }
        other => Err(format!(
            "{what}: expected InvalidPath with a reason containing {fragments:?}, got {other:?}"
        )),
    }
}

/// How long a watch case waits for an event, end of stream, or a counter.
pub(super) const WATCH_TIMEOUT: Duration = Duration::from_secs(5);

/// Waits for the first event matching `predicate`, returning every event read
/// up to and including it.
///
/// The wait stops at the match or at [`WATCH_TIMEOUT`] after the call, and a
/// timeout fails with the awaited item and the events received so far.
pub(super) async fn wait_for(
    handle: &mut WatchHandle,
    mut predicate: impl FnMut(&ChangeEvent) -> bool,
    what: &str,
) -> Result<Vec<ChangeEvent>, String> {
    let mut received = Vec::new();
    let deadline = tokio::time::Instant::now() + WATCH_TIMEOUT;
    loop {
        let next = tokio::time::timeout_at(deadline, handle.next()).await;
        match next {
            Err(_) => {
                return Err(format!(
                    "no {what} within {} s; events received so far: {received:?}",
                    WATCH_TIMEOUT.as_secs()
                ));
            }
            Ok(None) => {
                return Err(format!(
                    "the stream ended while waiting for {what}; events received so far: {received:?}"
                ));
            }
            Ok(Some(Err(err))) => {
                return Err(format!("watch error while waiting for {what}: {err}"));
            }
            Ok(Some(Ok(event))) => {
                let matched = predicate(&event);
                received.push(event);
                if matched {
                    return Ok(received);
                }
            }
        }
    }
}

/// Waits for the stream to end, returning every event read.
pub(super) async fn wait_for_end(
    handle: &mut WatchHandle,
    what: &str,
) -> Result<Vec<ChangeEvent>, String> {
    let mut received = Vec::new();
    let deadline = tokio::time::Instant::now() + WATCH_TIMEOUT;
    loop {
        match tokio::time::timeout_at(deadline, handle.next()).await {
            Err(_) => {
                return Err(format!(
                    "the stream did not end after {what} within {} s; events received so far: {received:?}",
                    WATCH_TIMEOUT.as_secs()
                ));
            }
            Ok(None) => return Ok(received),
            Ok(Some(Err(err))) => {
                return Err(format!("watch error while waiting for {what}: {err}"));
            }
            Ok(Some(Ok(event))) => received.push(event),
        }
    }
}

/// Collects events until [`WATCH_TIMEOUT`] passes or the stream ends.
///
/// Used for "no event names this entry" checks: every received event is kept,
/// so the caller can inspect all of them.
pub(super) async fn collect_for_window(handle: &mut WatchHandle) -> Vec<ChangeEvent> {
    let mut received = Vec::new();
    let deadline = tokio::time::Instant::now() + WATCH_TIMEOUT;
    loop {
        match tokio::time::timeout_at(deadline, handle.next()).await {
            Ok(Some(Ok(event))) => received.push(event),
            Ok(Some(Err(_))) | Ok(None) | Err(_) => return received,
        }
    }
}

/// Collects events until no event arrives for `quiet`, or the stream ends.
///
/// Used after a `wait_for` match, so the case can apply every event of the
/// window instead of only those up to the first match.
pub(super) async fn collect_quiet(handle: &mut WatchHandle, quiet: Duration) -> Vec<ChangeEvent> {
    let mut received = Vec::new();
    loop {
        match tokio::time::timeout(quiet, handle.next()).await {
            Ok(Some(Ok(event))) => received.push(event),
            Ok(Some(Err(_))) | Ok(None) | Err(_) => return received,
        }
    }
}

/// Polls `condition` until it holds or [`WATCH_TIMEOUT`] passes.
pub(super) async fn wait_for_counter(
    mut condition: impl FnMut() -> bool,
    what: &str,
) -> Result<(), String> {
    let deadline = tokio::time::Instant::now() + WATCH_TIMEOUT;
    while !condition() {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "{what} did not happen within {} s",
                WATCH_TIMEOUT.as_secs()
            ));
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    Ok(())
}

/// The entries a consumer would hold after applying `events`, keyed by id.
///
/// This is the documented apply rule: upsert on `Created`, `Modified` and
/// `Renamed.new_entry`; delete on `Removed` and `Renamed.old_id`; re-list on
/// `RescanRequired`. A subdirectory `Modified` that the test did not target is
/// not filtered here: cases that compare against a listing include the entry
/// either way because it is an upsert of the entry the listing shows.
pub(super) fn apply_rule(map: &mut BTreeMap<String, Entry>, event: &ChangeEvent) {
    match event {
        ChangeEvent::Created { entry } | ChangeEvent::Modified { entry } => {
            map.insert(entry.id.as_str().to_owned(), entry.clone());
        }
        ChangeEvent::Removed { id, .. } => {
            map.remove(id.as_str());
        }
        ChangeEvent::Renamed {
            old_id, new_entry, ..
        } => {
            map.remove(old_id.as_str());
            map.insert(new_entry.id.as_str().to_owned(), new_entry.clone());
        }
        ChangeEvent::RescanRequired { .. } => {
            // A case that compares state does not expect a rescan; clearing the
            // map makes the failure obvious instead of hiding it.
            map.clear();
        }
        // `ChangeEvent` is `#[non_exhaustive]`; a new variant needs a rule here.
        _ => {}
    }
}

/// The `(name, id, kind)` triples of `entries`, sorted by name.
pub(super) fn identity_triples(
    entries: impl IntoIterator<Item = Entry>,
) -> Vec<(String, String, EntryKind)> {
    let mut triples: Vec<(String, String, EntryKind)> = entries
        .into_iter()
        .map(|entry| {
            (
                entry.display_name.clone(),
                entry.id.as_str().to_owned(),
                entry.kind,
            )
        })
        .collect();
    triples.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.cmp(&b.1))
            .then(format!("{:?}", a.2).cmp(&format!("{:?}", b.2)))
    });
    triples
}

/// The name of the entry an event is about, when it has one.
pub(super) fn event_name(event: &ChangeEvent) -> Option<String> {
    match event {
        ChangeEvent::Created { entry } | ChangeEvent::Modified { entry } => {
            Some(entry.display_name.clone())
        }
        ChangeEvent::Renamed { new_entry, .. } => Some(new_entry.display_name.clone()),
        ChangeEvent::Removed { path, .. } | ChangeEvent::RescanRequired { path } => path
            .as_path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned()),
        _ => None,
    }
}
