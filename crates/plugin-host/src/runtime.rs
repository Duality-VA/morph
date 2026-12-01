//! The runtime handle: discovery, worker lifecycle, requests, and diagnostics.
//!
//! Why this file exists: callers need one owned handle that starts, tracks, reloads and shuts down every plugin.

use std::any::Any;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::diagnostics::{Diagnostic, DiagnosticStore, Severity};
use crate::discovery::discover;
use crate::error::RuntimeError;
use crate::manifest::{Manifest, PluginId};
use crate::protocol::{Envelope, Message, Request, Response, Seq};
use crate::worker;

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
pub(crate) const DATA_ENTRY_CAP: usize = 100_000;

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
}

struct Worker {
    sender: Sender<Message>,
    join: Option<JoinHandle<()>>,
}

/// The plugin runtime: one worker per loaded plugin.
pub struct Runtime {
    pub(crate) shared: Arc<Shared>,
    plugins: Vec<PluginMeta>,
    workers: BTreeMap<PluginId, Worker>,
    responses: UnboundedSender<Response>,
    seqs: BTreeMap<PluginId, u64>,
    pub(crate) instances: crate::instance::InstanceIds,
    pub(crate) pending: BTreeMap<(PluginId, Seq), crate::location::Pending>,
    pub(crate) scrape_cache: crate::scrape::cache::ScrapeCache,
    /// The outstanding `Reload` Sequence_Number per plugin.
    pub(crate) reloads: BTreeMap<PluginId, Seq>,
    pub(crate) location: crate::location::LocationState,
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
                    Diagnostic::for_plugin(
                        &id,
                        None,
                        Severity::Warning,
                        format!("unknown manifest key {:?}", warning.key),
                    ),
                );
            }
            plugins.push(PluginMeta {
                manifest: discovered.manifest,
                dir: discovered.dir,
                test: test_config(&config, &id),
            });
        }
        for diagnostic in discovery.diagnostics {
            diagnostics.record_runtime(diagnostic);
        }

        let shared = Arc::new(Shared {
            status: Mutex::new(statuses),
            status_changed: Condvar::new(),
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
            seqs.insert(id.clone(), 0);
            let test = meta.test;
            match worker::spawn(
                id.clone(),
                meta.dir.clone(),
                meta.manifest.entry().to_owned(),
                Arc::clone(&shared),
                responses.clone(),
                test,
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
                    mark_failed(&shared, &id, format!("cannot spawn the worker: {error}"));
                }
            }
        }

        let mut runtime = Self {
            shared,
            plugins,
            workers,
            responses,
            seqs,
            instances: crate::instance::InstanceIds::default(),
            pending: BTreeMap::new(),
            scrape_cache: crate::scrape::cache::ScrapeCache::new(),
            reloads: BTreeMap::new(),
            location: crate::location::LocationState::default(),
        };

        let ids: Vec<PluginId> = runtime.workers.keys().cloned().collect();
        for id in ids {
            if let Err(error) = runtime.send(&id, Request::Load) {
                mark_failed(&runtime.shared, &id, error.to_string());
            }
        }
        runtime.wait_until_loaded();
        (runtime, receiver)
    }

    /// Every registered view, sorted by address.
    pub fn views(&self) -> Vec<crate::view::ViewInfo> {
        let views = self
            .shared
            .views
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut all: Vec<_> = views.values().flatten().cloned().collect();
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
                }
            })
            .collect()
    }

    /// Assigns the next sequence number and queues `request`.
    pub fn send(&mut self, plugin: &PluginId, request: Request) -> Result<Seq, RuntimeError> {
        let Some(worker) = self.workers.get(plugin) else {
            return Err(protocol(plugin, "unknown plugin"));
        };
        if worker.join.as_ref().is_some_and(JoinHandle::is_finished) {
            return Err(protocol(plugin, "worker is not running"));
        }
        if self.status(plugin) == LoadStatus::Stopped {
            return Err(protocol(plugin, "worker has stopped"));
        }

        let counter = self.seqs.entry(plugin.clone()).or_insert(0);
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
        let Some(worker) = self.workers.get(plugin) else {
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
        let store = self
            .shared
            .diagnostics
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        store
            .snapshot(plugin)
            .ok_or_else(|| protocol(plugin, "unknown plugin"))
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

    /// An owned snapshot of diagnostics that cannot be attributed to a plugin.
    pub fn runtime_diagnostics(&self) -> Vec<Diagnostic> {
        self.shared
            .diagnostics
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .runtime_snapshot()
    }

    /// Worker threads not yet joined.
    pub fn live_workers(&self) -> usize {
        self.workers
            .values()
            .filter(|worker| worker.join.as_ref().is_some_and(|join| !join.is_finished()))
            .count()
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

        let (sender, join) = worker::spawn(
            plugin.clone(),
            dir,
            entry,
            Arc::clone(&self.shared),
            self.responses.clone(),
            test,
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
            loop {
                if join.is_finished() {
                    let outcome = match join.join() {
                        Ok(()) => JoinOutcome::Clean,
                        Err(payload) => {
                            let message = panic_message(payload.as_ref());
                            record(
                                &self.shared,
                                &id,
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
                    break;
                }
                if started.elapsed() >= deadline {
                    // Dropping a `JoinHandle` detaches its thread instead of joining.
                    drop(join);
                    live_workers += 1;
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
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
            let counter = self.seqs.entry(id.clone()).or_insert(0);
            *counter += 1;
            let _ = worker.sender.send(Message::Request(Envelope {
                seq: Seq::new(*counter),
                request: Request::Shutdown,
            }));
        }
    }

    fn shutdown_inner(&mut self) -> ShutdownReport {
        self.shared.shutting_down.store(true, Ordering::SeqCst);
        self.request_shutdown();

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

        ShutdownReport {
            joins,
            live_workers: self.live_workers(),
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if self.workers.values().any(|worker| worker.join.is_some()) {
            let _ = self.shutdown_inner();
        }
    }
}

fn test_config(config: &RuntimeConfig, plugin: &PluginId) -> TestConfig {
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

pub(crate) fn mark_failed(shared: &Shared, plugin: &PluginId, reason: String) {
    clear_views(shared, plugin);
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

pub(crate) fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "unknown panic payload".to_owned()
    }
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
