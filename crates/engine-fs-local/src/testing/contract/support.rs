//! Shared plumbing for the contract cases: the observed provider, result
//! helpers, and paging helpers.
//!
//! A case returns `Result<(), String>`. The runner turns an `Err` into a panic
//! that names the case, so nothing in here panics on platform data.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::path::PathBuf;
use std::sync::Arc;

use engine_core::{
    DirectoryPage, EngineError, Entry, EntryId, FileReadResult, ListOptions, ProviderId,
    ReadOptions, Vfs, VfsPath,
};

use crate::provider::LocalFs;
use crate::spi::PlatformFs;
use crate::testing::{CountingPlatform, Fixture, FixtureEnv, FixtureFactory, GatedPlatform};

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
pub(super) struct Harness<P: PlatformFs> {
    env: FixtureEnv<Arc<Observed<P>>>,
    fs: LocalFs<Observed<P>>,
}

impl<P: PlatformFs> Harness<P> {
    pub(super) fn new<F: FixtureFactory<Platform = P>>(factory: &F, fixture: &Fixture) -> Self {
        let env = factory
            .build(fixture)
            .map_platform(|platform| Arc::new(GatedPlatform::new(CountingPlatform::new(platform))));
        let fs = LocalFs::new(provider(), Arc::clone(env.platform()));
        Self { env, fs }
    }

    pub(super) fn fs(&self) -> &LocalFs<Observed<P>> {
        &self.fs
    }

    /// The gate decorator, which also exposes the counting decorator.
    pub(super) fn gated(&self) -> &Observed<P> {
        self.env.platform()
    }

    pub(super) fn counting(&self) -> &CountingPlatform<P> {
        self.gated().inner()
    }

    /// The native absolute path of the fixture path `relative`.
    pub(super) fn native(&self, relative: &str) -> PathBuf {
        self.env.path(relative)
    }

    /// The `VfsPath` of the fixture path `relative`, in the harness provider.
    pub(super) fn vpath(&self, relative: &str) -> Result<VfsPath, String> {
        VfsPath::new(provider(), self.native(relative))
            .map_err(|e| format!("cannot build a path for `{relative}`: {e}"))
    }

    /// The `VfsPath` of the environment root.
    pub(super) fn root_vpath(&self) -> Result<VfsPath, String> {
        VfsPath::new(provider(), self.env.root())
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
        self.env.platform().gate().release();
    }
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
