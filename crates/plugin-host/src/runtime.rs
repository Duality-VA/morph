//! The runtime handle: discovery, worker lifecycle, requests, and diagnostics.
//!
//! Why this file exists: callers need one owned handle that starts, tracks, reloads and shuts down every plugin.

use std::any::Any;
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::diagnostics::{Diagnostic, DiagnosticStore, Severity};
use crate::discovery::{PreparedPlugin, discover};
use crate::error::RuntimeError;
use crate::location::LocationEvent;
use crate::manifest::{Manifest, PluginId};
use crate::protocol::{Envelope, Message, Request, Response, Seq};
use crate::view::ViewInfo;
use crate::worker::{self, SpawnOptions};

/// The receiver half of the response channel.
pub type Responses = UnboundedReceiver<Response>;

/// One plugin's load state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadStatus {
    /// A load or reload is in flight.
    Loading,
    /// The entry script returned a table.
    Loaded,
    /// Loading failed; `Reload` may retry.
    Failed {
        /// Why it failed.
        reason: String,
    },
    /// The worker has stopped.
    Stopped,
}

/// The Vfs and async runtime that serve `fs.*` (requirement 15.1).
#[derive(Clone)]
pub struct FsAccess {
    /// The Caller-supplied filesystem.
    pub vfs: Arc<dyn engine_core::Vfs>,
    /// The async runtime the Vfs calls run on.
    pub handle: tokio::runtime::Handle,
}

/// What one Session_Id names, read without a filesystem call.
///
/// The Shell builds a thumbnail key and a `file` column from this, so the
/// facts a listing already has travel with the id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedId {
    /// The entry's path.
    pub path: engine_core::VfsPath,
    /// The engine entry id.
    pub entry: engine_core::EntryId,
    /// The engine kind.
    pub kind: engine_core::EntryKind,
    /// The file size in bytes, for a file.
    pub bytes: Option<u64>,
    /// The modification time in epoch milliseconds.
    pub modified: Option<i64>,
    /// The display name.
    pub name: String,
}

/// What an application can be started on: a listed file or folder, or the open
/// folder itself.
#[derive(Debug, Clone)]
pub struct OpenTarget {
    /// The path the application is given.
    pub path: engine_core::VfsPath,
    /// The engine kind; the open folder is a directory.
    pub kind: engine_core::EntryKind,
    /// The display name.
    pub name: String,
}

impl std::fmt::Debug for FsAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FsAccess")
            .field("provider", self.vfs.provider_id())
            .finish()
    }
}

/// How the runtime is configured.
#[derive(Clone, Default)]
pub struct RuntimeConfig {
    /// Ordered plugin roots; earlier roots win on duplicate ids.
    pub plugin_roots: Vec<PathBuf>,
    /// The User_Plugin_Directory, when the Shell has one (Requirement 12.8).
    pub user_root: Option<PathBuf>,
    /// Filesystem access for `fs.*`; `None` makes every call return `Unsupported`.
    pub fs: Option<FsAccess>,
    /// The zone `fmt.date` formats in. `None` means UTC.
    pub zone: Option<Arc<dyn view_model::format::ZoneOffsets + Send + Sync>>,
    /// Installs `__test` in the sandbox. Exists only with the `test-hooks` feature.
    #[cfg(feature = "test-hooks")]
    pub test_hooks: bool,
    /// Faults injected for tests, keyed by plugin id. Only with `test-hooks`.
    #[cfg(feature = "test-hooks")]
    pub test_faults: BTreeMap<String, TestFault>,
    /// Overrides the Data entry cap for tests. Only with `test-hooks`.
    #[cfg(feature = "test-hooks")]
    pub test_data_entry_cap: Option<usize>,
    /// Overrides the 5,000 `run` calls one Location_Session may make. Only
    /// with `test-hooks`.
    #[cfg(feature = "test-hooks")]
    pub test_scrape_run_limit: Option<u32>,
    /// Overrides the 100 ms render spacing. Only with `test-hooks`.
    #[cfg(feature = "test-hooks")]
    pub test_render_spacing: Option<std::time::Duration>,
    /// Multiplies every Phase's wall-clock limit. Only with `test-hooks`.
    ///
    /// A test that does real work under a Phase budget is otherwise racing a
    /// bound meant for release builds: building 5,000 nodes fills 33 ms of the
    /// 50 ms `render` budget in a debug build, so a loaded machine rejects the
    /// call by time before the definition budget can reject it.
    #[cfg(feature = "test-hooks")]
    pub test_wall_clock_scale: Option<u32>,
}

impl std::fmt::Debug for RuntimeConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RuntimeConfig")
            .field("plugin_roots", &self.plugin_roots)
            .field("fs", &self.fs)
            .field("zone", &self.zone.is_some())
            .finish()
    }
}

/// A fault injected into a worker for tests. Only with `test-hooks`.
#[cfg(feature = "test-hooks")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestFault {
    /// Panic before the request loop, outside the per-request boundary.
    PanicBeforeLoop,
    /// Return from the worker before answering `Load`.
    ExitBeforeLoop,
}

/// What the runtime knows about one plugin.
#[derive(Clone, Debug)]
pub struct PluginInfo {
    /// The validated id.
    pub id: PluginId,
    /// The validated manifest.
    pub manifest: Manifest,
    /// The plugin directory.
    pub dir: PathBuf,
    /// The current load state.
    pub status: LoadStatus,
    /// Where the plugin's directory of origin lies (Requirement 12.8).
    pub source: PluginSource,
}

/// Where a registered plugin comes from (Requirement 12.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PluginSource {
    /// Found in a Plugin_Directory other than the User_Plugin_Directory;
    /// read-only.
    Bundled,
    /// Its directory lies directly inside `RuntimeConfig::user_root`.
    User,
    /// Added at runtime from any other directory (tests, development).
    Runtime,
}

/// The result of joining one worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JoinOutcome {
    /// The thread returned normally.
    Clean,
    /// The thread panicked.
    Panicked {
        /// The panic payload, best effort.
        message: String,
    },
}

/// One worker's join result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinRecord {
    /// The plugin whose worker was joined.
    pub plugin: PluginId,
    /// How the thread ended.
    pub outcome: JoinOutcome,
}

/// What `shutdown` observed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShutdownReport {
    /// One record per joined worker.
    pub joins: Vec<JoinRecord>,
    /// Worker threads still live after the joins (always zero on success).
    pub live_workers: usize,
}

/// One plugin's call counters. Only with `test-hooks`.
#[cfg(feature = "test-hooks")]
#[derive(Clone, Debug, Default)]
pub struct WorkerStats {
    /// `render` calls.
    pub render: u32,
    /// `update` calls.
    pub update: u32,
    /// `scrape.wants` calls.
    pub wants: u32,
    /// `scrape.run` calls.
    pub run: u32,
    /// `Scrape` batches handled.
    pub scrapes: u32,
    /// Whether a Scrape batch arrived before the first `render` call.
    pub scrape_before_render: bool,
    /// When each `render` started.
    pub render_starts: Vec<std::time::Instant>,
}

pub(crate) struct Shared {
    pub(crate) status: Mutex<BTreeMap<PluginId, LoadStatus>>,
    pub(crate) status_changed: Condvar,
    /// The current worker generation per plugin. A worker whose generation is
    /// older than this one must not write status or views.
    pub(crate) generations: Mutex<BTreeMap<crate::protocol::PluginKey, u64>>,
    pub(crate) diagnostics: Arc<Mutex<DiagnosticStore>>,
    pub(crate) ids: Arc<Mutex<crate::session::IdTable>>,
    pub(crate) views: Mutex<BTreeMap<PluginId, Vec<crate::view::ViewInfo>>>,
    /// Which views declare a Scraper (filled by the scraper slice).
    pub(crate) scrapers:
        Mutex<BTreeMap<crate::view::ViewAddress, crate::scrape::spec::ScraperSpec>>,
    /// Views that define `update`.
    pub(crate) updatable: Mutex<std::collections::BTreeSet<crate::view::ViewAddress>>,
    pub(crate) fs: Option<FsAccess>,
    pub(crate) zone: Option<Arc<dyn view_model::format::ZoneOffsets + Send + Sync>>,
    pub(crate) reader_pool: crate::reader::ReaderPool,
    /// The current View_Instance id, or 0 (design S9).
    pub(crate) live_instance: AtomicU64,
    pub(crate) shutting_down: AtomicBool,
    /// The Data entry cap: past this many visible entries, Data is withheld.
    pub(crate) data_entry_cap: usize,
    /// The `run` calls one Location_Session may make (Requirement 21.4).
    pub(crate) scrape_run_limit: u32,
    /// Per-plugin call counters, for tests. Only with `test-hooks`.
    #[cfg(feature = "test-hooks")]
    pub(crate) stats: Mutex<BTreeMap<PluginId, WorkerStats>>,
}

/// The default Data cap: 100,000 entries, about 42 MiB of Lua state at the
/// measured 442–460 bytes per entry, leaving room for plugin state.
pub(crate) const DATA_ENTRY_CAP: usize = crate::limits::DATA_MAX_ENTRIES;

/// The configured Data entry cap, test-overridable with `test-hooks`.
fn data_entry_cap(config: &RuntimeConfig) -> usize {
    #[cfg(feature = "test-hooks")]
    if let Some(cap) = config.test_data_entry_cap {
        return cap;
    }
    let _ = config;
    DATA_ENTRY_CAP
}

/// The configured per-session scrape run limit (Requirement 21.4),
/// test-overridable with `test-hooks`.
fn scrape_run_limit(config: &RuntimeConfig) -> u32 {
    #[cfg(feature = "test-hooks")]
    if let Some(limit) = config.test_scrape_run_limit {
        return limit;
    }
    let _ = config;
    crate::scrape::job::RUN_LIMIT
}

#[derive(Clone, Copy, Default)]
pub(crate) struct TestConfig {
    pub(crate) hooks: bool,
    #[cfg(feature = "test-hooks")]
    pub(crate) fault: Option<TestFault>,
    pub(crate) render_spacing: Option<std::time::Duration>,
    pub(crate) wall_clock_scale: Option<u32>,
}

struct PluginMeta {
    manifest: Manifest,
    dir: PathBuf,
    test: TestConfig,
    origin: PluginOrigin,
    source: PluginSource,
}

/// Where a plugin entered the runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PluginOrigin {
    /// Found by [`Runtime::start`] in one of the configured roots.
    Startup,
    /// Added by [`Runtime::add_plugin`].
    Runtime,
}

/// The source of a plugin directory, derived without a filesystem call.
fn source_for(
    dir: &std::path::Path,
    user_root: Option<&std::path::Path>,
    runtime: bool,
) -> PluginSource {
    if user_root.is_some_and(|root| dir.parent() == Some(root)) {
        PluginSource::User
    } else if runtime {
        PluginSource::Runtime
    } else {
        PluginSource::Bundled
    }
}

/// What [`Runtime::add_plugin`] does with an id that is already registered.#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DuplicateDecision {
    /// The id is free.
    Accept,
    /// The id names a failed runtime-added plugin, whose worker is replaced.
    Replace,
    /// The id names a startup plugin or a runtime plugin that is not failed.
    Reject,
}

/// Applies the duplicate policy of `plugin.md` §13.
///
/// A startup plugin is never replaceable. A runtime-added plugin is
/// replaceable only while its status is `Failed`; `Loading`, `Loaded` and
/// `Stopped` are refused. Kept pure so the property test can drive every
/// origin and status combination.
pub(crate) fn duplicate_decision(
    existing: Option<(PluginOrigin, &LoadStatus)>,
) -> DuplicateDecision {
    match existing {
        None => DuplicateDecision::Accept,
        Some((PluginOrigin::Startup, _)) => DuplicateDecision::Reject,
        Some((PluginOrigin::Runtime, LoadStatus::Failed { .. })) => DuplicateDecision::Replace,
        Some((PluginOrigin::Runtime, _)) => DuplicateDecision::Reject,
    }
}

pub(crate) struct Worker {
    pub(crate) sender: Sender<Message>,
    pub(crate) join: Option<JoinHandle<()>>,
}

/// One project's Draft_Plugin, loaded beside its Saved_Plugin (OD-1).
struct DraftSlot {
    worker: Worker,
    /// The Permissions the draft declares, for `set_grants`.
    declared: std::collections::BTreeSet<crate::permissions::Permission>,
    /// The Saved_Plugin's views, restored when the draft unloads.
    saved_views: Vec<ViewInfo>,
    /// The Saved_Plugin's status, restored when the draft unloads.
    saved_status: LoadStatus,
}

/// A replaced worker that received `Shutdown` and was not awaited yet.
pub(crate) struct RetiredWorker {
    pub(crate) plugin: PluginId,
    pub(crate) join: JoinHandle<()>,
}

/// The plugin runtime: one worker per loaded plugin.
pub struct Runtime {
    pub(crate) shared: Arc<Shared>,
    plugins: Vec<PluginMeta>,
    workers: BTreeMap<PluginId, Worker>,
    /// Workers replaced at runtime, retained so shutdown can join them.
    pub(crate) retired: Vec<RetiredWorker>,
    /// The configuration this runtime started with, reused for added plugins.
    pub(crate) config: RuntimeConfig,
    pub(crate) responses: UnboundedSender<Response>,
    pub(crate) seqs: BTreeMap<crate::protocol::PluginKey, u64>,
    /// The outstanding `Load` Sequence_Number of each runtime-added plugin.
    additions: BTreeMap<PluginId, Seq>,
    /// The Draft_Plugin of each open project, beside its Saved_Plugin.
    drafts: BTreeMap<PluginId, DraftSlot>,
    /// The outstanding draft `Load` Sequence_Number of each plugin.
    draft_additions: BTreeMap<PluginId, Seq>,
    /// The Preview_Workers running or queued.
    pub(crate) previews: BTreeMap<crate::preview::PreviewTicket, crate::preview::PreviewRun>,
    /// Preview jobs waiting for the one running worker.
    pub(crate) preview_queue: VecDeque<(
        crate::preview::PreviewTicket,
        PreparedPlugin,
        crate::preview::PreviewJob,
    )>,
    /// The next preview ticket.
    pub(crate) next_preview: u64,
    /// The highest sequence number that belongs to a retired generation.
    ///
    /// Any response at or below this watermark was issued to a worker that is
    /// no longer current, so it is ignored.
    stale: BTreeMap<crate::protocol::PluginKey, u64>,
    pub(crate) instances: crate::instance::InstanceIds,
    pub(crate) pending: BTreeMap<(PluginId, Seq), crate::location::Pending>,
    pub(crate) scrape_cache: crate::scrape::cache::ScrapeCache,
    /// The grants the Shell loaded from the Grant_Store (Requirement 47.2).
    pub(crate) grants: crate::permissions::GrantSet,
    /// The outstanding `Reload` Sequence_Number per plugin.
    pub(crate) reloads: BTreeMap<PluginId, Seq>,
    pub(crate) location: crate::location::LocationState,
    pub(crate) reader_pool: crate::reader::ReaderPool,
}

impl Runtime {
    /// Discovers plugins, starts one worker each in id order, sends `Load`, and
    /// waits until every plugin is loaded or failed.
    ///
    /// This performs blocking filesystem and thread work; do not call it on the
    /// UI thread.
    pub fn start(config: RuntimeConfig) -> (Self, Responses) {
        let discovery = discover(&config.plugin_roots);

        let mut statuses = BTreeMap::new();
        let mut diagnostics = DiagnosticStore::new();
        let mut plugins = Vec::new();
        for discovered in discovery.plugins {
            let id = discovered.manifest.id().clone();
            statuses.insert(id.clone(), LoadStatus::Loading);
            diagnostics.register(&id);
            for warning in &discovered.warnings {
                diagnostics.record(
                    &id,
                    Diagnostic::for_plugin(&id, None, Severity::Warning, warning.message.clone()),
                );
            }
            plugins.push(PluginMeta {
                manifest: discovered.manifest,
                source: source_for(&discovered.dir, config.user_root.as_deref(), false),
                dir: discovered.dir,
                test: test_config(&config, &id),
                origin: PluginOrigin::Startup,
            });
        }
        for diagnostic in discovery.diagnostics {
            diagnostics.record_runtime(diagnostic);
        }

        let reader_pool = crate::reader::ReaderPool::start()
            .unwrap_or_else(|_| crate::reader::ReaderPool::disabled());
        let shared = Arc::new(Shared {
            reader_pool: reader_pool.clone(),
            status: Mutex::new(statuses),
            status_changed: Condvar::new(),
            generations: Mutex::new(BTreeMap::new()),
            diagnostics: Arc::new(Mutex::new(diagnostics)),
            ids: Arc::new(Mutex::new(crate::session::IdTable::new())),
            views: Mutex::new(BTreeMap::new()),
            scrapers: Mutex::new(BTreeMap::new()),
            updatable: Mutex::new(std::collections::BTreeSet::new()),
            fs: config.fs.clone(),
            zone: config.zone.clone(),
            live_instance: AtomicU64::new(0),
            shutting_down: AtomicBool::new(false),
            data_entry_cap: data_entry_cap(&config),
            scrape_run_limit: scrape_run_limit(&config),
            #[cfg(feature = "test-hooks")]
            stats: Mutex::new(BTreeMap::new()),
        });
        let (responses, receiver) = unbounded_channel();
        let mut workers = BTreeMap::new();
        let mut seqs = BTreeMap::new();

        for meta in &plugins {
            let id = meta.manifest.id().clone();
            seqs.insert((id.clone(), crate::protocol::Slot::Saved), 0);
            shared
                .generations
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert((id.clone(), crate::protocol::Slot::Saved), 0);
            let test = meta.test;
            match worker::spawn(
                id.clone(),
                meta.dir.clone(),
                meta.manifest.entry().to_owned(),
                Arc::clone(&shared),
                responses.clone(),
                SpawnOptions {
                    test,
                    generation: 0,
                    slot: crate::protocol::Slot::Saved,
                    permissions: crate::permissions::effective(
                        meta.manifest.permissions(),
                        &crate::permissions::GrantSet::new(),
                        &id,
                    ),
                },
            ) {
                Ok((sender, join)) => {
                    workers.insert(
                        id,
                        Worker {
                            sender,
                            join: Some(join),
                        },
                    );
                }
                Err(error) => {
                    mark_failed(
                        &shared,
                        &id,
                        crate::protocol::Slot::Saved,
                        format!("cannot spawn the worker: {error}"),
                    );
                }
            }
        }

        let mut runtime = Self {
            shared,
            plugins,
            workers,
            retired: Vec::new(),
            config,
            responses,
            seqs,
            additions: BTreeMap::new(),
            drafts: BTreeMap::new(),
            draft_additions: BTreeMap::new(),
            previews: BTreeMap::new(),
            preview_queue: VecDeque::new(),
            next_preview: 0,
            stale: BTreeMap::new(),
            instances: crate::instance::InstanceIds::default(),
            pending: BTreeMap::new(),
            scrape_cache: crate::scrape::cache::ScrapeCache::new(),
            grants: crate::permissions::GrantSet::new(),
            reloads: BTreeMap::new(),
            location: crate::location::LocationState::default(),
            reader_pool,
        };

        let ids: Vec<PluginId> = runtime.workers.keys().cloned().collect();
        for id in ids {
            if let Err(error) = runtime.send(&id, Request::Load) {
                mark_failed(
                    &runtime.shared,
                    &id,
                    crate::protocol::Slot::Saved,
                    error.to_string(),
                );
            }
        }
        runtime.wait_until_loaded();
        (runtime, receiver)
    }

    /// Adds one prepared plugin to the running runtime and starts its worker.
    ///
    /// The plugin is registered with origin `Runtime`, its worker is spawned,
    /// `Load` is sent and the returned [`Seq`] names that request. The function
    /// performs no filesystem call and no blocking wait: the load result arrives
    /// later on [`Responses`] and is reported by [`Runtime::observe`] as
    /// [`crate::LocationEvent::PluginAdded`] (`plugin.md` §13).
    ///
    /// # Errors
    ///
    /// Returns a protocol error when the id duplicates a startup plugin, or a
    /// runtime-added plugin that is `Loading`, `Loaded` or `Stopped`. A
    /// runtime-added plugin whose status is `Failed` is replaced: its worker
    /// receives `Shutdown`, its join handle is retained for shutdown, and the
    /// replacement runs in a newer generation so late writes from the old
    /// worker are ignored.
    pub fn add_plugin(&mut self, plugin: PreparedPlugin) -> Result<Seq, RuntimeError> {
        let id = plugin.manifest.id().clone();
        let existing = self
            .plugins
            .iter()
            .find(|meta| meta.manifest.id() == &id)
            .map(|meta| (meta.origin, self.status(&id)));

        match duplicate_decision(existing.as_ref().map(|(origin, status)| (*origin, status))) {
            DuplicateDecision::Reject => {
                return Err(protocol(&id, "a plugin with this id is already registered"));
            }
            DuplicateDecision::Replace => {
                self.retire(&id);
                self.bump_generation(&id, crate::protocol::Slot::Saved);
            }
            DuplicateDecision::Accept => {}
        }

        let test = test_config(&self.config, &id);
        if let Some(meta) = self
            .plugins
            .iter_mut()
            .find(|meta| meta.manifest.id() == &id)
        {
            meta.manifest = plugin.manifest;
            meta.source = source_for(&plugin.dir, self.config.user_root.as_deref(), true);
            meta.dir = plugin.dir;
            meta.test = test;
        } else {
            self.plugins.push(PluginMeta {
                manifest: plugin.manifest,
                source: source_for(&plugin.dir, self.config.user_root.as_deref(), true),
                dir: plugin.dir,
                test,
                origin: PluginOrigin::Runtime,
            });
            self.seqs
                .insert((id.clone(), crate::protocol::Slot::Saved), 0);
            self.shared
                .generations
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert((id.clone(), crate::protocol::Slot::Saved), 0);
        }
        self.register_diagnostics(&id, &plugin.warnings);

        let meta = self
            .plugins
            .iter()
            .find(|meta| meta.manifest.id() == &id)
            .ok_or_else(|| protocol(&id, "the plugin metadata is missing"))?;
        let dir = meta.dir.clone();
        let entry = meta.manifest.entry().to_owned();
        let test = meta.test;
        let generation = self.generation(&id, crate::protocol::Slot::Saved);

        self.set_status(&id, LoadStatus::Loading);
        let (sender, join) = match worker::spawn(
            id.clone(),
            dir,
            entry,
            Arc::clone(&self.shared),
            self.responses.clone(),
            SpawnOptions {
                test,
                generation,
                slot: crate::protocol::Slot::Saved,
                permissions: crate::permissions::effective(
                    meta.manifest.permissions(),
                    &self.grants,
                    &id,
                ),
            },
        ) {
            Ok(spawned) => spawned,
            Err(error) => {
                mark_failed(
                    &self.shared,
                    &id,
                    crate::protocol::Slot::Saved,
                    format!("cannot spawn the worker: {error}"),
                );
                return Err(protocol(&id, format!("cannot spawn the worker: {error}")));
            }
        };
        self.workers.insert(
            id.clone(),
            Worker {
                sender,
                join: Some(join),
            },
        );
        let seq = self.send(&id, Request::Load)?;
        self.additions.insert(id, seq);
        Ok(seq)
    }

    /// Replaces the registered plugin of `plugin`'s id with a new worker
    /// generation, whatever its status (Requirement 12.4).
    ///
    /// Refuses a Bundled plugin and an unknown id. The load result arrives as
    /// `LocationEvent::PluginAdded`.
    pub fn replace_plugin(&mut self, plugin: PreparedPlugin) -> Result<Seq, RuntimeError> {
        let id = plugin.manifest.id().clone();
        let Some(index) = self
            .plugins
            .iter()
            .position(|meta| meta.manifest.id() == &id)
        else {
            return Err(protocol(&id, "unknown plugin"));
        };
        if self.plugins[index].source == PluginSource::Bundled {
            return Err(protocol(&id, "a bundled plugin cannot be replaced"));
        }
        self.retire(&id);
        self.bump_generation(&id, crate::protocol::Slot::Saved);
        let test = test_config(&self.config, &id);
        {
            let meta = &mut self.plugins[index];
            meta.manifest = plugin.manifest;
            meta.source = source_for(&plugin.dir, self.config.user_root.as_deref(), true);
            meta.dir = plugin.dir;
            meta.test = test;
        }
        self.register_diagnostics(&id, &plugin.warnings);
        let meta = &self.plugins[index];
        let dir = meta.dir.clone();
        let entry = meta.manifest.entry().to_owned();
        let test = meta.test;
        let generation = self.generation(&id, crate::protocol::Slot::Saved);
        self.set_status(&id, LoadStatus::Loading);
        let (sender, join) = match worker::spawn(
            id.clone(),
            dir,
            entry,
            Arc::clone(&self.shared),
            self.responses.clone(),
            SpawnOptions {
                test,
                generation,
                slot: crate::protocol::Slot::Saved,
                permissions: crate::permissions::effective(
                    meta.manifest.permissions(),
                    &self.grants,
                    &id,
                ),
            },
        ) {
            Ok(spawned) => spawned,
            Err(error) => {
                mark_failed(
                    &self.shared,
                    &id,
                    crate::protocol::Slot::Saved,
                    format!("cannot spawn the worker: {error}"),
                );
                return Err(protocol(&id, format!("cannot spawn the worker: {error}")));
            }
        };
        self.workers.insert(
            id.clone(),
            Worker {
                sender,
                join: Some(join),
            },
        );
        let seq = self.send(&id, Request::Load)?;
        self.additions.insert(id, seq);
        Ok(seq)
    }

    /// Loads `plugin` as the Draft_Plugin of its id (Requirement 12.1).
    ///
    /// Replaces an earlier draft of the same id. The call performs no
    /// filesystem work: `plugin` was prepared off this thread. The load result
    /// arrives as `LocationEvent::DraftLoaded`.
    pub fn load_draft(&mut self, plugin: PreparedPlugin) -> Result<Seq, RuntimeError> {
        let id = plugin.manifest.id().clone();
        {
            let mut diagnostics = self
                .shared
                .diagnostics
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            diagnostics.clear(&id);
        }
        self.register_diagnostics(&id, &plugin.warnings);
        // Keep the Saved_Plugin's status and views from the first draft load.
        // A later reload's current status is the draft's, not the saved
        // plugin's: capturing it again would make a failed draft look like a
        // failed saved plugin when the project closes.
        let (saved_status, saved_views) = if let Some(slot) = self.drafts.remove(&id) {
            let views = slot.saved_views.clone();
            let status = slot.saved_status;
            self.retire_draft(&id, slot.worker);
            (status, views)
        } else {
            (
                self.status(&id),
                self.shared
                    .views
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get(&id)
                    .cloned()
                    .unwrap_or_default(),
            )
        };

        let test = test_config(&self.config, &id);
        self.shared
            .generations
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry((id.clone(), crate::protocol::Slot::Draft))
            .or_insert(0);
        let generation = self.generation(&id, crate::protocol::Slot::Draft);
        let dir = plugin.dir.clone();
        let entry = plugin.manifest.entry().to_owned();
        let declared = plugin.manifest.permissions().clone();

        self.shared
            .status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.clone(), LoadStatus::Loading);
        self.shared.status_changed.notify_all();

        let (sender, join) = match worker::spawn(
            id.clone(),
            dir,
            entry,
            Arc::clone(&self.shared),
            self.responses.clone(),
            SpawnOptions {
                test,
                generation,
                slot: crate::protocol::Slot::Draft,
                permissions: crate::permissions::effective(&declared, &self.grants, &id),
            },
        ) {
            Ok(spawned) => spawned,
            Err(error) => {
                mark_failed(
                    &self.shared,
                    &id,
                    crate::protocol::Slot::Draft,
                    format!("cannot spawn the draft worker: {error}"),
                );
                return Err(protocol(
                    &id,
                    format!("cannot spawn the draft worker: {error}"),
                ));
            }
        };
        self.drafts.insert(
            id.clone(),
            DraftSlot {
                worker: Worker {
                    sender,
                    join: Some(join),
                },
                declared,
                saved_views,
                saved_status,
            },
        );
        self.seqs
            .entry((id.clone(), crate::protocol::Slot::Draft))
            .or_insert(1_000_000_000);
        let seq = self.send_slot(&id, crate::protocol::Slot::Draft, Request::Load)?;
        self.draft_additions.insert(id, seq);
        Ok(seq)
    }

    /// Stops the draft worker of `plugin` and restores the saved views.
    pub fn unload_draft(&mut self, plugin: &PluginId) -> Result<Vec<LocationEvent>, RuntimeError> {
        let Some(slot) = self.drafts.remove(plugin) else {
            return Ok(Vec::new());
        };
        self.retire_draft(plugin, slot.worker);
        {
            let mut views = self
                .shared
                .views
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if slot.saved_views.is_empty() {
                views.remove(plugin);
            } else {
                views.insert(plugin.clone(), slot.saved_views);
            }
        }
        let mut statuses = self
            .shared
            .status
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.plugins.iter().any(|meta| meta.manifest.id() == plugin) {
            statuses.insert(plugin.clone(), slot.saved_status);
        } else {
            statuses.remove(plugin);
        }
        drop(statuses);
        self.shared.status_changed.notify_all();
        Ok(self.rescore_plugin(plugin))
    }

    /// Ends the draft of `plugin` after its Saved_Plugin has loaded.
    ///
    /// Unlike [`Runtime::unload_draft`] it restores nothing: the saved plugin's
    /// own views and status are already registered, and restoring the snapshot
    /// taken when the draft started would replace them with older ones, or with
    /// none for a plugin that was never saved before. Without a loaded saved
    /// plugin it falls back to `unload_draft`.
    pub fn finish_draft(&mut self, plugin: &PluginId) -> Result<Vec<LocationEvent>, RuntimeError> {
        let saved_is_loaded =
            self.workers.contains_key(plugin) && matches!(self.status(plugin), LoadStatus::Loaded);
        if !saved_is_loaded {
            return self.unload_draft(plugin);
        }
        let Some(slot) = self.drafts.remove(plugin) else {
            return Ok(Vec::new());
        };
        self.retire_draft(plugin, slot.worker);
        // A draft worker that is still finishing must not write views again.
        self.bump_generation(plugin, crate::protocol::Slot::Draft);
        Ok(self.rescore_plugin(plugin))
    }

    /// Stops a draft worker and bumps its generation.
    fn retire_draft(&mut self, plugin: &PluginId, mut worker: Worker) {
        let counter = self
            .seqs
            .entry((plugin.clone(), crate::protocol::Slot::Draft))
            .or_insert(1_000_000_000);
        *counter += 1;
        let seq = Seq::new(*counter);
        let _ = worker.sender.send(Message::Request(Envelope {
            seq,
            request: Request::Shutdown,
        }));
        self.stale
            .insert((plugin.clone(), crate::protocol::Slot::Draft), seq.get());
        if let Some(join) = worker.join.take() {
            self.retired.push(RetiredWorker {
                plugin: plugin.clone(),
                join,
            });
        }
        self.pending.retain(|(owner, _), _| owner != plugin);
        self.location.matches.remove(plugin);
        self.draft_additions.remove(plugin);
    }

    /// Sends one request to the slot that currently draws `plugin`.
    pub(crate) fn send_routed(
        &mut self,
        plugin: &PluginId,
        request: Request,
    ) -> Result<Seq, RuntimeError> {
        let slot = if self.drafts.contains_key(plugin) {
            crate::protocol::Slot::Draft
        } else {
            crate::protocol::Slot::Saved
        };
        self.send_slot(plugin, slot, request)
    }

    /// Takes the draft Load sequence number, when `seq` is it.
    pub(crate) fn take_draft_addition(&mut self, plugin: &PluginId, seq: Seq) -> bool {
        if self.draft_additions.get(plugin) == Some(&seq) {
            self.draft_additions.remove(plugin);
            true
        } else {
            false
        }
    }

    /// Stops and unregisters a User or Runtime plugin (Requirement 12.5).    ///
    /// Refuses a Bundled plugin. The returned events carry the updated offered
    /// list, with the plugin.md §8 step 3 fallback when the active view
    /// disappears.
    pub fn remove_plugin(&mut self, plugin: &PluginId) -> Result<Vec<LocationEvent>, RuntimeError> {
        let Some(index) = self
            .plugins
            .iter()
            .position(|meta| meta.manifest.id() == plugin)
        else {
            return Err(protocol(plugin, "unknown plugin"));
        };
        if self.plugins[index].source == PluginSource::Bundled {
            return Err(protocol(plugin, "a bundled plugin cannot be removed"));
        }
        self.retire(plugin);
        self.bump_generation(plugin, crate::protocol::Slot::Saved);
        self.plugins.remove(index);
        self.shared
            .status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(plugin);
        self.shared
            .views
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(plugin);
        {
            let mut scrapers = self
                .shared
                .scrapers
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            scrapers.retain(|address, _| address.plugin() != plugin);
        }
        Ok(self.rescore_plugin(plugin))
    }

    /// Records a prepared plugin's unknown-key warnings.
    fn register_diagnostics(&self, id: &PluginId, warnings: &[crate::manifest::UnknownKey]) {
        let mut store = self
            .shared
            .diagnostics
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        store.register(id);
        for warning in warnings {
            store.record(
                id,
                Diagnostic::for_plugin(id, None, Severity::Warning, warning.message.clone()),
            );
        }
    }

    /// Sends `Shutdown` to a failed runtime-added plugin's worker and retires it.
    ///
    /// The worker is not awaited: its join handle moves to the retired list,
    /// which bounded shutdown and `Drop` include. The stale watermark is the
    /// `Shutdown` sequence number, so every response from the old generation is
    /// ignored from now on.
    fn retire(&mut self, plugin: &PluginId) {
        if let Some(mut worker) = self.workers.remove(plugin) {
            let counter = self
                .seqs
                .entry((plugin.clone(), crate::protocol::Slot::Saved))
                .or_insert(0);
            *counter += 1;
            let seq = Seq::new(*counter);
            let _ = worker.sender.send(Message::Request(Envelope {
                seq,
                request: Request::Shutdown,
            }));
            self.stale
                .insert((plugin.clone(), crate::protocol::Slot::Saved), seq.get());
            if let Some(join) = worker.join.take() {
                self.retired.push(RetiredWorker {
                    plugin: plugin.clone(),
                    join,
                });
            }
        }
        self.pending.retain(|(owner, _), _| owner != plugin);
        self.reloads.remove(plugin);
        self.location.matches.remove(plugin);
        self.additions.remove(plugin);
    }

    fn generation(&self, plugin: &PluginId, slot: crate::protocol::Slot) -> u64 {
        self.shared
            .generations
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&(plugin.clone(), slot))
            .copied()
            .unwrap_or(0)
    }

    /// Moves a replaced plugin's worker to the next generation.
    pub(crate) fn bump_generation(&self, plugin: &PluginId, slot: crate::protocol::Slot) -> u64 {
        let mut generations = self
            .shared
            .generations
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let generation = generations.entry((plugin.clone(), slot)).or_insert(0);
        *generation += 1;
        *generation
    }

    /// Whether `seq` belongs to the current generation of `plugin`.
    pub(crate) fn response_is_stale(
        &self,
        plugin: &PluginId,
        slot: crate::protocol::Slot,
        seq: Seq,
    ) -> bool {
        self.stale
            .get(&(plugin.clone(), slot))
            .is_some_and(|watermark| seq.get() <= *watermark)
    }

    /// Whether `seq` is the recorded addition load of `plugin`.
    pub(crate) fn take_addition(&mut self, plugin: &PluginId, seq: Seq) -> bool {
        if self.additions.get(plugin) == Some(&seq) {
            self.additions.remove(plugin);
            true
        } else {
            false
        }
    }

    /// Every registered view of one plugin, sorted by address.
    pub(crate) fn plugin_views(&self, plugin: &PluginId) -> Vec<ViewInfo> {
        let views = self
            .shared
            .views
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut all: Vec<ViewInfo> = views
            .get(plugin)
            .map(|views| views.to_vec())
            .unwrap_or_default();
        let draft = self.drafts.contains_key(plugin);
        for info in &mut all {
            info.draft = draft;
        }
        all.sort_by(|left, right| left.address.cmp(&right.address));
        all
    }

    /// Replaces the grants and sends every worker's effective Permissions.
    ///
    /// The draft and the Saved_Plugin of one id share its grants; a preview
    /// worker gets the plugin's effective set when it starts and on a change
    /// while it runs (Requirement 47.2).
    pub fn set_grants(&mut self, grants: crate::permissions::GrantSet) {
        self.grants = grants;
        let saved: Vec<(PluginId, crate::permissions::PermissionSet)> = self
            .plugins
            .iter()
            .map(|meta| {
                let id = meta.manifest.id().clone();
                let effective =
                    crate::permissions::effective(meta.manifest.permissions(), &self.grants, &id);
                (id, effective)
            })
            .collect();
        for (id, effective) in saved {
            if let Some(worker) = self.workers.get(&id) {
                let _ = worker.sender.send(Message::Permissions(effective));
            }
        }
        for (id, slot) in &self.drafts {
            let effective = crate::permissions::effective(&slot.declared, &self.grants, id);
            let _ = slot.worker.sender.send(Message::Permissions(effective));
        }
        for run in self.previews.values() {
            let id = &run.plugin;
            let effective = crate::permissions::effective(&run.declared, &self.grants, id);
            let _ = run.worker.sender.send(Message::Permissions(effective));
        }
    }

    /// Drops one plugin's cached scrape results (Requirement 47.7).
    pub fn discard_scrape_cache(&mut self, plugin: &PluginId) {
        self.scrape_cache.discard_plugin(plugin);
    }

    /// Drops every id issued for a hidden entry (Requirement 47.7).
    pub fn forget_hidden(&mut self) {
        self.shared
            .ids
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .forget_hidden();
    }

    /// Asks the active view's scraper to settle its entries again.
    pub fn rescrape(&mut self) {
        self.rescrape_all();
    }

    /// What one Session_Id of the open Location_Session names.
    ///
    /// Pure: it reads the id table and makes no filesystem call. `None` for an
    /// unknown or ended id, and for the Location itself, which has no entry.
    pub fn resolve_id(&self, id: &crate::session::SessionId) -> Option<ResolvedId> {
        let ids = self
            .shared
            .ids
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let record = ids.lookup(id)?;
        if record.hidden && !ids.show_hidden() {
            return None;
        }
        let crate::session::IdKind::Entry(kind) = record.kind else {
            return None;
        };
        Some(ResolvedId {
            path: record.path.clone(),
            entry: record.entry.clone()?,
            kind,
            bytes: record.bytes,
            modified: record.modified,
            name: record.name.clone(),
        })
    }

    /// Resolves an id for `host.open_with`: an entry as [`Runtime::resolve_id`]
    /// does, or the open folder itself, which has no entry of its own.
    ///
    /// Pure: it reads the id table and makes no filesystem call.
    pub fn resolve_open_target(&self, id: &crate::session::SessionId) -> Option<OpenTarget> {
        if let Some(entry) = self.resolve_id(id) {
            return Some(OpenTarget {
                path: entry.path,
                kind: entry.kind,
                name: entry.name,
            });
        }
        let ids = self
            .shared
            .ids
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let record = ids.lookup(id)?;
        if !matches!(record.kind, crate::session::IdKind::Location) {
            return None;
        }
        let name = record
            .path
            .as_path()
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        Some(OpenTarget {
            path: record.path.clone(),
            kind: engine_core::EntryKind::Directory,
            name,
        })
    }

    /// Builds the action of one Row_Button_Column press from the current
    /// Definition and the pressed row's entry id (Requirement 49.11).
    pub fn row_button_action(
        &self,
        instance: crate::instance::ViewInstanceId,
        render_id: crate::protocol::Seq,
        column: usize,
        entry: &crate::session::SessionId,
    ) -> Option<view_model::action::HostAction> {
        let state = self.location.instance.as_ref()?;
        if state.id != instance || state.render.last_reported != Some(render_id) {
            return None;
        }
        let spec = match state.last_node.as_ref()? {
            view_model::node::ViewNode::Table(spec) | view_model::node::ViewNode::Tree(spec) => {
                spec
            }
            _ => return None,
        };
        let button = spec.columns.get(column)?.button.as_ref()?;
        let id = view_model::action::SessionId::from(entry.clone());
        match &button.action {
            view_model::template::RowAction::OpenWith(role) => {
                Some(view_model::action::HostAction::OpenWith { id, role: *role })
            }
            view_model::template::RowAction::Open => {
                Some(view_model::action::HostAction::Open { id })
            }
            view_model::template::RowAction::OpenUri(field) => {
                let view_model::field::FieldRef::Scraped(name) = field else {
                    return None;
                };
                let value = state.fields.get(entry)?.get(name)?;
                match value {
                    crate::scrape::ScrapedValue::Text(uri) => {
                        Some(view_model::action::HostAction::OpenUri { uri: uri.clone() })
                    }
                    _ => None,
                }
            }
        }
    }

    /// Starts a fresh View_Instance for the Active_View.
    ///
    /// Use this when the Shell lost its Template_State but the host still has
    /// the view active: choosing it again would return no events, because the
    /// host sees no change. The new instance renders asynchronously.
    pub fn restart_active_view(&mut self) -> Vec<LocationEvent> {
        self.end_instance();
        self.activate_instance()
    }

    /// Every registered view, sorted by address.
    pub fn views(&self) -> Vec<crate::view::ViewInfo> {
        let views = self
            .shared
            .views
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut all: Vec<_> = views.values().flatten().cloned().collect();
        // A view is a draft view while its plugin has a loaded draft slot. The
        // flag is derived here, not stored, so a reload that races another
        // cannot leave the switcher showing draft views as ordinary ones.
        for info in &mut all {
            info.draft = self.drafts.contains_key(info.address.plugin());
        }
        all.sort_by(|left, right| left.address.cmp(&right.address));
        all
    }

    /// Known plugins sorted by id, with their current status.
    pub fn plugins(&self) -> Vec<PluginInfo> {
        let statuses = self
            .shared
            .status
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.plugins
            .iter()
            .map(|meta| {
                let id = meta.manifest.id().clone();
                let status = statuses.get(&id).cloned().unwrap_or(LoadStatus::Stopped);
                PluginInfo {
                    id,
                    manifest: meta.manifest.clone(),
                    dir: meta.dir.clone(),
                    status,
                    source: meta.source,
                }
            })
            .collect()
    }

    /// Assigns the next sequence number and queues `request` for the saved slot.
    pub fn send(&mut self, plugin: &PluginId, request: Request) -> Result<Seq, RuntimeError> {
        self.send_slot(plugin, crate::protocol::Slot::Saved, request)
    }

    /// Assigns the next sequence number for `slot` and queues `request`.
    pub(crate) fn send_slot(
        &mut self,
        plugin: &PluginId,
        slot: crate::protocol::Slot,
        request: Request,
    ) -> Result<Seq, RuntimeError> {
        let worker = if slot == crate::protocol::Slot::Draft {
            self.drafts.get(plugin).map(|slot| &slot.worker)
        } else {
            self.workers.get(plugin)
        };
        let Some(worker) = worker else {
            return Err(protocol(plugin, "unknown plugin"));
        };
        if worker.join.as_ref().is_some_and(JoinHandle::is_finished) {
            return Err(protocol(plugin, "worker is not running"));
        }
        if slot == crate::protocol::Slot::Saved && self.status(plugin) == LoadStatus::Stopped {
            return Err(protocol(plugin, "worker has stopped"));
        }

        let counter = self.seqs.entry((plugin.clone(), slot)).or_insert(0);
        *counter += 1;
        let seq = Seq::new(*counter);
        worker
            .sender
            .send(Message::Request(Envelope { seq, request }))
            .map_err(|_| protocol(plugin, "worker is not running"))?;
        Ok(seq)
    }

    pub(crate) fn send_message(
        &self,
        plugin: &PluginId,
        message: Message,
    ) -> Result<(), RuntimeError> {
        // The slot that draws the plugin: its draft while one is loaded, so a
        // plugin that exists only as a draft (a fork before its first Save)
        // gets its data, and a draft of a saved plugin does not send it to the
        // saved worker instead.
        let worker = match self.drafts.get(plugin) {
            Some(slot) => Some(&slot.worker),
            None => self.workers.get(plugin),
        };
        let Some(worker) = worker else {
            return Err(protocol(plugin, "unknown plugin"));
        };
        if worker.join.as_ref().is_some_and(JoinHandle::is_finished) {
            return Err(protocol(plugin, "worker is not running"));
        }
        worker
            .sender
            .send(message)
            .map_err(|_| protocol(plugin, "worker is not running"))
    }

    /// Reloads one plugin, spawning a fresh worker if the old one panicked.
    pub fn reload(&mut self, plugin: &PluginId) -> Result<Seq, RuntimeError> {
        let worker = self
            .workers
            .get(plugin)
            .ok_or_else(|| protocol(plugin, "unknown plugin"))?;
        let finished = worker.join.as_ref().is_some_and(JoinHandle::is_finished);
        if finished {
            self.respawn(plugin)?;
        }
        let seq = self.send(plugin, Request::Reload)?;
        self.reloads.insert(plugin.clone(), seq);
        Ok(seq)
    }

    /// An owned snapshot of one plugin's diagnostics, oldest first.
    pub fn diagnostics(&self, plugin: &PluginId) -> Result<Vec<Diagnostic>, RuntimeError> {
        let mut diagnostics = {
            let store = self
                .shared
                .diagnostics
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            store
                .snapshot(plugin)
                .ok_or_else(|| protocol(plugin, "unknown plugin"))?
        };
        if let Some(meta) = self
            .plugins
            .iter()
            .find(|meta| meta.manifest.id() == plugin)
        {
            for diagnostic in &mut diagnostics {
                scrub_diagnostic(diagnostic, &meta.dir);
            }
        }
        Ok(diagnostics)
    }

    /// Records one diagnostic that belongs to no plugin.
    ///
    /// The Shell files its own failures here so they appear in the Diagnostics
    /// drawer beside the plugin diagnostics (Requirement 28.3). It performs no
    /// filesystem call and no blocking wait, so the Shell may call it from the
    /// Update_Function (Requirement 28.6). The message keeps the same 4 KiB cap
    /// and the ring the same 200-entry capacity as every other diagnostic.
    pub fn record_runtime_diagnostic(&self, severity: Severity, message: impl Into<String>) {
        self.shared
            .diagnostics
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .record_runtime(Diagnostic::runtime(severity, message));
    }

    /// Records one diagnostic in `plugin`'s buffer.
    ///
    /// The Shell uses it for a fact only it can see, such as a `ui.image`
    /// entry that the open session does not know (Requirement 36.3).
    pub fn record_plugin_diagnostic(
        &self,
        plugin: &PluginId,
        severity: Severity,
        message: impl Into<String>,
    ) {
        let diagnostic = Diagnostic::for_plugin(plugin, None, severity, message);
        self.shared
            .diagnostics
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .record(plugin, diagnostic);
    }

    /// An owned snapshot of diagnostics that cannot be attributed to a plugin.
    pub fn runtime_diagnostics(&self) -> Vec<Diagnostic> {
        self.shared
            .diagnostics
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .runtime_snapshot()
    }

    /// Forgets every recorded diagnostic, plugin and runtime.
    ///
    /// The Shell uses this for the Diagnostics drawer's Clear button. Plugins
    /// stay registered and new diagnostics are recorded as usual afterwards.
    pub fn clear_diagnostics(&self) {
        self.shared
            .diagnostics
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear_all();
    }

    /// Worker threads not yet joined, including retired generations.
    pub fn live_workers(&self) -> usize {
        let active = self
            .workers
            .values()
            .chain(self.drafts.values().map(|slot| &slot.worker))
            .filter(|worker| worker.join.as_ref().is_some_and(|join| !join.is_finished()))
            .count();
        let retired = self
            .retired
            .iter()
            .filter(|worker| !worker.join.is_finished())
            .count();
        active + retired
    }

    /// Runs a plugin function under `phase` and returns its first value.
    ///
    /// Exists only with the `test-hooks` feature.
    #[cfg(feature = "test-hooks")]
    pub fn test_call(
        &self,
        plugin: &PluginId,
        phase: crate::budget::Phase,
        function: &str,
    ) -> Result<crate::worker::TestValue, RuntimeError> {
        self.test_call_with(plugin, phase, function, &[])
    }

    /// Runs a plugin function with arguments under `phase`.
    ///
    /// Exists only with the `test-hooks` feature.
    #[cfg(feature = "test-hooks")]
    pub fn test_call_with(
        &self,
        plugin: &PluginId,
        phase: crate::budget::Phase,
        function: &str,
        args: &[crate::worker::TestValue],
    ) -> Result<crate::worker::TestValue, RuntimeError> {
        self.test_send(
            plugin,
            crate::worker::TestOp::Call {
                function: function.to_owned(),
                phase,
                args: args.to_vec(),
            },
        )
    }

    /// Snapshots one plugin's `data` table as owned values.
    ///
    /// Exists only with the `test-hooks` feature.
    #[cfg(feature = "test-hooks")]
    pub fn test_data(&self, plugin: &PluginId) -> Result<crate::worker::TestValue, RuntimeError> {
        self.test_send(plugin, crate::worker::TestOp::Data)
    }

    /// Returns the plugin's Lua memory use in bytes.
    ///
    /// Exists only with the `test-hooks` feature.
    #[cfg(feature = "test-hooks")]
    pub fn test_lua_memory(
        &self,
        plugin: &PluginId,
    ) -> Result<crate::worker::TestValue, RuntimeError> {
        self.test_send(plugin, crate::worker::TestOp::LuaMemory)
    }

    /// Returns the Lua pointer of one entry table, to observe table identity.
    ///
    /// Exists only with the `test-hooks` feature.
    #[cfg(feature = "test-hooks")]
    pub fn test_table_identity(
        &self,
        plugin: &PluginId,
        id: &crate::session::SessionId,
    ) -> Result<crate::worker::TestValue, RuntimeError> {
        self.test_send(
            plugin,
            crate::worker::TestOp::TableIdentity {
                id: id.as_str().to_owned(),
            },
        )
    }

    /// Calls one plugin function in the `render` phase and converts its first
    /// value. Only with the `test-hooks` feature.
    #[cfg(feature = "test-hooks")]
    pub fn test_convert(
        &self,
        plugin: &PluginId,
        function: &str,
    ) -> Result<crate::worker::TestConversion, RuntimeError> {
        let (reply, receiver) = std::sync::mpsc::channel();
        self.send_message(
            plugin,
            Message::TestConvert(crate::worker::TestConvertCall {
                function: function.to_owned(),
                reply,
            }),
        )?;
        receiver
            .recv_timeout(std::time::Duration::from_secs(10))
            .map_err(|_| protocol(plugin, "test convert timed out"))?
    }

    /// The call counters of one plugin. Only with the `test-hooks` feature.
    #[cfg(feature = "test-hooks")]
    pub fn test_worker_stats(&self, plugin: &PluginId) -> Option<WorkerStats> {
        self.shared
            .stats
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(plugin)
            .cloned()
    }

    #[cfg(feature = "test-hooks")]
    fn test_send(
        &self,
        plugin: &PluginId,
        op: crate::worker::TestOp,
    ) -> Result<crate::worker::TestValue, RuntimeError> {
        let (reply, receiver) = std::sync::mpsc::channel();
        self.send_message(plugin, Message::Test(crate::worker::TestCall { op, reply }))?;
        receiver
            .recv_timeout(std::time::Duration::from_secs(10))
            .map_err(|_| protocol(plugin, "test call timed out"))?
    }

    /// Sends `Shutdown` to every live worker, then joins them all.
    ///
    /// The wait is bounded by the largest in-flight call budget; the shell must
    /// not call this on the UI thread.
    pub fn shutdown(mut self) -> ShutdownReport {
        self.shutdown_inner()
    }

    fn wait_until_loaded(&self) {
        let mut statuses = self
            .shared
            .status
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while statuses
            .values()
            .any(|status| matches!(status, LoadStatus::Loading))
        {
            statuses = self
                .shared
                .status_changed
                .wait(statuses)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub(crate) fn status(&self, plugin: &PluginId) -> LoadStatus {
        self.shared
            .status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(plugin)
            .cloned()
            .unwrap_or(LoadStatus::Stopped)
    }

    fn set_status(&self, plugin: &PluginId, status: LoadStatus) {
        let mut statuses = self
            .shared
            .status
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        statuses.insert(plugin.clone(), status);
        drop(statuses);
        self.shared.status_changed.notify_all();
    }

    fn respawn(&mut self, plugin: &PluginId) -> Result<(), RuntimeError> {
        let meta = self
            .plugins
            .iter()
            .find(|meta| meta.manifest.id() == plugin)
            .ok_or_else(|| protocol(plugin, "unknown plugin"))?;
        let dir = meta.dir.clone();
        let entry = meta.manifest.entry().to_owned();
        let test = meta.test;

        if let Some(mut worker) = self.workers.remove(plugin)
            && let Some(join) = worker.join.take()
            && let Err(payload) = join.join()
        {
            let message = panic_message(payload.as_ref());
            record(
                &self.shared,
                plugin,
                Severity::Error,
                format!("worker panicked: {message}"),
            );
        }

        let generation = self.generation(plugin, crate::protocol::Slot::Saved);
        let (sender, join) = worker::spawn(
            plugin.clone(),
            dir,
            entry,
            Arc::clone(&self.shared),
            self.responses.clone(),
            SpawnOptions {
                test,
                generation,
                slot: crate::protocol::Slot::Saved,
                permissions: crate::permissions::effective(
                    meta.manifest.permissions(),
                    &self.grants,
                    plugin,
                ),
            },
        )
        .map_err(|error| protocol(plugin, format!("cannot respawn the worker: {error}")))?;

        self.workers.insert(
            plugin.clone(),
            Worker {
                sender,
                join: Some(join),
            },
        );
        self.set_status(plugin, LoadStatus::Loading);
        Ok(())
    }

    /// A cloneable handle to the Reader threads `peek_file` uses.
    pub fn reader_pool(&self) -> crate::reader::ReaderPool {
        self.reader_pool.clone()
    }

    /// Shuts every worker down, waiting at most `deadline` for them to join.
    ///
    /// Workers that are still running when `deadline` passes are detached: their
    /// join handles are taken and dropped, so the following `Drop for Runtime`
    /// does not block on them, and they are counted in `live_workers`. The count
    /// is taken before detaching, because `live_workers()` counts only workers
    /// whose handle is still present (Requirement 28.4).
    pub fn shutdown_with_deadline(mut self, deadline: Duration) -> ShutdownReport {
        self.shared.shutting_down.store(true, Ordering::SeqCst);
        self.request_shutdown();
        self.reader_pool.shutdown(Instant::now() + deadline);

        let started = Instant::now();
        let mut joins = Vec::new();
        let mut live_workers = 0usize;
        let ids: Vec<PluginId> = self.workers.keys().cloned().collect();
        for id in ids {
            let Some(worker) = self.workers.get_mut(&id) else {
                continue;
            };
            let Some(join) = worker.join.take() else {
                continue;
            };
            join_with_deadline(
                &self.shared,
                &id,
                join,
                started,
                deadline,
                &mut joins,
                &mut live_workers,
            );
        }
        for (id, slot) in std::mem::take(&mut self.drafts) {
            let Some(join) = slot.worker.join else {
                continue;
            };
            join_with_deadline(
                &self.shared,
                &id,
                join,
                started,
                deadline,
                &mut joins,
                &mut live_workers,
            );
        }
        for worker in std::mem::take(&mut self.retired) {
            join_with_deadline(
                &self.shared,
                &worker.plugin,
                worker.join,
                started,
                deadline,
                &mut joins,
                &mut live_workers,
            );
        }

        ShutdownReport {
            joins,
            live_workers,
        }
    }

    /// Sends `Shutdown` to every worker that is still running.
    fn request_shutdown(&mut self) {
        let ids: Vec<PluginId> = self.workers.keys().cloned().collect();
        for id in &ids {
            let Some(worker) = self.workers.get(id) else {
                continue;
            };
            if worker.join.as_ref().is_some_and(JoinHandle::is_finished) {
                continue;
            }
            let counter = self
                .seqs
                .entry((id.clone(), crate::protocol::Slot::Saved))
                .or_insert(0);
            *counter += 1;
            let _ = worker.sender.send(Message::Request(Envelope {
                seq: Seq::new(*counter),
                request: Request::Shutdown,
            }));
        }
        for (id, slot) in &self.drafts {
            if slot
                .worker
                .join
                .as_ref()
                .is_some_and(JoinHandle::is_finished)
            {
                continue;
            }
            let counter = self
                .seqs
                .entry((id.clone(), crate::protocol::Slot::Draft))
                .or_insert(1_000_000_000);
            *counter += 1;
            let _ = slot.worker.sender.send(Message::Request(Envelope {
                seq: Seq::new(*counter),
                request: Request::Shutdown,
            }));
        }
    }

    fn shutdown_inner(&mut self) -> ShutdownReport {
        self.shared.shutting_down.store(true, Ordering::SeqCst);
        self.request_shutdown();
        self.reader_pool.shutdown(Instant::now());

        let mut joins = Vec::new();
        for (id, worker) in &mut self.workers {
            let Some(join) = worker.join.take() else {
                continue;
            };
            let outcome = match join.join() {
                Ok(()) => JoinOutcome::Clean,
                Err(payload) => {
                    let message = panic_message(payload.as_ref());
                    record(
                        &self.shared,
                        id,
                        Severity::Error,
                        format!("worker panicked: {message}"),
                    );
                    JoinOutcome::Panicked { message }
                }
            };
            joins.push(JoinRecord {
                plugin: id.clone(),
                outcome,
            });
        }
        for worker in std::mem::take(&mut self.retired) {
            let outcome = match worker.join.join() {
                Ok(()) => JoinOutcome::Clean,
                Err(payload) => {
                    let message = panic_message(payload.as_ref());
                    record(
                        &self.shared,
                        &worker.plugin,
                        Severity::Error,
                        format!("worker panicked: {message}"),
                    );
                    JoinOutcome::Panicked { message }
                }
            };
            joins.push(JoinRecord {
                plugin: worker.plugin,
                outcome,
            });
        }

        ShutdownReport {
            joins,
            live_workers: self.live_workers(),
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let active = self.workers.values().any(|worker| worker.join.is_some())
            || self.drafts.values().any(|slot| slot.worker.join.is_some());
        if active || !self.retired.is_empty() {
            let _ = self.shutdown_inner();
        }
    }
}

/// Waits for one worker at most `deadline` and records the result.
///
/// A worker still running when the deadline passes is detached: dropping its
/// `JoinHandle` leaves the thread running, and it is counted in `live_workers`.
fn join_with_deadline(
    shared: &Shared,
    id: &PluginId,
    join: JoinHandle<()>,
    started: Instant,
    deadline: Duration,
    joins: &mut Vec<JoinRecord>,
    live_workers: &mut usize,
) {
    loop {
        if join.is_finished() {
            let outcome = match join.join() {
                Ok(()) => JoinOutcome::Clean,
                Err(payload) => {
                    let message = panic_message(payload.as_ref());
                    record(
                        shared,
                        id,
                        Severity::Error,
                        format!("worker panicked: {message}"),
                    );
                    JoinOutcome::Panicked { message }
                }
            };
            joins.push(JoinRecord {
                plugin: id.clone(),
                outcome,
            });
            return;
        }
        if started.elapsed() >= deadline {
            // Dropping a `JoinHandle` detaches its thread instead of joining.
            drop(join);
            *live_workers += 1;
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn test_config(config: &RuntimeConfig, plugin: &PluginId) -> TestConfig {
    #[cfg(feature = "test-hooks")]
    {
        TestConfig {
            hooks: config.test_hooks,
            fault: config.test_faults.get(plugin.as_str()).copied(),
            render_spacing: config.test_render_spacing,
            wall_clock_scale: config.test_wall_clock_scale,
        }
    }
    #[cfg(not(feature = "test-hooks"))]
    {
        let _ = (config, plugin);
        TestConfig {
            hooks: false,
            render_spacing: None,
            wall_clock_scale: None,
        }
    }
}

pub(crate) fn clear_views(shared: &Shared, plugin: &PluginId) {
    shared
        .views
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(plugin);
    shared
        .updatable
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .retain(|address| address.plugin() != plugin);
    shared
        .scrapers
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .retain(|address, _| address.plugin() != plugin);
}

pub(crate) fn mark_failed(
    shared: &Shared,
    plugin: &PluginId,
    slot: crate::protocol::Slot,
    reason: String,
) {
    if slot == crate::protocol::Slot::Saved {
        clear_views(shared, plugin);
    }
    let mut statuses = shared.status.lock().unwrap_or_else(PoisonError::into_inner);
    statuses.insert(
        plugin.clone(),
        LoadStatus::Failed {
            reason: reason.clone(),
        },
    );
    drop(statuses);
    record(shared, plugin, Severity::Error, reason);
    shared.status_changed.notify_all();
}

pub(crate) fn record(
    shared: &Shared,
    plugin: &PluginId,
    severity: Severity,
    message: impl Into<String>,
) {
    let diagnostic = Diagnostic::for_plugin(plugin, None, severity, message);
    shared
        .diagnostics
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .record(plugin, diagnostic);
}

pub(crate) fn protocol(plugin: &PluginId, message: impl Into<String>) -> RuntimeError {
    RuntimeError::Protocol {
        plugin: plugin.clone(),
        message: message.into(),
    }
}

/// Where a plugin entered the runtime, for the duplicate-policy property test.
/// Only with `test-hooks`.
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestOrigin {
    /// Found by `Runtime::start`.
    Startup,
    /// Added by `Runtime::add_plugin`.
    Runtime,
}

/// What `Runtime::add_plugin` does with a duplicate id, for the property test.
/// Only with `test-hooks`.
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestDuplicate {
    /// The id is free.
    Accept,
    /// The failed runtime plugin is replaced.
    Replace,
    /// The id is refused.
    Reject,
}

/// Applies the duplicate policy for the property test. Only with `test-hooks`.
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
pub fn test_duplicate_decision(existing: Option<(TestOrigin, &LoadStatus)>) -> TestDuplicate {
    let existing = existing.map(|(origin, status)| {
        (
            match origin {
                TestOrigin::Startup => PluginOrigin::Startup,
                TestOrigin::Runtime => PluginOrigin::Runtime,
            },
            status,
        )
    });
    match duplicate_decision(existing) {
        DuplicateDecision::Accept => TestDuplicate::Accept,
        DuplicateDecision::Replace => TestDuplicate::Replace,
        DuplicateDecision::Reject => TestDuplicate::Reject,
    }
}

pub(crate) fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "unknown panic payload".to_owned()
    }
}

/// Replaces the plugin directory and every other absolute path in a diagnostic.
pub(crate) fn scrub_diagnostic(diagnostic: &mut Diagnostic, dir: &std::path::Path) {
    let prefix = dir.display().to_string();
    diagnostic.message = scrub_paths(&diagnostic.message, &prefix);
    if let Some(traceback) = &diagnostic.traceback {
        diagnostic.traceback = Some(scrub_paths(traceback, &prefix));
    }
    if diagnostic.file.is_none() {
        let (file, line, message) = crate::diagnostics::locate(&diagnostic.message);
        if file.is_some() {
            diagnostic.file = file;
            diagnostic.line = line;
            diagnostic.message = message;
        }
    }
}

/// Removes `prefix` and replaces other absolute paths with `<path>`.
fn scrub_paths(text: &str, prefix: &str) -> String {
    let mut text = text
        .replace(&format!("{prefix}/"), "")
        .replace(&format!("{prefix}\\"), "")
        .replace(prefix, "");
    text = scrub_windows_drives(&text);
    for pattern in ['/', '\\'] {
        text = scrub_separator(&text, pattern);
    }
    text
}

/// Replaces `C:\…` and `C:/…` tokens with `<path>`.
fn scrub_windows_drives(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        let drive = index + 2 < chars.len()
            && chars[index].is_ascii_alphabetic()
            && chars[index + 1] == ':'
            && (chars[index + 2] == '\\' || chars[index + 2] == '/')
            && (index == 0
                || chars[index - 1].is_whitespace()
                || "([\"'".contains(chars[index - 1]));
        if drive {
            out.push_str("<path>");
            index += 2;
            while index < chars.len()
                && !chars[index].is_whitespace()
                && !")]\"',;".contains(chars[index])
            {
                index += 1;
            }
        } else {
            out.push(chars[index]);
            index += 1;
        }
    }
    out
}

fn scrub_separator(text: &str, separator: char) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.char_indices().peekable();
    let mut copy_from = 0;
    while let Some((index, character)) = chars.next() {
        let starts = character == separator
            && (index == 0
                || text[..index].chars().next_back().is_some_and(|previous| {
                    previous.is_whitespace() || "([\"'".contains(previous)
                }));
        if !starts {
            continue;
        }
        // Only a path with a further separator is an absolute filesystem path;
        // `/x` inside a message is the model's own text, not a native path.
        let mut end = index + character.len_utf8();
        let mut has_more = false;
        let mut lookahead = text[end..].char_indices();
        for (offset, next) in lookahead.by_ref() {
            if next.is_whitespace() || ")]\"',;".contains(next) {
                break;
            }
            if next == separator {
                has_more = true;
            }
            end = index + character.len_utf8() + offset + next.len_utf8();
        }
        if !has_more {
            continue;
        }
        out.push_str(&text[copy_from..index]);
        out.push_str("<path>");
        while let Some((next_index, _)) = chars.peek().copied() {
            if next_index >= end {
                break;
            }
            chars.next();
        }
        copy_from = end;
    }
    out.push_str(&text[copy_from..]);
    out
}

#[cfg(feature = "test-hooks")]
static LIVE_WORKERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Number of live worker threads. Exists only with the `test-hooks` feature.
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
pub fn live_worker_threads() -> usize {
    LIVE_WORKERS.load(Ordering::SeqCst)
}

#[cfg(feature = "test-hooks")]
pub(crate) struct WorkerCount;

#[cfg(feature = "test-hooks")]
impl WorkerCount {
    pub(crate) fn enter() -> Self {
        LIVE_WORKERS.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

#[cfg(feature = "test-hooks")]
impl Drop for WorkerCount {
    fn drop(&mut self) {
        LIVE_WORKERS.fetch_sub(1, Ordering::SeqCst);
    }
}
