//! `LocalFs<P>`, the portable `engine_core::Vfs` implementation built on a
//! `PlatformFs`.
//!
//! Every path-taking method first checks that the requested path belongs to
//! this provider, then dispatches the platform call to a blocking thread.
//! `watch` opens its directory in the same way and then hands the live events
//! to a dedicated `morph-watch` thread, so the async executor never waits on
//! the operating system.

use std::ffi::OsStr;
use std::path::{Component, Path};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;

// Every engine-core item below (`Vfs`, the DTOs, `EngineError`,
// `Result`, `VfsPath`, `WatchHandle`) is part of that contract.
use engine_core::{
    DirectoryPage, EngineError, Entry, FileReadResult, ListOptions, OperationHandle,
    OperationRequest, ProviderId, ReadOptions, Result, Root, RootId, Vfs, VfsPath, WatchHandle,
    WatchOptions, WriteMode,
};

use std::collections::HashSet;

use crate::blocking::blocking;
use crate::convert::{entry_from_meta, root_from_platform};
use crate::cursor::{CursorState, CursorTable};
use crate::edit::{create_dir_blocking, rename_blocking};
use crate::error::{roots_to_engine, to_engine};
use crate::identity::{entry_id, entry_id_for_path};
use crate::spi::{PlatformError, PlatformFs};
use crate::watch::open_watch_blocking;
use crate::watch::timing::WatchTiming;

/// Smallest batch requested from a `DirCursor`, so that a small page does not
/// turn into many tiny platform calls.
const MIN_BATCH: usize = 64;

/// Tunable limits for a [`LocalFs`].
///
/// [`LocalFsConfig::default`] gives the values used by [`LocalFs::new`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalFsConfig {
    /// Entries per page when `ListOptions::limit` is `None`. Default 200.
    pub default_page_size: u32,
    /// Upper bound for any page, whatever the caller asks for. Default 1000.
    pub max_page_size: u32,
    /// Upper bound for the bytes returned by one `read`. Default 16 MiB.
    pub max_read_bytes: u64,
    /// How long a parked directory cursor may sit unused before it is
    /// evicted. Default 60 seconds.
    pub cursor_ttl: Duration,
    /// How many parked directory cursors may exist at once. When the table is
    /// full the least recently used one is evicted. Default 256.
    pub max_open_cursors: usize,
    /// Debounce used when `WatchOptions::debounce_ms` is `None`. Default
    /// 100 ms.
    pub watch_debounce_default: Duration,
    /// Upper clamp for a requested debounce. Default 2 s. The lower clamp is
    /// always 10 ms, so a configured maximum below that does not lower it.
    pub watch_debounce_max: Duration,
    /// Events buffered for a consumer that is not reading. A value of 0 is
    /// treated as 1. Default 256.
    pub watch_queue_capacity: usize,
    /// How often an idle watch re-checks that its directory is still where it
    /// was. Default 2 s.
    pub watch_liveness_interval: Duration,
    /// Bytes read from a source and written to its copy in one chunk.
    /// Default 1 MiB; clamped to 4 KiB through 16 MiB when used.
    pub operation_chunk_size: u64,
    /// Minimum gap between two `Progress` events of one operation. Default
    /// 100 ms. Zero means "at every chance", which tests use.
    pub operation_progress_interval: Duration,
    /// Events buffered for an operation's consumer. A value of 0 is treated as
    /// 1. Default 64.
    pub operation_queue_capacity: usize,
}

impl Default for LocalFsConfig {
    fn default() -> Self {
        Self {
            default_page_size: 200,
            max_page_size: 1000,
            max_read_bytes: 16 * 1024 * 1024,
            cursor_ttl: Duration::from_secs(60),
            max_open_cursors: 256,
            watch_debounce_default: Duration::from_millis(100),
            watch_debounce_max: Duration::from_secs(2),
            watch_queue_capacity: 256,
            watch_liveness_interval: Duration::from_secs(2),
            operation_chunk_size: 1024 * 1024,
            operation_progress_interval: Duration::from_millis(100),
            operation_queue_capacity: 64,
        }
    }
}

impl LocalFsConfig {
    /// The chunk size actually used, clamped to 4 KiB through 16 MiB.
    pub fn operation_chunk_size_bytes(&self) -> usize {
        const MIN: u64 = 4 * 1024;
        const MAX: u64 = 16 * 1024 * 1024;
        usize::try_from(self.operation_chunk_size.clamp(MIN, MAX)).unwrap_or(MAX as usize)
    }

    /// The queue capacity actually used: at least one event.
    pub fn operation_queue_capacity(&self) -> usize {
        self.operation_queue_capacity.max(1)
    }
}

/// The local filesystem as an [`engine_core::Vfs`], built on any
/// [`PlatformFs`].
///
/// `P` defaults to `dyn PlatformFs`, so `LocalFs` alone names a provider over
/// a boxed or shared platform. A `LocalFs` is `Send + Sync`; concurrent calls
/// are independent.
pub struct LocalFs<P: PlatformFs + ?Sized = dyn PlatformFs> {
    // `ProviderId` is an engine-core type.
    id: ProviderId,
    platform: Arc<P>,
    config: LocalFsConfig,
    cursors: Arc<CursorTable>,
}

impl<P: PlatformFs + ?Sized> LocalFs<P> {
    /// Builds a provider with the default [`LocalFsConfig`].
    ///
    /// `id` is the provider id this instance reports and accepts: paths whose
    /// `VfsPath::provider()` differs are rejected.
    pub fn new(id: ProviderId, platform: Arc<P>) -> Self {
        Self::with_config(id, platform, LocalFsConfig::default())
    }

    /// Builds a provider with explicit limits.
    pub fn with_config(id: ProviderId, platform: Arc<P>, config: LocalFsConfig) -> Self {
        let cursors = Arc::new(CursorTable::new(config.cursor_ttl, config.max_open_cursors));
        Self {
            id,
            platform,
            config,
            cursors,
        }
    }

    /// The limits this provider was built with.
    pub fn config(&self) -> &LocalFsConfig {
        &self.config
    }

    /// The page size for a request: `requested` (or the configured default)
    /// clamped to `1..=max_page_size`.
    ///
    /// `Some(0)` becomes 1 and anything above the maximum becomes the
    /// maximum. A configured maximum of 0 is treated as 1 so a page can never
    /// be empty by configuration.
    fn effective_limit(&self, requested: Option<u32>) -> usize {
        let max = self.config.max_page_size.max(1);
        let limit = requested
            .unwrap_or(self.config.default_page_size)
            .clamp(1, max);
        usize::try_from(limit).unwrap_or(usize::MAX)
    }

    /// Rejects a path that belongs to another provider.
    ///
    /// Runs before any platform call or blocking dispatch, so a foreign path
    /// never reaches the platform. The error names both provider ids.
    // Reads `VfsPath::provider`, `VfsPath::display`, and
    // `ProviderId::as_str`, and builds `EngineError::InvalidPath`.
    fn check_scope(&self, path: &VfsPath) -> Result<()> {
        if path.provider() == &self.id {
            return Ok(());
        }
        Err(EngineError::invalid_path(
            path.display(),
            format!(
                "path belongs to provider {}, not {}",
                path.provider().as_str(),
                self.id.as_str()
            ),
        ))
    }
}

// Implements the engine-core `Vfs` trait (async-trait, object-safe).
#[async_trait]
impl<P: PlatformFs + ?Sized> Vfs for LocalFs<P> {
    fn provider_id(&self) -> &ProviderId {
        &self.id
    }

    /// The places a user can start browsing, in the platform's order.
    ///
    /// - A path the platform reports twice appears once, at its first
    ///   position.
    /// - `Root.id` is `"root-"` plus the hex identity of the root path, so
    ///   the same root keeps its id across calls and restarts.
    /// - `display_name` is the platform label, or the path's display string
    ///   when there is none. `kind` is the platform's `RootKind`.
    /// - A non-absolute root path is a platform bug and gives
    ///   `EngineError::Internal`. A platform failure gives `EngineError::Io`
    ///   with a message starting `roots:`.
    // Builds `Root` and `RootId` and reads `Vfs::roots`.
    async fn roots(&self) -> Result<Vec<Root>> {
        let platform = Arc::clone(&self.platform);
        let provider = self.id.clone();
        blocking("roots", None, move || roots_blocking(&*platform, &provider)).await
    }

    /// One page of the directory `path`, in the order the platform yields
    /// entries (never sorted).
    ///
    /// - The page holds at most the effective limit: `options.limit` (or the
    ///   configured default) clamped to `1..=max_page_size`, so `Some(0)`
    ///   means 1.
    /// - Hidden entries are dropped before paging unless
    ///   `options.include_hidden`, so every page but the last is full.
    /// - `next_cursor` is `Some` exactly when more visible entries remain. The
    ///   token is single use: resuming it removes it, and the next page
    ///   carries a new one. A resumed request may change `limit` but must keep
    ///   the same directory and `include_hidden`.
    /// - A failed or dropped request leaves its token invalid and closes the
    ///   platform cursor.
    /// - `options.follow_symlinks` is unsupported and returns
    ///   `Unsupported("list.follow_symlinks")`.
    // Reads `ListOptions` and builds `DirectoryPage`.
    async fn list(&self, path: &VfsPath, options: ListOptions) -> Result<DirectoryPage> {
        self.check_scope(path)?;
        if options.follow_symlinks {
            return Err(EngineError::unsupported("list.follow_symlinks"));
        }

        let limit = self.effective_limit(options.limit);
        let include_hidden = options.include_hidden;
        // Checked out before dispatch: the token is invalid from here on, even
        // if this future is dropped or the listing fails.
        let source = match options.cursor.as_deref() {
            None => ListSource::Fresh {
                now: self.cursors.now(),
            },
            Some(token) => {
                ListSource::Resumed(self.cursors.checkout(token, path, include_hidden)?)
            }
        };

        let platform = Arc::clone(&self.platform);
        let provider = self.id.clone();
        let owned = path.clone();
        let max_batch = usize::try_from(self.config.max_page_size.max(1)).unwrap_or(usize::MAX);
        let (parked, entries) = blocking("list", Some(path), move || {
            list_blocking(
                &*platform,
                &provider,
                &owned,
                source,
                ListParams {
                    include_hidden,
                    limit,
                    max_batch,
                },
            )
        })
        .await?;

        // Synchronous section: no guard is held across an await.
        let next_cursor = parked.map(|state| self.cursors.checkin(state));
        Ok(DirectoryPage {
            path: path.clone(),
            entries,
            next_cursor,
        })
    }

    /// Metadata for `path`, without following a final-component symlink.
    ///
    /// A symlink is reported as `EntryKind::Symlink` with its `symlink_target`.
    /// The entry's id comes from the canonical parent plus the entry's own
    /// name (never the link target), so it matches the id `list` reports.
    async fn stat(&self, path: &VfsPath) -> Result<Entry> {
        self.check_scope(path)?;
        let platform = Arc::clone(&self.platform);
        let provider = self.id.clone();
        let owned = path.clone();
        blocking("stat", Some(path), move || {
            stat_blocking(&*platform, &provider, &owned)
        })
        .await
    }

    /// Reads up to `options.max_bytes` bytes starting at `options.offset`.
    ///
    /// The request is clamped silently to `min(max_bytes, max_read_bytes)`;
    /// when the clamp bites, `eof` is `false` and the caller continues from
    /// `offset + bytes.len()`. `eof` is `true` exactly when
    /// `offset + bytes.len() >= file size`, so an offset at or past the end
    /// returns empty bytes with `eof: true` and no error.
    ///
    /// `max_bytes: 0` is a probe. It returns empty bytes and
    /// `eof = offset >= file size`, and still reaches the platform, so a
    /// missing path is `NotFound` and a directory is `IsDirectory`.
    ///
    /// A platform that returns more bytes than requested gives
    /// `EngineError::Internal`.
    async fn read(&self, path: &VfsPath, options: ReadOptions) -> Result<FileReadResult> {
        self.check_scope(path)?;
        let max = options.max_bytes.min(self.config.max_read_bytes);
        let platform = Arc::clone(&self.platform);
        let owned = path.clone();
        blocking("read", Some(path), move || {
            read_blocking(&*platform, &owned, options.offset, max)
        })
        .await
    }

    /// Puts the Trash item that came from `path` back, then describes it.
    async fn restore_from_trash(&self, path: &VfsPath) -> Result<Entry> {
        self.check_scope(path)?;
        let platform = Arc::clone(&self.platform);
        let provider = self.id.clone();
        let owned = path.clone();
        blocking("restore_from_trash", Some(path), move || {
            platform
                .restore_from_trash(owned.as_path())
                .map_err(|err| to_engine(err, "restore_from_trash", &owned))?;
            stat_blocking(&*platform, &provider, &owned)
        })
        .await
    }

    /// The capacity of the volume holding `path`.
    ///
    /// The free figure is clamped to the total, so a platform that reports a
    /// quota larger than the volume cannot produce an impossible pair.
    async fn disk_space(&self, path: &VfsPath) -> Result<engine_core::DiskSpace> {
        self.check_scope(path)?;
        let platform = Arc::clone(&self.platform);
        let owned = path.clone();
        blocking("disk_space", Some(path), move || {
            let space = platform
                .disk_space(owned.as_path())
                .map_err(|err| to_engine(err, "disk_space", &owned))?;
            Ok(engine_core::DiskSpace {
                total_bytes: space.total,
                free_bytes: space.available.min(space.total),
            })
        })
        .await
    }

    /// Change notification for one directory, in scope.
    ///
    /// - A foreign path gives `InvalidPath` from the scope check, with no
    ///   platform call.
    /// - `options.recursive` gives `Unsupported("watch.recursive")` before any
    ///   platform call.
    /// - A missing path gives `NotFound`, a file gives `NotDirectory`, and an
    ///   unreadable directory gives `PermissionDenied`, each naming the path in
    ///   the caller's spelling.
    /// - A platform `Unsupported` keeps its own operation name (`watch`,
    ///   `watch.network_filesystem`, `watch.filesystem`) without a `watch: `
    ///   prefix.
    /// - An existing, readable directory gives `Ok(WatchHandle)`: one OS watch
    ///   on the canonical directory and one `morph-watch` thread.
    ///
    /// A symlink to a directory is watched through its target, as `list` does.
    // Reads `WatchOptions` and returns `WatchHandle` and
    // `EngineError::unsupported`.
    async fn watch(&self, path: &VfsPath, options: WatchOptions) -> Result<WatchHandle> {
        self.check_scope(path)?;
        if options.recursive {
            return Err(EngineError::unsupported("watch.recursive"));
        }

        let timing = WatchTiming::new(options.debounce_ms, &self.config);
        let capacity = self.config.watch_queue_capacity.max(1);
        let platform = Arc::clone(&self.platform);
        let provider = self.id.clone();
        let owned = path.clone();

        // Every opening step — `canonicalize`, `lstat`, `PlatformFs::watch` and
        // the thread start — runs in one blocking task, never on the thread
        // that polls this future.
        let stream = blocking("watch", Some(path), move || {
            open_watch_blocking(platform, provider, owned, timing, capacity)
        })
        .await?;
        Ok(WatchHandle::new(Box::new(stream)))
    }

    /// Starts a copy, move, Trash, or permanent delete.
    ///
    /// Scope and shape are checked on the caller's thread; everything else is
    /// validated on a blocking thread before the `morph-op` thread starts, so
    /// an impossible request writes nothing. Events arrive through the
    /// returned handle.
    async fn start(&self, request: OperationRequest) -> Result<OperationHandle> {
        for source in &request.sources {
            self.check_scope(source)?;
        }
        if let Some(destination) = &request.destination {
            self.check_scope(destination)?;
        }
        crate::ops::start(
            Arc::clone(&self.platform),
            self.id.clone(),
            &self.config,
            request,
        )
        .await
    }

    /// Creates the folder `name` inside `parent`.
    ///
    /// The scope check, the name rules, and building the target run on the
    /// caller's thread; only `platform.create_dir` and the `stat` that builds
    /// the returned entry run on a blocking thread. A name that breaks a rule
    /// is refused with `InvalidName` before any platform call.
    async fn create_dir(&self, parent: &VfsPath, name: &str) -> Result<Entry> {
        self.check_scope(parent)?;
        self.platform
            .validate_name(OsStr::new(name))
            .map_err(|reason| EngineError::InvalidName {
                name: name.to_owned(),
                reason,
            })?;
        let target = parent.join(name).map_err(|err| EngineError::Internal {
            message: format!("create_dir {}: {err}", parent.display()),
        })?;

        let platform = Arc::clone(&self.platform);
        let provider = self.id.clone();
        let owned = parent.clone();
        blocking("create_dir", Some(parent), move || {
            create_dir_blocking(&*platform, &provider, &owned, &target)
        })
        .await
    }

    /// Renames the entry at `path` to `new_name` within its folder.
    ///
    /// Renaming to the entry's exact current name is a no-op that makes no
    /// rename call. Otherwise the name rules are checked on the caller's
    /// thread and the rename runs on a blocking thread.
    async fn rename(&self, path: &VfsPath, new_name: &str) -> Result<Entry> {
        self.check_scope(path)?;
        if path.is_root() {
            return Err(EngineError::invalid_path(
                path.display(),
                "cannot rename a root",
            ));
        }
        if path.file_name() == Some(OsStr::new(new_name)) {
            let platform = Arc::clone(&self.platform);
            let provider = self.id.clone();
            let owned = path.clone();
            return blocking("rename", Some(path), move || {
                stat_blocking(&*platform, &provider, &owned)
            })
            .await;
        }
        self.platform
            .validate_name(OsStr::new(new_name))
            .map_err(|reason| EngineError::InvalidName {
                name: new_name.to_owned(),
                reason,
            })?;
        let parent = path
            .parent()
            .ok_or_else(|| EngineError::invalid_path(path.display(), "cannot rename a root"))?;
        let target = parent.join(new_name).map_err(|err| EngineError::Internal {
            message: format!("rename {}: {err}", path.display()),
        })?;

        let platform = Arc::clone(&self.platform);
        let provider = self.id.clone();
        let owned = path.clone();
        blocking("rename", Some(path), move || {
            rename_blocking(&*platform, &provider, &owned, &target)
        })
        .await
    }

    /// Writes `bytes` to the file `name` inside `parent`.
    ///
    /// The scope check, the name rules and the 1 MiB limit run on the caller's
    /// thread; only the filesystem work runs on a blocking thread. See
    /// [`Vfs::write_file`] for the full contract.
    async fn write_file(
        &self,
        parent: &VfsPath,
        name: &str,
        bytes: &[u8],
        mode: WriteMode,
    ) -> Result<Entry> {
        self.check_scope(parent)?;
        self.platform
            .validate_name(OsStr::new(name))
            .map_err(|reason| EngineError::InvalidName {
                name: name.to_owned(),
                reason,
            })?;
        let actual = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if actual > crate::write::MAX_WRITE_BYTES {
            return Err(EngineError::TooLarge {
                operation: "write_file".to_owned(),
                limit: crate::write::MAX_WRITE_BYTES,
                actual,
            });
        }
        let target = parent.join(name).map_err(|err| EngineError::Internal {
            message: format!("write_file {}: {err}", parent.display()),
        })?;

        let platform = Arc::clone(&self.platform);
        let provider = self.id.clone();
        let owned = parent.clone();
        let bytes = bytes.to_vec();
        blocking("write_file", Some(parent), move || {
            crate::write::write_blocking(&*platform, &provider, &owned, &target, &bytes, mode)
        })
        .await
    }
}

/// The synchronous body of `roots`, run on a blocking thread.
///
/// Each platform root becomes a [`VfsPath`] in this provider's scope. The
/// platform must return absolute paths, so a path `VfsPath` rejects is a
/// platform bug and gives `Internal`, as does an id that cannot be derived.
/// The first occurrence of a path wins; later duplicates are dropped. The id is
/// `"root-"` plus the hex identity of the root path, taken from the same
/// derivation as an entry's id.
// Builds `VfsPath`, `RootId`, `EngineError::Internal`, and (through
// `root_from_platform`) `Root`.
fn roots_blocking<P: PlatformFs + ?Sized>(
    platform: &P,
    provider: &ProviderId,
) -> Result<Vec<Root>> {
    let raw = platform.roots().map_err(roots_to_engine)?;
    let mut seen = HashSet::new();
    let mut roots = Vec::with_capacity(raw.len());
    for root in raw {
        let path =
            VfsPath::new(provider.clone(), &root.path).map_err(|err| EngineError::Internal {
                message: format!(
                    "roots: platform returned an unusable root path {}: {err}",
                    root.path.display()
                ),
            })?;
        if !seen.insert(path.clone()) {
            continue;
        }
        let id = RootId::new(format!(
            "root-{}",
            entry_id_for_path(provider, path.as_path())?.as_str()
        ));
        roots.push(root_from_platform(root, id, path));
    }
    Ok(roots)
}

/// Where a `list` request gets its listing state from.
enum ListSource {
    /// A new listing. `now` stamps the state until it is parked.
    Fresh { now: Instant },
    /// A listing resumed from a token, already checked out of the table.
    Resumed(CursorState),
}

/// Request values that stay fixed for one `list` call.
#[derive(Clone, Copy)]
struct ListParams {
    include_hidden: bool,
    /// The effective limit, at least 1.
    limit: usize,
    /// Upper bound for one `next_batch` request.
    max_batch: usize,
}

/// The synchronous body of `list`, run on a blocking thread.
///
/// Fills the listing to `limit + 1` visible entries so the extra entry tells
/// whether another page exists, then returns the first `limit` entries. The
/// state is returned for parking only while entries remain; otherwise it is
/// dropped here, on the blocking thread, which closes the platform cursor. An
/// error drops the state too, so its token stays invalid.
// Builds `Entry` values and reads `VfsPath` through `dir`.
fn list_blocking<P: PlatformFs + ?Sized>(
    platform: &P,
    provider: &ProviderId,
    dir: &VfsPath,
    source: ListSource,
    params: ListParams,
) -> Result<(Option<CursorState>, Vec<Entry>)> {
    let mut state = match source {
        ListSource::Fresh { now } => open_listing(platform, dir, params.include_hidden, now)?,
        ListSource::Resumed(state) => state,
    };

    fill(
        platform,
        provider,
        &mut state,
        params.limit.saturating_add(1),
        params.max_batch,
    )?;

    let take = params.limit.min(state.pending.len());
    let page: Vec<Entry> = state.pending.drain(..take).collect();
    if state.pending.is_empty() && state.exhausted {
        drop(state);
        Ok((None, page))
    } else {
        Ok((Some(state), page))
    }
}

/// Starts a listing: canonicalises `dir` once, then opens it.
///
/// The canonical directory is stored in the state and reused for every page.
/// `open_dir` returns `NotDirectory` for a file.
fn open_listing<P: PlatformFs + ?Sized>(
    platform: &P,
    dir: &VfsPath,
    include_hidden: bool,
    now: Instant,
) -> Result<CursorState> {
    let native = dir.as_path();
    let fail = |err| to_engine(err, "list", dir);
    let canonical_dir = platform.canonicalize(native).map_err(fail)?;
    let cursor = platform.open_dir(native).map_err(fail)?;
    Ok(CursorState {
        dir: dir.clone(),
        canonical_dir,
        include_hidden,
        cursor,
        pending: std::collections::VecDeque::new(),
        exhausted: false,
        last_used: now,
    })
}

/// Reads batches from the platform cursor until `state.pending` holds `target`
/// visible entries or the cursor is exhausted.
///
/// Each request asks for `clamp(needed, MIN_BATCH, max_batch)` entries, so
/// `pending` never exceeds `target + max_batch`. Per entry: `.` and `..` are
/// skipped, a missing `meta` costs one `lstat` (an entry that vanished since
/// enumeration is skipped), and hidden entries are dropped unless the listing
/// includes them. Hidden status comes only from `PlatformMeta::hidden`.
// `VfsPath::join` and `Entry` construction.
fn fill<P: PlatformFs + ?Sized>(
    platform: &P,
    provider: &ProviderId,
    state: &mut CursorState,
    target: usize,
    max_batch: usize,
) -> Result<()> {
    while state.pending.len() < target && !state.exhausted {
        let needed = target - state.pending.len();
        // `clamp` would panic when `max_batch < MIN_BATCH`.
        let want = std::cmp::min(std::cmp::max(needed, MIN_BATCH), max_batch.max(1));
        let batch = state
            .cursor
            .next_batch(want)
            .map_err(|err| to_engine(err, "list", &state.dir))?;
        if batch.is_empty() {
            state.exhausted = true;
            break;
        }
        if batch.len() > want {
            return Err(EngineError::Internal {
                message: format!(
                    "list {}: platform returned {} entries, more than the {want} requested",
                    state.dir.display(),
                    batch.len()
                ),
            });
        }

        for item in batch {
            if item.name == "." || item.name == ".." {
                continue;
            }
            if !is_single_name(&item.name) {
                return Err(EngineError::Internal {
                    message: format!(
                        "list {}: platform returned an entry name that is not a single component",
                        state.dir.display()
                    ),
                });
            }
            match entry_for_name(
                platform,
                provider,
                &state.dir,
                &state.canonical_dir,
                &item.name,
                item.meta,
            ) {
                Ok(entry) => {
                    if entry.hidden && !state.include_hidden {
                        continue;
                    }
                    state.pending.push_back(entry);
                }
                // Removed between enumeration and `lstat`.
                Err(EntryError::Platform(PlatformError::NotFound)) => continue,
                Err(EntryError::Platform(err)) => {
                    let entry_path =
                        state
                            .dir
                            .join(&item.name)
                            .map_err(|err| EngineError::Internal {
                                message: format!(
                                    "list {}: platform returned an invalid entry name: {err}",
                                    state.dir.display()
                                ),
                            })?;
                    return Err(to_engine(err, "list", &entry_path));
                }
                Err(EntryError::Invalid(err)) => return Err(err),
            }
        }
    }
    Ok(())
}

/// Whether `name` is exactly one normal path component.
///
/// A platform that returns `a/b`, an absolute name, or an empty name broke its
/// contract. Joining such a name could escape the directory.
pub(crate) fn is_single_name(name: &OsStr) -> bool {
    let mut components = Path::new(name).components();
    match (components.next(), components.next()) {
        // Comparing with `name` rejects spellings such as `a/.` that
        // normalise to one component.
        (Some(Component::Normal(only)), None) => only == name,
        _ => false,
    }
}

/// Why [`entry_for_name`] could not describe an entry.
#[derive(Debug)]
pub(crate) enum EntryError {
    /// The platform call failed. `NotFound` means the entry vanished.
    Platform(PlatformError),
    /// The name or the derived identity was unusable. This is a platform
    /// breach: a valid name in a valid directory always yields an entry.
    Invalid(EngineError),
}

/// Builds one entry from the platform's metadata.
///
/// Shared by `list` (`fill`) and by watch delivery, so the id and path an event
/// carries cannot diverge from what a listing reports:
///
/// - `path` is `dir` joined with the entry's own name, in the caller's
///   spelling of `dir`.
/// - `id` comes from `provider`, `canonical_dir`, and the native name, by the
///   same rule `list` uses.
/// - `meta` is used when the caller already has it (a `DirCursor` that
///   supplied metadata costs no further call); otherwise one `lstat` of
///   `canonical_dir/name` is made.
pub(crate) fn entry_for_name<P: PlatformFs + ?Sized>(
    platform: &P,
    provider: &ProviderId,
    dir: &VfsPath,
    canonical_dir: &Path,
    name: &OsStr,
    meta: Option<crate::spi::PlatformMeta>,
) -> std::result::Result<Entry, EntryError> {
    let entry_path = dir.join(name).map_err(|err| {
        EntryError::Invalid(EngineError::Internal {
            message: format!(
                "{}: platform returned an invalid entry name: {err}",
                dir.display()
            ),
        })
    })?;
    let meta = match meta {
        Some(meta) => meta,
        None => platform
            .lstat(&canonical_dir.join(name))
            .map_err(EntryError::Platform)?,
    };
    let id = entry_id(provider, canonical_dir, name).map_err(EntryError::Invalid)?;
    Ok(entry_from_meta(entry_path, id, name, meta))
}

/// The synchronous body of `stat`, run on a blocking thread.
///
/// `lstat` runs first, so a missing entry reports `NotFound` for the requested
/// path and never for its parent. The identity then comes from the canonical
/// parent plus the entry's own name. A provider root has no parent, so its
/// identity comes from the canonicalised root itself and its `display_name` is
/// the root path's display string. No call touches the link target.
// Reads `VfsPath::as_path`, `VfsPath::is_root`, and `VfsPath::display`
// through `path`, and builds `EngineError::Internal`.
/// Whether `name` is one plain path component.
///
/// `PlatformMeta::on_disk_name` is a *name*, not a path. A platform that
/// returned `a/b`, `C:`, `.`, `..` or an empty string would otherwise be able to
/// steer a link's identity to a different entry; the engine falls back to the
/// caller's spelling instead.
fn is_plain_component(name: &OsStr) -> bool {
    let path = Path::new(name);
    matches!(path.components().next(), Some(Component::Normal(_)))
        && path.components().nth(1).is_none()
        && path.file_name() == Some(name)
}

pub(crate) fn stat_blocking<P: PlatformFs + ?Sized>(
    platform: &P,
    provider: &ProviderId,
    path: &VfsPath,
) -> Result<Entry> {
    let native = path.as_path();
    let fail = |err| to_engine(err, "stat", path);

    let meta = platform.lstat(native).map_err(fail)?;

    let (id, name): (_, std::ffi::OsString) = match native.parent() {
        Some(parent) => {
            let typed = native
                .file_name()
                .ok_or_else(|| EngineError::Internal {
                    message: format!("stat {}: path has no file name", path.display()),
                })?
                .to_owned();
            if meta.kind == engine_core::EntryKind::Symlink {
                // A link's identity belongs to the link, not to its target, so
                // the final component is deliberately not resolved. The stored
                // spelling comes from `lstat` when the platform can read it
                // without following the link; otherwise the caller's spelling
                // is all there is.
                let canonical_parent = platform.canonicalize(parent).map_err(fail)?;
                let name = meta
                    .on_disk_name
                    .clone()
                    .filter(|name| is_plain_component(name))
                    .unwrap_or(typed);
                (entry_id(provider, &canonical_parent, &name)?, name)
            } else {
                // Resolving the whole path yields the on-disk spelling — case on
                // NTFS — so two spellings of one file share an identity, the id
                // matches the one `list` derives from the enumerated name, and
                // the display name is what is actually on disk rather than what
                // the caller typed. Safe here precisely because the final
                // component is not a link.
                let canonical = platform.canonicalize(native).map_err(fail)?;
                let on_disk = canonical
                    .file_name()
                    .map_or_else(|| typed.clone(), |name| name.to_owned());
                (entry_id_for_path(provider, &canonical)?, on_disk)
            }
        }
        None => {
            let canonical = platform.canonicalize(native).map_err(fail)?;
            (
                entry_id_for_path(provider, &canonical)?,
                native.as_os_str().to_owned(),
            )
        }
    };

    Ok(entry_from_meta(path.clone(), id, &name, meta))
}

/// The synchronous body of `read`, run on a blocking thread.
///
/// `max` is already clamped to the configured maximum. `eof` is computed here,
/// once, from the file size the platform observed during the read, so every
/// platform gets the same end-of-file rule. A zero `max` needs no special
/// case: the platform still resolves the path, and the formula gives
/// `offset >= file_size`.
// Builds `FileReadResult` and `EngineError::Internal`, and reads
// `VfsPath::as_path` and `VfsPath::display` through `path`.
fn read_blocking<P: PlatformFs + ?Sized>(
    platform: &P,
    path: &VfsPath,
    offset: u64,
    max: u64,
) -> Result<FileReadResult> {
    let read = platform
        .read_at(path.as_path(), offset, max)
        .map_err(|err| to_engine(err, "read", path))?;

    // `usize` to `u64` never truncates on supported targets; saturate anyway
    // so an oversize reply can never look smaller than it is.
    let len = u64::try_from(read.bytes.len()).unwrap_or(u64::MAX);
    if len > max {
        return Err(EngineError::Internal {
            message: format!(
                "read {}: platform returned {len} bytes, more than the {max} requested",
                path.display()
            ),
        });
    }

    let eof = offset.saturating_add(len) >= read.file_size;
    Ok(FileReadResult {
        bytes: read.bytes,
        eof,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spi::{
        DirCursor, PlatformDiskSpace, PlatformError, PlatformMeta, PlatformRead, PlatformResult,
        PlatformRoot,
    };
    use engine_core::IoKind;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A platform that counts every call and fails each one.
    #[derive(Default)]
    struct CountingPlatform {
        calls: AtomicUsize,
    }

    impl CountingPlatform {
        fn hit<T>(&self) -> PlatformResult<T> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err(PlatformError::Io {
                kind: IoKind::Other,
                message: "test platform".into(),
            })
        }
    }

    impl PlatformFs for CountingPlatform {
        fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
            self.hit()
        }
        fn open_dir(&self, _path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
            self.hit()
        }
        fn lstat(&self, _path: &Path) -> PlatformResult<PlatformMeta> {
            self.hit()
        }
        fn read_at(&self, _path: &Path, _offset: u64, _max: u64) -> PlatformResult<PlatformRead> {
            self.hit()
        }
        fn canonicalize(&self, _path: &Path) -> PlatformResult<PathBuf> {
            self.hit()
        }
    }

    fn abs() -> &'static str {
        if cfg!(windows) { r"C:\a\b" } else { "/a/b" }
    }

    fn path_for(provider: &str) -> VfsPath {
        match VfsPath::new(ProviderId::new(provider), abs()) {
            Ok(p) => p,
            Err(e) => panic!("fixture path rejected: {e}"),
        }
    }

    fn local_fs() -> (LocalFs<CountingPlatform>, Arc<CountingPlatform>) {
        let platform = Arc::new(CountingPlatform::default());
        (
            LocalFs::new(ProviderId::new("local"), Arc::clone(&platform)),
            platform,
        )
    }

    fn assert_foreign_rejected(got: Result<impl std::fmt::Debug>) {
        match got {
            Err(EngineError::InvalidPath { reason, .. }) => {
                assert!(reason.contains("other"), "{reason}");
                assert!(reason.contains("local"), "{reason}");
            }
            other => panic!("expected InvalidPath, got {other:?}"),
        }
    }

    #[test]
    fn local_fs_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<LocalFs<CountingPlatform>>();
        assert_send_sync::<LocalFs>();
        assert_send_sync::<LocalFs<dyn PlatformFs>>();
    }

    #[test]
    fn can_be_used_as_a_boxed_vfs() {
        let (fs, _) = local_fs();
        let boxed: Box<dyn Vfs> = Box::new(fs);
        assert_eq!(boxed.provider_id().as_str(), "local");
    }

    #[test]
    fn works_over_a_dyn_platform() {
        let platform: Arc<dyn PlatformFs> = Arc::new(CountingPlatform::default());
        let fs: LocalFs = LocalFs::new(ProviderId::new("local"), platform);
        assert_eq!(fs.provider_id().as_str(), "local");
    }

    #[test]
    fn new_uses_the_documented_defaults() {
        let (fs, _) = local_fs();
        let c = fs.config();
        assert_eq!(c.default_page_size, 200);
        assert_eq!(c.max_page_size, 1000);
        assert_eq!(c.max_read_bytes, 16 * 1024 * 1024);
        assert_eq!(c.cursor_ttl, Duration::from_secs(60));
        assert_eq!(c.max_open_cursors, 256);
    }

    #[test]
    fn with_config_keeps_the_given_limits() {
        let config = LocalFsConfig {
            default_page_size: 5,
            max_page_size: 10,
            max_read_bytes: 7,
            cursor_ttl: Duration::from_secs(1),
            max_open_cursors: 2,
            watch_debounce_default: Duration::from_millis(50),
            watch_debounce_max: Duration::from_millis(500),
            watch_queue_capacity: 8,
            watch_liveness_interval: Duration::from_millis(250),
            operation_chunk_size: 8192,
            operation_progress_interval: Duration::from_millis(5),
            operation_queue_capacity: 3,
        };
        let fs = LocalFs::with_config(
            ProviderId::new("local"),
            Arc::new(CountingPlatform::default()),
            config.clone(),
        );
        assert_eq!(fs.config(), &config);
    }

    #[tokio::test]
    async fn foreign_path_is_rejected_by_every_path_method_without_platform_calls() {
        let (fs, platform) = local_fs();
        let foreign = path_for("other");

        assert_foreign_rejected(fs.list(&foreign, ListOptions::default()).await);
        assert_foreign_rejected(fs.stat(&foreign).await);
        assert_foreign_rejected(
            fs.read(
                &foreign,
                ReadOptions {
                    offset: 0,
                    max_bytes: 1,
                },
            )
            .await,
        );
        assert_foreign_rejected(fs.watch(&foreign, WatchOptions::default()).await);
        assert_foreign_rejected(fs.restore_from_trash(&foreign).await);
        assert_foreign_rejected(fs.disk_space(&foreign).await);
        assert_eq!(platform.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn own_path_passes_the_scope_check_and_reaches_the_platform() {
        let (fs, platform) = local_fs();
        let own = path_for("local");
        // An own path reaches the platform, which here fails every call.
        assert!(matches!(
            fs.list(&own, ListOptions::default()).await,
            Err(EngineError::Io { .. })
        ));
        assert!(platform.calls.load(Ordering::SeqCst) > 0);
    }

    #[tokio::test]
    async fn disk_space_platform_unsupported_is_prefixed_with_the_method_name() {
        let (fs, _) = local_fs();

        match fs.disk_space(&path_for("local")).await {
            Err(EngineError::Unsupported { operation }) => {
                assert_eq!(operation, "disk_space: disk_space")
            }
            other => panic!("expected prefixed Unsupported, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn restore_from_trash_platform_unsupported_is_prefixed_with_the_method_name() {
        let (fs, _) = local_fs();

        match fs.restore_from_trash(&path_for("local")).await {
            Err(EngineError::Unsupported { operation }) => {
                assert_eq!(operation, "restore_from_trash: restore_from_trash")
            }
            other => panic!("expected prefixed Unsupported, got {other:?}"),
        }
    }

    // ---- roots and watch ----

    /// A platform whose `roots` answers from a script and counts the calls.
    struct RootsPlatform {
        result: PlatformResult<Vec<PlatformRoot>>,
        calls: AtomicUsize,
    }

    impl RootsPlatform {
        fn new(result: PlatformResult<Vec<PlatformRoot>>) -> Self {
            Self {
                result,
                calls: AtomicUsize::new(0),
            }
        }
    }

    impl PlatformFs for RootsPlatform {
        fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.result.clone()
        }
        fn open_dir(&self, _path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
            Err(PlatformError::NotFound)
        }
        fn lstat(&self, _path: &Path) -> PlatformResult<PlatformMeta> {
            Err(PlatformError::NotFound)
        }
        fn read_at(&self, _path: &Path, _offset: u64, _max: u64) -> PlatformResult<PlatformRead> {
            Err(PlatformError::NotFound)
        }
        fn canonicalize(&self, _path: &Path) -> PlatformResult<PathBuf> {
            Err(PlatformError::NotFound)
        }
    }

    fn platform_root(path: &str, label: Option<&str>, kind: engine_core::RootKind) -> PlatformRoot {
        PlatformRoot {
            path: PathBuf::from(path),
            label: label.map(str::to_owned),
            kind,
        }
    }

    /// Two distinct absolute paths for the current OS.
    fn two_paths() -> (&'static str, &'static str) {
        if cfg!(windows) {
            (r"C:\", r"C:\Users\me")
        } else {
            ("/", "/home/me")
        }
    }

    fn roots_fs(result: PlatformResult<Vec<PlatformRoot>>) -> LocalFs<RootsPlatform> {
        LocalFs::new(local(), Arc::new(RootsPlatform::new(result)))
    }

    #[tokio::test]
    async fn roots_returns_both_roots_in_order_with_ids_kinds_and_provider() {
        use engine_core::RootKind;
        let (a, b) = two_paths();
        let fs = roots_fs(Ok(vec![
            platform_root(b, Some("Home"), RootKind::Home),
            platform_root(a, Some("Computer"), RootKind::Filesystem),
        ]));

        let roots = fs.roots().await.unwrap();

        assert_eq!(roots.len(), 2);
        assert_eq!(roots[0].kind, RootKind::Home);
        assert_eq!(roots[1].kind, RootKind::Filesystem);
        assert_eq!(roots[0].display_name, "Home");
        assert_eq!(roots[1].display_name, "Computer");
        for root in &roots {
            assert!(!root.id.as_str().is_empty());
            assert!(root.id.as_str().starts_with("root-"));
            assert_eq!(root.path.provider(), &local());
        }
        assert_eq!(roots[0].path, vfs_path(Path::new(b)));
        assert_eq!(roots[1].path, vfs_path(Path::new(a)));
        assert_ne!(roots[0].id, roots[1].id);
    }

    #[tokio::test]
    async fn roots_id_is_root_prefix_plus_the_identity_hex_of_the_path() {
        use engine_core::RootKind;
        let (a, _) = two_paths();
        let fs = roots_fs(Ok(vec![platform_root(a, None, RootKind::Filesystem)]));

        let roots = fs.roots().await.unwrap();

        let identity = entry_id_for_path(&local(), Path::new(a)).unwrap();
        assert_eq!(roots[0].id.as_str(), format!("root-{}", identity.as_str()));
    }

    #[tokio::test]
    async fn roots_keeps_only_the_first_of_a_duplicated_path() {
        use engine_core::RootKind;
        let (a, b) = two_paths();
        let fs = roots_fs(Ok(vec![
            platform_root(a, Some("first"), RootKind::Filesystem),
            platform_root(b, Some("other"), RootKind::Home),
            platform_root(a, Some("second"), RootKind::Drive),
        ]));

        let roots = fs.roots().await.unwrap();

        assert_eq!(roots.len(), 2);
        assert_eq!(roots[0].display_name, "first");
        assert_eq!(roots[0].kind, RootKind::Filesystem);
        assert_eq!(roots[1].display_name, "other");
    }

    #[tokio::test]
    async fn roots_without_a_label_use_the_path_display_string() {
        use engine_core::RootKind;
        let (a, _) = two_paths();
        let fs = roots_fs(Ok(vec![platform_root(a, None, RootKind::Filesystem)]));

        let roots = fs.roots().await.unwrap();

        assert_eq!(roots[0].display_name, roots[0].path.display());
        assert_eq!(roots[0].display_name, Path::new(a).display().to_string());
    }

    #[tokio::test]
    async fn roots_ids_are_stable_across_two_calls_and_two_providers_of_one_platform() {
        use engine_core::RootKind;
        let (a, b) = two_paths();
        let fs = roots_fs(Ok(vec![
            platform_root(a, None, RootKind::Filesystem),
            platform_root(b, None, RootKind::Home),
        ]));

        let first = fs.roots().await.unwrap();
        let second = fs.roots().await.unwrap();
        assert_eq!(first, second);

        // A fresh provider (as after a restart) derives the same ids.
        let fresh = roots_fs(Ok(vec![
            platform_root(a, None, RootKind::Filesystem),
            platform_root(b, None, RootKind::Home),
        ]));
        assert_eq!(fresh.roots().await.unwrap(), first);
    }

    #[tokio::test]
    async fn roots_with_a_relative_path_is_internal() {
        use engine_core::RootKind;
        let fs = roots_fs(Ok(vec![platform_root(
            "relative/dir",
            None,
            RootKind::Home,
        )]));

        let err = fs.roots().await.unwrap_err();

        assert!(matches!(err, EngineError::Internal { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn roots_platform_failure_is_io_starting_with_roots() {
        // A non-`Io` platform failure has no kind to forward, so it becomes
        // `Other`; an `Io` failure keeps the kind the platform chose. This is
        // the end-to-end path `LocalFs::roots` takes.
        for (err, want) in [
            (PlatformError::NotFound, IoKind::Other),
            (PlatformError::PermissionDenied, IoKind::Other),
            (
                PlatformError::Io {
                    kind: IoKind::DiskFull,
                    message: "no mounts".into(),
                },
                IoKind::DiskFull,
            ),
        ] {
            let fs = roots_fs(Err(err));
            match fs.roots().await {
                Err(EngineError::Io { kind, message }) => {
                    assert!(message.starts_with("roots:"), "{message}");
                    assert_eq!(kind, want, "{message}");
                }
                other => panic!("expected Io, got {other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn roots_with_an_empty_platform_list_is_empty() {
        let fs = roots_fs(Ok(Vec::new()));
        assert_eq!(fs.roots().await.unwrap(), Vec::new());
    }

    /// A platform that answers the opening steps of `watch` and keeps the
    /// default `PlatformFs::watch`, so the placeholder path is observable.
    #[derive(Default)]
    struct WatchlessPlatform {
        calls: AtomicUsize,
    }

    impl PlatformFs for WatchlessPlatform {
        fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
            Err(PlatformError::NotFound)
        }
        fn open_dir(&self, _path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
            Err(PlatformError::NotFound)
        }
        fn lstat(&self, _path: &Path) -> PlatformResult<PlatformMeta> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(PlatformMeta {
                kind: EntryKind::Directory,
                size: None,
                modified: None,
                created: None,
                accessed: None,
                readonly: false,
                hidden: false,
                link_target: None,
                details: Default::default(),
                on_disk_name: None,
            })
        }
        fn read_at(&self, _path: &Path, _offset: u64, _max: u64) -> PlatformResult<PlatformRead> {
            Err(PlatformError::NotFound)
        }
        fn canonicalize(&self, path: &Path) -> PlatformResult<PathBuf> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(path.to_path_buf())
        }
    }

    /// Requirement 3.13: a path in scope with a platform that keeps the
    /// default `watch` reports `Unsupported` with operation exactly `watch`.
    #[tokio::test]
    async fn watch_without_platform_support_is_unsupported_watch() {
        let platform = Arc::new(WatchlessPlatform::default());
        let fs = LocalFs::new(ProviderId::new("local"), Arc::clone(&platform));

        let err = match fs.watch(&path_for("local"), WatchOptions::default()).await {
            Ok(_) => panic!("watch must not return a handle"),
            Err(err) => err,
        };

        assert_eq!(err, EngineError::unsupported("watch"));
        // One `canonicalize` and one `lstat`: the opening steps ran, and the
        // default `watch` body was reached without a platform call of its own.
        assert_eq!(platform.calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn watch_opens_with_canonicalize_then_lstat_then_watch() {
        use crate::testing::{CountingPlatform as RecordingPlatform, FakePlatform, PlatformOp};

        let fake = FakePlatform::builder().dir("a").build();
        let platform = Arc::new(RecordingPlatform::new(fake));
        let fs = LocalFs::new(ProviderId::new("local"), Arc::clone(&platform));
        let dir =
            VfsPath::new(ProviderId::new("local"), FakePlatform::path("a")).expect("fixture path");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let mut handle = fs
                .watch(&dir, WatchOptions::default())
                .await
                .expect("watch must open");
            let ops: Vec<PlatformOp> = platform.calls().into_iter().map(|call| call.op).collect();
            assert_eq!(
                ops,
                [
                    PlatformOp::Canonicalize,
                    PlatformOp::Lstat,
                    PlatformOp::Watch
                ],
                "the open steps must run once each and in this order"
            );
            handle.close();
        });
    }

    #[test]
    fn watch_without_a_runtime_reports_internal() {
        use crate::testing::FakePlatform;
        use std::future::Future;
        use std::task::{Context, Poll, Waker};

        let fs = LocalFs::new(
            ProviderId::new("local"),
            Arc::new(FakePlatform::builder().dir("a").build()),
        );
        let dir =
            VfsPath::new(ProviderId::new("local"), FakePlatform::path("a")).expect("fixture path");
        let mut future = std::pin::pin!(fs.watch(&dir, WatchOptions::default()));
        match future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(Err(EngineError::Internal { message })) => {
                assert!(message.contains("watch"), "{message}");
                assert!(message.contains("no tokio runtime"), "{message}");
            }
            other => panic!("expected a ready Internal, got {other:?}"),
        }
    }

    // ---- stat ----

    use crate::identity::{entry_id, entry_id_for_path};
    use engine_core::EntryKind;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::time::{Duration as StdDuration, UNIX_EPOCH};

    /// A minimal in-memory platform: `lstat` answers from a table,
    /// `canonicalize` answers from an alias table or returns known paths
    /// unchanged, and every call is recorded.
    #[derive(Default)]
    struct MapPlatform {
        metas: HashMap<PathBuf, PlatformMeta>,
        /// Canonical form of a path, where it differs from the path itself.
        canon: HashMap<PathBuf, PathBuf>,
        /// File contents served by `read_at`.
        contents: HashMap<PathBuf, Vec<u8>>,
        /// Extra bytes `read_at` appends to every reply, to model a platform
        /// that breaks the `max_bytes` obligation.
        overshoot: usize,
        calls: Mutex<Vec<(&'static str, PathBuf)>>,
        /// `(offset, max_bytes)` of every `read_at` call.
        reads: Mutex<Vec<(u64, u64)>>,
        /// Capacity answered by `disk_space`; `None` keeps the platform default.
        space: Option<PlatformDiskSpace>,
    }

    impl MapPlatform {
        fn log(&self, op: &'static str, path: &Path) {
            self.calls
                .lock()
                .expect("call log lock")
                .push((op, path.to_path_buf()));
        }

        fn calls(&self) -> Vec<(&'static str, PathBuf)> {
            self.calls.lock().expect("call log lock").clone()
        }
    }

    impl PlatformFs for MapPlatform {
        fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
            self.log("roots", Path::new(""));
            Ok(Vec::new())
        }
        fn open_dir(&self, path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
            self.log("open_dir", path);
            Err(PlatformError::NotDirectory)
        }
        fn lstat(&self, path: &Path) -> PlatformResult<PlatformMeta> {
            self.log("lstat", path);
            self.metas.get(path).cloned().ok_or(PlatformError::NotFound)
        }
        fn read_at(&self, path: &Path, offset: u64, max: u64) -> PlatformResult<PlatformRead> {
            self.log("read_at", path);
            self.reads
                .lock()
                .expect("read log lock")
                .push((offset, max));
            if let Some(meta) = self.metas.get(path)
                && meta.kind == EntryKind::Directory
            {
                return Err(PlatformError::IsDirectory);
            }
            let content = self.contents.get(path).ok_or(PlatformError::NotFound)?;
            let file_size = content.len() as u64;
            let start = usize::try_from(offset).map_or(content.len(), |o| o.min(content.len()));
            let take = usize::try_from(max).unwrap_or(usize::MAX);
            let end = start.saturating_add(take).min(content.len());
            let mut bytes = content[start..end].to_vec();
            bytes.extend(std::iter::repeat_n(0xEE, self.overshoot));
            Ok(PlatformRead { bytes, file_size })
        }
        fn canonicalize(&self, path: &Path) -> PlatformResult<PathBuf> {
            self.log("canonicalize", path);
            if let Some(real) = self.canon.get(path) {
                return Ok(real.clone());
            }
            // A real platform resolves a path through a symlinked parent, so the
            // double does too: an alias directory maps its children as well.
            if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
                && let Some(real_parent) = self.canon.get(parent)
            {
                return Ok(real_parent.join(name));
            }
            if self.metas.contains_key(path) {
                return Ok(path.to_path_buf());
            }
            Err(PlatformError::NotFound)
        }
        fn disk_space(&self, path: &Path) -> PlatformResult<PlatformDiskSpace> {
            self.log("disk_space", path);
            self.space.ok_or(PlatformError::Unsupported {
                operation: "disk_space".into(),
            })
        }
        fn restore_from_trash(&self, path: &Path) -> PlatformResult<()> {
            self.log("restore_from_trash", path);
            Ok(())
        }
    }

    fn root_dir() -> PathBuf {
        // The one definition of the fixture root for the whole crate. The
        // fake asserts the root is absolute (its own history: `C:` without a
        // separator is drive-relative, and `VfsPath` correctly rejected every
        // fixture path built on it), so a future edit fails loudly, on any
        // platform, at the source rather than in sixteen tests.
        crate::testing::FakePlatform::root()
    }

    fn meta(kind: engine_core::EntryKind) -> PlatformMeta {
        PlatformMeta {
            kind,
            size: None,
            modified: None,
            created: None,
            accessed: None,
            readonly: false,
            hidden: false,
            link_target: None,
            details: Default::default(),
            on_disk_name: None,
        }
    }

    fn vfs_path(path: &Path) -> VfsPath {
        match VfsPath::new(ProviderId::new("local"), path) {
            Ok(p) => p,
            Err(e) => panic!("fixture path rejected: {e}"),
        }
    }

    fn fs_over(platform: MapPlatform) -> (LocalFs<MapPlatform>, Arc<MapPlatform>) {
        let platform = Arc::new(platform);
        (
            LocalFs::new(ProviderId::new("local"), Arc::clone(&platform)),
            platform,
        )
    }

    fn local() -> ProviderId {
        ProviderId::new("local")
    }

    #[tokio::test]
    async fn stat_file_reports_metadata_and_a_parent_based_id() {
        let dir = root_dir().join("d");
        let file = dir.join("f.txt");
        let mut platform = MapPlatform::default();
        platform
            .metas
            .insert(dir.clone(), meta(EntryKind::Directory));
        platform.metas.insert(
            file.clone(),
            PlatformMeta {
                size: Some(5),
                modified: Some(UNIX_EPOCH + StdDuration::from_secs(2)),
                readonly: true,
                ..meta(EntryKind::File)
            },
        );
        let (fs, platform) = fs_over(platform);

        let entry = fs.stat(&vfs_path(&file)).await.unwrap();

        assert_eq!(entry.kind, EntryKind::File);
        assert_eq!(entry.size, Some(5));
        assert_eq!(entry.display_name, "f.txt");
        assert_eq!(entry.path, vfs_path(&file));
        assert!(entry.readonly);
        assert_eq!(entry.symlink_target, None);
        assert_eq!(
            entry.modified_at,
            Some(engine_core::Timestamp::from_millis(2000))
        );
        assert_eq!(
            entry.id,
            entry_id(&local(), &dir, OsStr::new("f.txt")).unwrap()
        );
        // `lstat` runs first, then the whole path is canonicalised, because a
        // regular file's identity uses the on-disk spelling of its own name.
        assert_eq!(
            platform.calls(),
            vec![("lstat", file.clone()), ("canonicalize", file)]
        );
    }

    #[tokio::test]
    async fn stat_directory_has_no_size() {
        let dir = root_dir().join("d");
        let mut platform = MapPlatform::default();
        platform
            .metas
            .insert(root_dir(), meta(EntryKind::Directory));
        platform.metas.insert(
            dir.clone(),
            PlatformMeta {
                size: Some(4096),
                ..meta(EntryKind::Directory)
            },
        );
        let (fs, _) = fs_over(platform);

        let entry = fs.stat(&vfs_path(&dir)).await.unwrap();

        assert_eq!(entry.kind, EntryKind::Directory);
        assert_eq!(entry.size, None);
        assert_eq!(entry.display_name, "d");
    }

    #[tokio::test]
    async fn stat_symlink_is_not_followed() {
        let target = root_dir().join("d").join("target.txt");
        let link = root_dir().join("d").join("link");
        let mut platform = MapPlatform::default();
        platform
            .metas
            .insert(root_dir().join("d"), meta(EntryKind::Directory));
        platform.metas.insert(target.clone(), meta(EntryKind::File));
        platform.metas.insert(
            link.clone(),
            PlatformMeta {
                link_target: Some(PathBuf::from("target.txt")),
                details: Default::default(),
                ..meta(EntryKind::Symlink)
            },
        );
        // Canonicalising the link itself would resolve to the target.
        platform.canon.insert(link.clone(), target.clone());
        let (fs, platform) = fs_over(platform);

        let entry = fs.stat(&vfs_path(&link)).await.unwrap();

        assert_eq!(entry.kind, EntryKind::Symlink);
        assert_eq!(entry.symlink_target.as_deref(), Some("target.txt"));
        assert_eq!(entry.size, None);
        let calls = platform.calls();
        assert!(
            calls
                .iter()
                .all(|(op, path)| *op != "read_at" && (*op != "canonicalize" || *path != link)),
            "{calls:?}"
        );
        // The id comes from the link's own name, not from its target.
        let dir = root_dir().join("d");
        assert_eq!(
            entry.id,
            entry_id(&local(), &dir, OsStr::new("link")).unwrap()
        );
        assert_ne!(
            entry.id,
            entry_id(&local(), &dir, OsStr::new("target.txt")).unwrap()
        );
    }

    /// MOR-14 B: when the platform reports the link's stored final component,
    /// `stat` uses it for both identity and display, so a link reached through
    /// another spelling still matches the id `list` derived.
    #[tokio::test]
    async fn stat_of_a_link_prefers_the_stored_name() {
        let dir = root_dir().join("d");
        let typed = dir.join("mylink");
        let mut platform = MapPlatform::default();
        platform
            .metas
            .insert(dir.clone(), meta(EntryKind::Directory));
        platform.metas.insert(
            typed.clone(),
            PlatformMeta {
                link_target: Some(PathBuf::from("target.txt")),
                details: Default::default(),
                on_disk_name: Some(std::ffi::OsString::from("MyLink")),
                ..meta(EntryKind::Symlink)
            },
        );
        let (fs, platform) = fs_over(platform);

        let entry = fs.stat(&vfs_path(&typed)).await.unwrap();

        assert_eq!(entry.display_name, "MyLink");
        assert_eq!(
            entry.id,
            entry_id(&local(), &dir, OsStr::new("MyLink")).unwrap(),
            "identity must use the stored spelling"
        );
        assert_ne!(
            entry.id,
            entry_id(&local(), &dir, OsStr::new("mylink")).unwrap(),
            "the typed spelling must not decide identity when the stored one is known"
        );
        // The link's own path is never canonicalised, only its parent.
        assert!(
            !platform
                .calls()
                .iter()
                .any(|(op, path)| *op == "canonicalize" && *path == typed),
            "canonicalizing the link would follow it"
        );
    }

    #[tokio::test]
    async fn stat_of_a_link_ignores_a_stored_name_that_is_not_a_plain_component() {
        let dir = root_dir().join("d");
        let typed = dir.join("mylink");
        let mut platform = MapPlatform::default();
        platform
            .metas
            .insert(dir.clone(), meta(EntryKind::Directory));
        platform.metas.insert(
            typed.clone(),
            PlatformMeta {
                link_target: Some(PathBuf::from("target.txt")),
                details: Default::default(),
                // A platform must report a name, never a path. If it does not,
                // the engine falls back to the spelling it was given.
                on_disk_name: Some(std::ffi::OsString::from("other/MyLink")),
                ..meta(EntryKind::Symlink)
            },
        );
        let (fs, _) = fs_over(platform);

        let entry = fs.stat(&vfs_path(&typed)).await.unwrap();

        assert_eq!(
            entry.display_name, "mylink",
            "a path-like stored name must not steer identity"
        );
        assert_eq!(
            entry.id,
            entry_id(&local(), &dir, OsStr::new("mylink")).unwrap()
        );
    }

    #[tokio::test]
    async fn stat_through_a_symlinked_parent_shares_the_real_entry_id() {
        let real_dir = root_dir().join("real");
        let alias_dir = root_dir().join("alias");
        let mut platform = MapPlatform::default();
        platform
            .metas
            .insert(real_dir.join("f"), meta(EntryKind::File));
        platform
            .metas
            .insert(alias_dir.join("f"), meta(EntryKind::File));
        platform.canon.insert(alias_dir.clone(), real_dir.clone());
        platform
            .metas
            .insert(real_dir.clone(), meta(EntryKind::Directory));
        let (fs, _) = fs_over(platform);

        let via_alias = fs.stat(&vfs_path(&alias_dir.join("f"))).await.unwrap();
        let via_real = fs.stat(&vfs_path(&real_dir.join("f"))).await.unwrap();

        assert_eq!(via_alias.id, via_real.id);
        // The caller's spelling is kept in `path`.
        assert_eq!(via_alias.path, vfs_path(&alias_dir.join("f")));
    }

    #[tokio::test]
    async fn stat_root_uses_the_path_display_as_display_name() {
        let root = root_dir();
        let mut platform = MapPlatform::default();
        platform
            .metas
            .insert(root.clone(), meta(EntryKind::Directory));
        let (fs, platform) = fs_over(platform);
        let requested = vfs_path(&root);
        assert!(requested.is_root());

        let entry = fs.stat(&requested).await.unwrap();

        assert_eq!(entry.display_name, requested.display());
        assert_eq!(entry.kind, EntryKind::Directory);
        assert_eq!(entry.id, entry_id_for_path(&local(), &root).unwrap());
        assert_eq!(
            platform.calls(),
            vec![("lstat", root.clone()), ("canonicalize", root)]
        );
    }

    #[tokio::test]
    async fn stat_missing_path_is_not_found_for_the_requested_path() {
        let missing = root_dir().join("nope").join("f");
        let (fs, platform) = fs_over(MapPlatform::default());
        let requested = vfs_path(&missing);

        let err = fs.stat(&requested).await.unwrap_err();

        assert_eq!(err, EngineError::NotFound { path: requested });
        // `lstat` failed first, so nothing was canonicalised.
        assert_eq!(platform.calls(), vec![("lstat", missing)]);
    }

    #[tokio::test]
    async fn stat_io_failure_names_the_operation_and_path() {
        // `CountingPlatform` fails every call with `Io`.
        let (fs, _) = local_fs();
        let requested = path_for("local");

        match fs.stat(&requested).await {
            Err(EngineError::Io { message, .. }) => {
                assert!(message.starts_with("stat "), "{message}");
                assert!(message.contains(&requested.display()), "{message}");
            }
            other => panic!("expected Io, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn disk_space_clamps_free_to_the_reported_total() {
        let file = root_dir().join("f");
        // A quota bigger than the volume must not surface an impossible pair.
        let platform = MapPlatform {
            space: Some(PlatformDiskSpace {
                total: 100,
                available: 500,
            }),
            ..MapPlatform::default()
        };
        let (fs, platform) = fs_over(platform);

        let got = fs.disk_space(&vfs_path(&file)).await.unwrap();

        assert_eq!(
            got,
            engine_core::DiskSpace {
                total_bytes: 100,
                free_bytes: 100,
            }
        );
        assert_eq!(platform.calls(), vec![("disk_space", file)]);
    }

    #[tokio::test]
    async fn restore_from_trash_restores_before_stat_and_describes_the_entry() {
        let file = root_dir().join("restored.txt");
        let mut platform = MapPlatform::default();
        platform.metas.insert(
            file.clone(),
            PlatformMeta {
                size: Some(7),
                modified: Some(UNIX_EPOCH + StdDuration::from_secs(3)),
                readonly: true,
                hidden: true,
                ..meta(EntryKind::File)
            },
        );
        let (fs, platform) = fs_over(platform);
        let requested = vfs_path(&file);

        let entry = fs.restore_from_trash(&requested).await.unwrap();

        assert_eq!(entry.path, requested);
        assert_eq!(entry.display_name, "restored.txt");
        assert_eq!(entry.kind, EntryKind::File);
        assert_eq!(entry.size, Some(7));
        assert_eq!(
            entry.modified_at,
            Some(engine_core::Timestamp::from_millis(3000))
        );
        assert!(entry.readonly);
        assert!(entry.hidden);
        assert_eq!(
            entry.id,
            entry_id(&local(), &root_dir(), OsStr::new("restored.txt")).unwrap()
        );
        // The restore is logged before the `lstat` that builds the entry: the
        // description reads the entry as it is after restoring.
        assert_eq!(
            platform.calls(),
            vec![
                ("restore_from_trash", file.clone()),
                ("lstat", file.clone()),
                ("canonicalize", file),
            ]
        );
    }

    // ---- read ----

    const EIGHT: &[u8] = b"01234567";

    /// A platform holding one 8-byte file `f` and one directory `d`.
    fn read_fixture() -> (PathBuf, PathBuf, MapPlatform) {
        let file = root_dir().join("f");
        let dir = root_dir().join("d");
        let mut platform = MapPlatform::default();
        platform.metas.insert(
            file.clone(),
            PlatformMeta {
                size: Some(8),
                ..meta(EntryKind::File)
            },
        );
        platform
            .metas
            .insert(dir.clone(), meta(EntryKind::Directory));
        platform.contents.insert(file.clone(), EIGHT.to_vec());
        (file, dir, platform)
    }

    async fn read_of(
        fs: &LocalFs<MapPlatform>,
        path: &Path,
        offset: u64,
        max: u64,
    ) -> Result<FileReadResult> {
        fs.read(
            &vfs_path(path),
            ReadOptions {
                offset,
                max_bytes: max,
            },
        )
        .await
    }

    fn result(bytes: &[u8], eof: bool) -> FileReadResult {
        FileReadResult {
            bytes: bytes.to_vec(),
            eof,
        }
    }

    #[tokio::test]
    async fn read_middle_of_an_eight_byte_file_is_not_eof() {
        let (file, _, platform) = read_fixture();
        let (fs, platform) = fs_over(platform);

        let got = read_of(&fs, &file, 4, 2).await.unwrap();

        assert_eq!(got, result(b"45", false));
        assert_eq!(*platform.reads.lock().unwrap(), vec![(4, 2)]);
    }

    #[tokio::test]
    async fn read_reaching_the_end_is_eof() {
        let (file, _, platform) = read_fixture();
        let (fs, _) = fs_over(platform);

        assert_eq!(
            read_of(&fs, &file, 6, 100).await.unwrap(),
            result(b"67", true)
        );
    }

    #[tokio::test]
    async fn read_exactly_to_the_end_is_eof() {
        let (file, _, platform) = read_fixture();
        let (fs, _) = fs_over(platform);

        assert_eq!(
            read_of(&fs, &file, 6, 2).await.unwrap(),
            result(b"67", true)
        );
    }

    #[tokio::test]
    async fn read_at_the_end_is_empty_and_eof() {
        let (file, _, platform) = read_fixture();
        let (fs, _) = fs_over(platform);

        assert_eq!(
            read_of(&fs, &file, 8, 100).await.unwrap(),
            result(b"", true)
        );
        // AC-5 spells this read as `offset: 8` with no `max_bytes`.
        assert_eq!(read_of(&fs, &file, 8, 0).await.unwrap(), result(b"", true));
    }

    #[tokio::test]
    async fn read_past_the_end_is_empty_and_eof_without_error() {
        let (file, _, platform) = read_fixture();
        let (fs, _) = fs_over(platform);

        assert_eq!(read_of(&fs, &file, 9, 4).await.unwrap(), result(b"", true));
        assert_eq!(
            read_of(&fs, &file, u64::MAX, u64::MAX).await.unwrap(),
            result(b"", true)
        );
    }

    #[tokio::test]
    async fn read_zero_bytes_probes_eof_on_a_file() {
        let (file, _, platform) = read_fixture();
        let (fs, platform) = fs_over(platform);

        assert_eq!(read_of(&fs, &file, 0, 0).await.unwrap(), result(b"", false));
        assert_eq!(read_of(&fs, &file, 7, 0).await.unwrap(), result(b"", false));
        assert_eq!(read_of(&fs, &file, 8, 0).await.unwrap(), result(b"", true));
        assert_eq!(read_of(&fs, &file, 20, 0).await.unwrap(), result(b"", true));
        // The probe still reaches the platform.
        assert_eq!(platform.reads.lock().unwrap().len(), 4);
    }

    #[tokio::test]
    async fn read_zero_bytes_on_a_missing_path_is_not_found() {
        let (_, _, platform) = read_fixture();
        let (fs, _) = fs_over(platform);
        let missing = root_dir().join("missing");

        assert_eq!(
            read_of(&fs, &missing, 0, 0).await.unwrap_err(),
            EngineError::NotFound {
                path: vfs_path(&missing)
            }
        );
    }

    #[tokio::test]
    async fn read_zero_bytes_on_a_directory_is_is_directory() {
        let (_, dir, platform) = read_fixture();
        let (fs, _) = fs_over(platform);

        assert_eq!(
            read_of(&fs, &dir, 0, 0).await.unwrap_err(),
            EngineError::IsDirectory {
                path: vfs_path(&dir)
            }
        );
        assert_eq!(
            read_of(&fs, &dir, 0, 10).await.unwrap_err(),
            EngineError::IsDirectory {
                path: vfs_path(&dir)
            }
        );
    }

    #[tokio::test]
    async fn read_clamps_to_max_read_bytes_and_leaves_eof_false() {
        let (file, _, platform) = read_fixture();
        let platform = Arc::new(platform);
        let fs = LocalFs::with_config(
            local(),
            Arc::clone(&platform),
            LocalFsConfig {
                max_read_bytes: 3,
                ..LocalFsConfig::default()
            },
        );

        let first = read_of(&fs, &file, 0, 100).await.unwrap();
        assert_eq!(first, result(b"012", false));
        // The caller continues from the new offset.
        let last = read_of(&fs, &file, 6, u64::MAX).await.unwrap();
        assert_eq!(last, result(b"67", true));
        // A request below the cap is passed through unchanged.
        read_of(&fs, &file, 1, 2).await.unwrap();
        assert_eq!(
            *platform.reads.lock().unwrap(),
            vec![(0, 3), (6, 3), (1, 2)]
        );
    }

    #[tokio::test]
    async fn read_more_bytes_than_requested_is_internal() {
        let (file, _, mut platform) = read_fixture();
        platform.overshoot = 1;
        let (fs, _) = fs_over(platform);

        match read_of(&fs, &file, 0, 2).await {
            Err(EngineError::Internal { message }) => {
                assert!(message.starts_with("read "), "{message}");
            }
            other => panic!("expected Internal, got {other:?}"),
        }
        // The probe obligation holds too: any byte is too many for `max: 0`.
        assert!(matches!(
            read_of(&fs, &file, 0, 0).await,
            Err(EngineError::Internal { .. })
        ));
    }
}

#[cfg(test)]
mod list_tests {
    use super::*;
    use crate::spi::{
        DirCursor, PlatformEntry, PlatformMeta, PlatformRead, PlatformResult, PlatformRoot,
    };
    use engine_core::{EntryKind, IoKind};
    use std::collections::{HashMap, HashSet, VecDeque};
    use std::ffi::OsString;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Counters shared between the platform and the cursors it hands out.
    #[derive(Default)]
    struct Shared {
        /// `DirCursor` drops.
        drops: AtomicUsize,
        open_dir_calls: AtomicUsize,
        canonicalize_calls: AtomicUsize,
        /// Number of `next_batch` calls so far.
        batch_calls: AtomicUsize,
        /// `max` argument of every `next_batch` call.
        requests: Mutex<Vec<usize>>,
        /// Path of every `lstat` call.
        lstats: Mutex<Vec<PathBuf>>,
    }

    /// A minimal in-memory platform for `list`: directories hold a fixed entry
    /// sequence that is replayed in order, in batches of at most `batch`.
    struct ListPlatform {
        dirs: HashMap<PathBuf, Vec<PlatformEntry>>,
        files: HashSet<PathBuf>,
        /// Answers for `lstat`, for entries listed without metadata.
        metas: HashMap<PathBuf, PlatformMeta>,
        lstat_errors: HashMap<PathBuf, PlatformError>,
        /// Canonical form of a directory where it differs from itself.
        canon: HashMap<PathBuf, PathBuf>,
        /// The platform's own cap per `next_batch` call.
        batch: usize,
        /// The zero-based `next_batch` call that fails with `Io`.
        fail_batch_at: Option<usize>,
        shared: Arc<Shared>,
    }

    impl ListPlatform {
        fn new() -> Self {
            Self {
                dirs: HashMap::new(),
                files: HashSet::new(),
                metas: HashMap::new(),
                lstat_errors: HashMap::new(),
                canon: HashMap::new(),
                batch: 1000,
                fail_batch_at: None,
                shared: Arc::new(Shared::default()),
            }
        }

        fn with_dir(mut self, dir: &Path, entries: Vec<PlatformEntry>) -> Self {
            self.dirs.insert(dir.to_path_buf(), entries);
            self
        }
    }

    struct ListCursor {
        entries: VecDeque<PlatformEntry>,
        batch: usize,
        fail_at: Option<usize>,
        shared: Arc<Shared>,
    }

    impl DirCursor for ListCursor {
        fn next_batch(&mut self, max: usize) -> PlatformResult<Vec<PlatformEntry>> {
            let call = self.shared.batch_calls.fetch_add(1, Ordering::SeqCst);
            self.shared
                .requests
                .lock()
                .expect("requests lock")
                .push(max);
            if self.fail_at == Some(call) {
                return Err(PlatformError::Io {
                    kind: IoKind::Other,
                    message: "batch failed".into(),
                });
            }
            let take = max.min(self.batch).min(self.entries.len());
            Ok(self.entries.drain(..take).collect())
        }
    }

    impl Drop for ListCursor {
        fn drop(&mut self) {
            self.shared.drops.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl PlatformFs for ListPlatform {
        fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
            Ok(Vec::new())
        }
        fn open_dir(&self, path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
            self.shared.open_dir_calls.fetch_add(1, Ordering::SeqCst);
            if self.files.contains(path) {
                return Err(PlatformError::NotDirectory);
            }
            let real = self.canon.get(path).map_or(path, PathBuf::as_path);
            let entries = self.dirs.get(real).ok_or(PlatformError::NotFound)?;
            Ok(Box::new(ListCursor {
                entries: entries.iter().cloned().collect(),
                batch: self.batch,
                fail_at: self.fail_batch_at,
                shared: Arc::clone(&self.shared),
            }))
        }
        fn lstat(&self, path: &Path) -> PlatformResult<PlatformMeta> {
            self.shared
                .lstats
                .lock()
                .expect("lstats lock")
                .push(path.to_path_buf());
            if let Some(err) = self.lstat_errors.get(path) {
                return Err(err.clone());
            }
            self.metas.get(path).cloned().ok_or(PlatformError::NotFound)
        }
        fn read_at(&self, _path: &Path, _offset: u64, _max: u64) -> PlatformResult<PlatformRead> {
            Err(PlatformError::NotFound)
        }
        fn canonicalize(&self, path: &Path) -> PlatformResult<PathBuf> {
            self.shared
                .canonicalize_calls
                .fetch_add(1, Ordering::SeqCst);
            if let Some(real) = self.canon.get(path) {
                return Ok(real.clone());
            }
            if self.dirs.contains_key(path) || self.files.contains(path) {
                return Ok(path.to_path_buf());
            }
            Err(PlatformError::NotFound)
        }
    }

    fn root_dir() -> PathBuf {
        PathBuf::from(if cfg!(windows) { r"C:\" } else { "/" })
    }

    fn dir_path() -> PathBuf {
        root_dir().join("d")
    }

    fn vfs(path: &Path) -> VfsPath {
        match VfsPath::new(ProviderId::new("local"), path) {
            Ok(p) => p,
            Err(e) => panic!("fixture path rejected: {e}"),
        }
    }

    fn meta(hidden: bool) -> PlatformMeta {
        PlatformMeta {
            kind: EntryKind::File,
            size: Some(1),
            modified: None,
            created: None,
            accessed: None,
            readonly: false,
            hidden,
            link_target: None,
            details: Default::default(),
            on_disk_name: None,
        }
    }

    fn entry(name: &str, hidden: bool) -> PlatformEntry {
        PlatformEntry {
            name: OsString::from(name),
            meta: Some(meta(hidden)),
        }
    }

    fn name_of(i: usize) -> String {
        format!("e{i:04}")
    }

    /// `n` entries named `e0000..`, where every `hide_every`-th (odd index
    /// when 2) is hidden. `0` hides nothing.
    fn entries(n: usize, hide_every: usize) -> Vec<PlatformEntry> {
        (0..n)
            .map(|i| {
                entry(
                    &name_of(i),
                    hide_every != 0 && i % hide_every == 1 % hide_every,
                )
            })
            .collect()
    }

    fn fs_with(
        platform: ListPlatform,
        config: LocalFsConfig,
    ) -> (LocalFs<ListPlatform>, Arc<Shared>) {
        let shared = Arc::clone(&platform.shared);
        (
            LocalFs::with_config(ProviderId::new("local"), Arc::new(platform), config),
            shared,
        )
    }

    fn fs_of(n: usize) -> (LocalFs<ListPlatform>, Arc<Shared>) {
        let platform = ListPlatform::new().with_dir(&dir_path(), entries(n, 0));
        fs_with(platform, LocalFsConfig::default())
    }

    fn options(limit: Option<u32>, hidden: bool, cursor: Option<String>) -> ListOptions {
        ListOptions {
            include_hidden: hidden,
            follow_symlinks: false,
            cursor,
            limit,
        }
    }

    async fn list_page(
        fs: &LocalFs<ListPlatform>,
        limit: Option<u32>,
        hidden: bool,
        cursor: Option<String>,
    ) -> Result<DirectoryPage> {
        fs.list(&vfs(&dir_path()), options(limit, hidden, cursor))
            .await
    }

    /// Pages to exhaustion with a fixed limit.
    async fn all_pages(
        fs: &LocalFs<ListPlatform>,
        limit: Option<u32>,
        hidden: bool,
    ) -> Vec<DirectoryPage> {
        let mut pages = Vec::new();
        let mut cursor = None;
        loop {
            let page = list_page(fs, limit, hidden, cursor).await.unwrap();
            cursor = page.next_cursor.clone();
            pages.push(page);
            if cursor.is_none() {
                return pages;
            }
            assert!(pages.len() < 100, "listing does not terminate");
        }
    }

    fn names(page: &DirectoryPage) -> Vec<String> {
        page.entries
            .iter()
            .map(|e| e.display_name.clone())
            .collect()
    }

    fn sizes(pages: &[DirectoryPage]) -> Vec<usize> {
        pages.iter().map(|p| p.entries.len()).collect()
    }

    fn cursors_flags(pages: &[DirectoryPage]) -> Vec<bool> {
        pages.iter().map(|p| p.next_cursor.is_some()).collect()
    }

    #[tokio::test]
    async fn pages_250_entries_as_100_100_50() {
        let (fs, shared) = fs_of(250);

        let pages = all_pages(&fs, Some(100), false).await;

        assert_eq!(sizes(&pages), vec![100, 100, 50]);
        assert_eq!(cursors_flags(&pages), vec![true, true, false]);
        let joined: Vec<String> = pages.iter().flat_map(names).collect();
        assert_eq!(joined, (0..250).map(name_of).collect::<Vec<_>>());
        assert_eq!(pages[0].path, vfs(&dir_path()));
        // The platform cursor closes when the last page is returned.
        assert_eq!(shared.drops.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn pages_200_entries_as_exactly_two_pages() {
        let (fs, shared) = fs_of(200);

        let pages = all_pages(&fs, Some(100), false).await;

        assert_eq!(sizes(&pages), vec![100, 100]);
        assert_eq!(cursors_flags(&pages), vec![true, false]);
        assert_eq!(shared.drops.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn parked_cursor_stays_open_until_the_last_page() {
        let (fs, shared) = fs_of(250);

        let first = list_page(&fs, Some(100), false, None).await.unwrap();

        assert!(first.next_cursor.is_some());
        assert_eq!(shared.open_dir_calls.load(Ordering::SeqCst), 1);
        assert_eq!(shared.drops.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn empty_directory_is_one_empty_page_without_a_cursor() {
        let (fs, shared) = fs_of(0);

        let pages = all_pages(&fs, None, false).await;

        assert_eq!(sizes(&pages), vec![0]);
        assert_eq!(cursors_flags(&pages), vec![false]);
        assert_eq!(shared.drops.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn default_limit_applies_when_none_is_given() {
        let (fs, _) = fs_of(250);

        let pages = all_pages(&fs, None, false).await;

        assert_eq!(sizes(&pages), vec![200, 50]);
    }

    #[tokio::test]
    async fn hidden_entries_are_filtered_before_paging() {
        let platform = ListPlatform::new().with_dir(&dir_path(), entries(150, 2));
        let (fs, _) = fs_with(platform, LocalFsConfig::default());

        let first = list_page(&fs, Some(10), false, None).await.unwrap();
        assert_eq!(first.entries.len(), 10);
        assert!(first.entries.iter().all(|e| !e.hidden));
        assert!(first.next_cursor.is_some());

        let pages = all_pages(&fs, Some(10), false).await;
        let mut expected = vec![10; 7];
        expected.push(5);
        assert_eq!(sizes(&pages), expected);
        let joined: Vec<String> = pages.iter().flat_map(names).collect();
        let visible: Vec<String> = (0..150).filter(|i| i % 2 == 0).map(name_of).collect();
        assert_eq!(joined, visible);
    }

    #[tokio::test]
    async fn include_hidden_returns_hidden_entries_flagged() {
        let platform = ListPlatform::new().with_dir(&dir_path(), entries(150, 2));
        let (fs, _) = fs_with(platform, LocalFsConfig::default());

        let pages = all_pages(&fs, Some(100), true).await;

        assert_eq!(sizes(&pages), vec![100, 50]);
        let all: Vec<&Entry> = pages.iter().flat_map(|p| p.entries.iter()).collect();
        assert_eq!(all.iter().filter(|e| e.hidden).count(), 75);
    }

    #[tokio::test]
    async fn hidden_comes_from_meta_not_from_the_name() {
        let platform = ListPlatform::new().with_dir(
            &dir_path(),
            vec![entry(".dotfile", false), entry("plain", true)],
        );
        let (fs, _) = fs_with(platform, LocalFsConfig::default());

        let page = list_page(&fs, None, false, None).await.unwrap();

        assert_eq!(names(&page), vec![".dotfile".to_string()]);
    }

    #[tokio::test]
    async fn limit_zero_is_treated_as_one() {
        let (fs, _) = fs_of(3);

        let pages = all_pages(&fs, Some(0), false).await;

        assert_eq!(sizes(&pages), vec![1, 1, 1]);
        assert_eq!(cursors_flags(&pages), vec![true, true, false]);
    }

    #[tokio::test]
    async fn limit_above_the_maximum_uses_the_maximum() {
        let platform = ListPlatform::new().with_dir(&dir_path(), entries(120, 0));
        let (fs, _) = fs_with(
            platform,
            LocalFsConfig {
                max_page_size: 50,
                ..LocalFsConfig::default()
            },
        );

        let pages = all_pages(&fs, Some(10_000), false).await;

        assert_eq!(sizes(&pages), vec![50, 50, 20]);
    }

    #[tokio::test]
    async fn changing_limit_mid_listing_continues_the_same_listing() {
        let (fs, _) = fs_of(100);
        let mut seen = Vec::new();
        let mut page_sizes = Vec::new();
        let mut cursor = None;
        for limit in [10, 30, 5, 1, 500] {
            let page = list_page(&fs, Some(limit), false, cursor).await.unwrap();
            page_sizes.push(page.entries.len());
            seen.extend(names(&page));
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }

        assert_eq!(page_sizes, vec![10, 30, 5, 1, 54]);
        assert_eq!(seen, (0..100).map(name_of).collect::<Vec<_>>());
        assert!(cursor.is_none());
    }

    #[tokio::test]
    async fn list_of_a_file_is_not_directory() {
        let file = root_dir().join("f");
        let mut platform = ListPlatform::new();
        platform.files.insert(file.clone());
        let (fs, shared) = fs_with(platform, LocalFsConfig::default());

        let err = fs
            .list(&vfs(&file), ListOptions::default())
            .await
            .unwrap_err();

        assert_eq!(err, EngineError::NotDirectory { path: vfs(&file) });
        assert_eq!(shared.drops.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn list_of_a_missing_directory_is_not_found() {
        let (fs, _) = fs_of(1);
        let missing = root_dir().join("missing");

        let err = fs
            .list(&vfs(&missing), ListOptions::default())
            .await
            .unwrap_err();

        assert_eq!(
            err,
            EngineError::NotFound {
                path: vfs(&missing)
            }
        );
    }

    #[tokio::test]
    async fn entries_keep_the_platform_order_and_are_not_sorted() {
        let platform = ListPlatform::new().with_dir(
            &dir_path(),
            vec![
                entry("zeta", false),
                entry("alpha", false),
                entry("Mid", false),
            ],
        );
        let (fs, _) = fs_with(platform, LocalFsConfig::default());

        let page = list_page(&fs, None, false, None).await.unwrap();

        assert_eq!(names(&page), vec!["zeta", "alpha", "Mid"]);
    }

    #[tokio::test]
    async fn follow_symlinks_is_unsupported_and_never_reaches_the_platform() {
        let (fs, shared) = fs_of(3);
        let opts = ListOptions {
            follow_symlinks: true,
            ..ListOptions::default()
        };

        let err = fs.list(&vfs(&dir_path()), opts).await.unwrap_err();

        assert_eq!(err, EngineError::unsupported("list.follow_symlinks"));
        assert_eq!(shared.open_dir_calls.load(Ordering::SeqCst), 0);
        assert_eq!(shared.canonicalize_calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn dot_entries_are_skipped_defensively() {
        let platform = ListPlatform::new().with_dir(
            &dir_path(),
            vec![entry(".", false), entry("..", false), entry("a", false)],
        );
        let (fs, _) = fs_with(platform, LocalFsConfig::default());

        let page = list_page(&fs, None, false, None).await.unwrap();

        assert_eq!(names(&page), vec!["a"]);
    }

    #[tokio::test]
    async fn entry_name_with_a_separator_is_internal_and_closes_the_cursor() {
        let platform = ListPlatform::new().with_dir(&dir_path(), vec![entry("a/b", false)]);
        let (fs, shared) = fs_with(platform, LocalFsConfig::default());

        let err = list_page(&fs, None, false, None).await.unwrap_err();

        assert!(matches!(err, EngineError::Internal { .. }), "{err:?}");
        assert_eq!(shared.drops.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn missing_meta_costs_one_lstat_and_a_vanished_entry_is_skipped() {
        let dir = dir_path();
        let bare = |name: &str| PlatformEntry {
            name: OsString::from(name),
            meta: None,
        };
        let mut platform = ListPlatform::new().with_dir(
            &dir,
            vec![
                bare("kept"),
                bare("gone"),
                bare("secret"),
                entry("inline", false),
            ],
        );
        platform.metas.insert(dir.join("kept"), meta(false));
        platform.metas.insert(dir.join("secret"), meta(true));
        let (fs, shared) = fs_with(platform, LocalFsConfig::default());

        let page = list_page(&fs, None, false, None).await.unwrap();

        assert_eq!(names(&page), vec!["kept", "inline"]);
        let lstats = shared.lstats.lock().unwrap().clone();
        assert_eq!(
            lstats,
            vec![dir.join("kept"), dir.join("gone"), dir.join("secret")]
        );
    }

    #[tokio::test]
    async fn lstat_failure_other_than_not_found_fails_and_drops_the_cursor() {
        let dir = dir_path();
        let bare = PlatformEntry {
            name: OsString::from("locked"),
            meta: None,
        };
        let mut platform = ListPlatform::new().with_dir(&dir, vec![entry("a", false), bare]);
        platform
            .lstat_errors
            .insert(dir.join("locked"), PlatformError::PermissionDenied);
        let (fs, shared) = fs_with(platform, LocalFsConfig::default());

        let err = list_page(&fs, None, false, None).await.unwrap_err();

        assert_eq!(
            err,
            EngineError::PermissionDenied {
                path: vfs(&dir.join("locked"))
            }
        );
        assert_eq!(shared.drops.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn batch_failure_while_resuming_drops_the_cursor_and_the_token() {
        let mut platform = ListPlatform::new().with_dir(&dir_path(), entries(250, 0));
        platform.fail_batch_at = Some(1);
        let (fs, shared) = fs_with(platform, LocalFsConfig::default());

        let first = list_page(&fs, Some(100), false, None).await.unwrap();
        let token = first.next_cursor.expect("more pages");
        let err = list_page(&fs, Some(100), false, Some(token.clone()))
            .await
            .unwrap_err();

        assert!(matches!(err, EngineError::Io { .. }), "{err:?}");
        assert_eq!(shared.drops.load(Ordering::SeqCst), 1);
        let again = list_page(&fs, Some(100), false, Some(token))
            .await
            .unwrap_err();
        assert!(
            matches!(again, EngineError::InvalidPath { .. }),
            "{again:?}"
        );
    }

    #[tokio::test]
    async fn a_token_is_single_use_and_each_page_carries_a_new_one() {
        let (fs, _) = fs_of(250);
        let first = list_page(&fs, Some(100), false, None).await.unwrap();
        let token = first.next_cursor.expect("more pages");

        let second = list_page(&fs, Some(100), false, Some(token.clone()))
            .await
            .unwrap();
        assert_ne!(second.next_cursor, Some(token.clone()));

        match list_page(&fs, Some(100), false, Some(token)).await {
            Err(EngineError::InvalidPath { reason, .. }) => {
                assert_eq!(reason, "unknown or expired cursor");
            }
            other => panic!("expected InvalidPath, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn resuming_with_a_different_include_hidden_is_rejected_and_closes_the_cursor() {
        let (fs, shared) = fs_of(250);
        let first = list_page(&fs, Some(100), false, None).await.unwrap();
        let token = first.next_cursor.expect("more pages");

        match list_page(&fs, Some(100), true, Some(token)).await {
            Err(EngineError::InvalidPath { reason, .. }) => {
                assert_eq!(reason, "cursor belongs to a different listing");
            }
            other => panic!("expected InvalidPath, got {other:?}"),
        }
        assert_eq!(shared.drops.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn the_directory_is_canonicalised_once_per_listing() {
        let (fs, shared) = fs_of(250);

        all_pages(&fs, Some(100), false).await;

        assert_eq!(shared.canonicalize_calls.load(Ordering::SeqCst), 1);
        assert_eq!(shared.open_dir_calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn entry_paths_keep_the_callers_spelling_and_ids_use_the_canonical_parent() {
        let real = root_dir().join("real");
        let alias = root_dir().join("alias");
        let mut platform = ListPlatform::new().with_dir(&real, vec![entry("f", false)]);
        platform.canon.insert(alias.clone(), real.clone());
        let (fs, _) = fs_with(platform, LocalFsConfig::default());

        let via_alias = fs.list(&vfs(&alias), ListOptions::default()).await.unwrap();
        let via_real = fs.list(&vfs(&real), ListOptions::default()).await.unwrap();

        assert_eq!(via_alias.entries[0].path, vfs(&alias.join("f")));
        assert_eq!(via_real.entries[0].path, vfs(&real.join("f")));
        assert_eq!(via_alias.entries[0].id, via_real.entries[0].id);
        assert_eq!(
            via_real.entries[0].id,
            entry_id(&ProviderId::new("local"), &real, OsStr::new("f")).unwrap()
        );
    }

    #[tokio::test]
    async fn batch_size_is_clamped_between_64_and_the_maximum_page_size() {
        // Small page: still asks for 64 at a time.
        let (fs, shared) = fs_of(1000);
        list_page(&fs, Some(10), false, None).await.unwrap();
        assert_eq!(shared.requests.lock().unwrap().first(), Some(&64));

        // Large page: capped at `max_page_size`.
        let platform = ListPlatform::new().with_dir(&dir_path(), entries(500, 0));
        let (fs, shared) = fs_with(
            platform,
            LocalFsConfig {
                max_page_size: 100,
                ..LocalFsConfig::default()
            },
        );
        list_page(&fs, Some(100), false, None).await.unwrap();
        assert_eq!(shared.requests.lock().unwrap().first(), Some(&100));
    }

    #[tokio::test]
    async fn a_max_page_size_below_the_minimum_batch_does_not_panic() {
        let platform = ListPlatform::new().with_dir(&dir_path(), entries(25, 0));
        let (fs, shared) = fs_with(
            platform,
            LocalFsConfig {
                max_page_size: 10,
                ..LocalFsConfig::default()
            },
        );

        let pages = all_pages(&fs, Some(5), false).await;

        assert_eq!(sizes(&pages), vec![5, 5, 5, 5, 5]);
        assert!(shared.requests.lock().unwrap().iter().all(|&r| r <= 10));
    }

    #[tokio::test]
    async fn small_platform_batches_do_not_lose_or_duplicate_entries() {
        let mut platform = ListPlatform::new().with_dir(&dir_path(), entries(250, 3));
        platform.batch = 7;
        let (fs, _) = fs_with(platform, LocalFsConfig::default());

        let pages = all_pages(&fs, Some(20), false).await;

        let joined: Vec<String> = pages.iter().flat_map(names).collect();
        let visible: Vec<String> = (0..250).filter(|i| i % 3 != 1).map(name_of).collect();
        assert_eq!(joined, visible);
        let (last, full) = pages.split_last().expect("at least one page");
        assert!(full.iter().all(|p| p.entries.len() == 20));
        assert!(!last.entries.is_empty() && last.next_cursor.is_none());
    }
}
