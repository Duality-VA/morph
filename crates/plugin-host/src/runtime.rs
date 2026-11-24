//! The runtime handle: discovery, worker lifecycle, requests, and diagnostics.
//!
//! Why this file exists: callers need one owned handle that starts, tracks, reloads and shuts down every plugin.

use std::any::Any;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::diagnostics::{Diagnostic, DiagnosticStore, Severity};
use crate::discovery::discover;
use crate::error::RuntimeError;
use crate::manifest::{Manifest, PluginId};
use crate::protocol::{Envelope, Request, Response, Seq};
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

/// How the runtime is configured.
#[derive(Clone, Debug, Default)]
pub struct RuntimeConfig {
    /// Ordered plugin roots; earlier roots win on duplicate ids.
    pub plugin_roots: Vec<PathBuf>,
    /// Installs `__test` in the sandbox. Exists only with the `test-hooks` feature.
    #[cfg(feature = "test-hooks")]
    pub test_hooks: bool,
    /// Faults injected for tests, keyed by plugin id. Only with `test-hooks`.
    #[cfg(feature = "test-hooks")]
    pub test_faults: BTreeMap<String, TestFault>,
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

pub(crate) struct Shared {
    pub(crate) status: Mutex<BTreeMap<PluginId, LoadStatus>>,
    pub(crate) status_changed: Condvar,
    pub(crate) diagnostics: Arc<Mutex<DiagnosticStore>>,
    pub(crate) shutting_down: AtomicBool,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct TestConfig {
    pub(crate) hooks: bool,
    #[cfg(feature = "test-hooks")]
    pub(crate) fault: Option<TestFault>,
}

struct PluginMeta {
    manifest: Manifest,
    dir: PathBuf,
    test: TestConfig,
}

struct Worker {
    sender: Sender<Envelope>,
    join: Option<JoinHandle<()>>,
}

/// The plugin runtime: one worker per loaded plugin.
pub struct Runtime {
    shared: Arc<Shared>,
    plugins: Vec<PluginMeta>,
    workers: BTreeMap<PluginId, Worker>,
    responses: UnboundedSender<Response>,
    seqs: BTreeMap<PluginId, u64>,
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
            shutting_down: AtomicBool::new(false),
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
            .send(Envelope { seq, request })
            .map_err(|_| protocol(plugin, "worker is not running"))?;
        Ok(seq)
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
        self.send(plugin, Request::Reload)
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

    fn status(&self, plugin: &PluginId) -> LoadStatus {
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

    fn shutdown_inner(&mut self) -> ShutdownReport {
        self.shared.shutting_down.store(true, Ordering::SeqCst);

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
            let _ = worker.sender.send(Envelope {
                seq: Seq::new(*counter),
                request: Request::Shutdown,
            });
        }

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
        }
    }
    #[cfg(not(feature = "test-hooks"))]
    {
        let _ = (config, plugin);
        TestConfig { hooks: false }
    }
}

pub(crate) fn mark_failed(shared: &Shared, plugin: &PluginId, reason: String) {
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
