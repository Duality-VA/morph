//! The worker thread: owns one plugin's Lua state and serves requests.
//!
//! Why this file exists: Lua state is not Send, so exactly one thread must own each plugin state and serialise its requests.

use std::cell::Cell;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender};
use std::thread::JoinHandle;

use mlua::{Lua, RegistryKey};
use tokio::sync::mpsc::UnboundedSender;

use crate::budget::{BudgetGuard, BudgetKind, Phase, limits_for};
use crate::diagnostics::{Diagnostic, Severity};
use crate::error::RuntimeError;
use crate::manifest::PluginId;
use crate::protocol::{Envelope, Queued, Reply, Request, RequestClass, Response};
use crate::runtime::{
    LoadStatus, Shared, TestConfig, mark_failed, panic_message, protocol, record,
};
use crate::sandbox::{self, SandboxContext};

pub(crate) fn spawn(
    plugin: PluginId,
    dir: PathBuf,
    entry: String,
    shared: Arc<Shared>,
    responses: UnboundedSender<Response>,
    test: TestConfig,
) -> std::io::Result<(Sender<Envelope>, JoinHandle<()>)> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let thread_name = plugin.as_str().to_owned();
    let join = std::thread::Builder::new()
        .name(thread_name)
        .spawn(move || run(plugin, dir, entry, shared, responses, receiver, test))?;
    Ok((sender, join))
}

struct WorkerState {
    lua: Option<Lua>,
    plugin_table: Option<RegistryKey>,
    phase: Rc<Cell<Option<Phase>>>,
    tripped: Rc<Cell<Option<BudgetKind>>>,
    test_hooks: bool,
}

fn run(
    plugin: PluginId,
    dir: PathBuf,
    entry: String,
    shared: Arc<Shared>,
    responses: UnboundedSender<Response>,
    receiver: Receiver<Envelope>,
    test: TestConfig,
) {
    let _guard = ExitGuard {
        plugin: plugin.clone(),
        shared: Arc::clone(&shared),
    };

    #[cfg(feature = "test-hooks")]
    let _worker_count = crate::runtime::WorkerCount::enter();

    if test.hooks {
        #[cfg(feature = "test-hooks")]
        if let Some(fault) = test.fault {
            match fault {
                crate::runtime::TestFault::PanicBeforeLoop => {
                    panic!("test fault: panic before the request loop")
                }
                crate::runtime::TestFault::ExitBeforeLoop => return,
            }
        }
    }

    let mut state = WorkerState {
        lua: None,
        plugin_table: None,
        phase: Rc::new(Cell::new(None)),
        tripped: Rc::new(Cell::new(None)),
        test_hooks: test.hooks,
    };
    let mut queue: VecDeque<Queued> = VecDeque::new();
    let mut arrival = 0_u64;

    loop {
        if queue.is_empty() {
            match receiver.recv() {
                Ok(envelope) => {
                    queue.push_back(Queued {
                        arrival,
                        class: RequestClass::of(&envelope.request),
                        envelope,
                    });
                    arrival += 1;
                }
                Err(_) => break,
            }
        }
        while let Ok(envelope) = receiver.try_recv() {
            queue.push_back(Queued {
                arrival,
                class: RequestClass::of(&envelope.request),
                envelope,
            });
            arrival += 1;
        }
        let Some(queued) = next_request(&mut queue) else {
            continue;
        };
        let Envelope { seq, request } = queued.envelope;

        if shared.shutting_down.load(Ordering::SeqCst) && !matches!(request, Request::Shutdown) {
            let result = Err(protocol(&plugin, "runtime is shutting down"));
            let _ = responses.send(Response {
                plugin: plugin.clone(),
                seq,
                result,
            });
            continue;
        }

        let result = catch_unwind(AssertUnwindSafe(|| {
            handle(&mut state, &plugin, &dir, &entry, &shared, request)
        }));

        match result {
            Ok(result) => {
                let stopping = matches!(&result, Ok(Reply::Stopped));
                let _ = responses.send(Response {
                    plugin: plugin.clone(),
                    seq,
                    result,
                });
                if stopping {
                    break;
                }
            }
            Err(payload) => {
                let message = panic_message(payload.as_ref());
                let error = protocol(&plugin, format!("worker panicked: {message}"));
                let _ = responses.send(Response {
                    plugin: plugin.clone(),
                    seq,
                    result: Err(error),
                });
                mark_failed(&shared, &plugin, message);
                state.plugin_table = None;
                if let Some(lua) = state.lua.take() {
                    let _ = catch_unwind(AssertUnwindSafe(move || drop(lua)));
                }
                break;
            }
        }
    }
}

fn next_request(queue: &mut VecDeque<Queued>) -> Option<Queued> {
    let index = queue
        .iter()
        .enumerate()
        .min_by_key(|(_, queued)| (queued.class.priority(), queued.arrival))
        .map(|(index, _)| index)?;
    queue.remove(index)
}

fn handle(
    state: &mut WorkerState,
    plugin: &PluginId,
    dir: &std::path::Path,
    entry: &str,
    shared: &Arc<Shared>,
    request: Request,
) -> Result<Reply, RuntimeError> {
    match request {
        Request::Load => load(state, plugin, dir, entry, shared),
        Request::Reload => reload(state, plugin, dir, entry, shared),
        Request::Shutdown => {
            state.plugin_table = None;
            state.lua = None;
            set_status(shared, plugin, LoadStatus::Stopped);
            Ok(Reply::Stopped)
        }
        other => Err(protocol(
            plugin,
            format!("{} is not supported yet", other.kind()),
        )),
    }
}

fn load(
    state: &mut WorkerState,
    plugin: &PluginId,
    dir: &std::path::Path,
    entry: &str,
    shared: &Arc<Shared>,
) -> Result<Reply, RuntimeError> {
    if state.lua.is_some() {
        return Err(protocol(plugin, "plugin is already loaded"));
    }
    load_fresh(state, plugin, dir, entry, shared)?;
    Ok(Reply::Loaded)
}

fn reload(
    state: &mut WorkerState,
    plugin: &PluginId,
    dir: &std::path::Path,
    entry: &str,
    shared: &Arc<Shared>,
) -> Result<Reply, RuntimeError> {
    state.plugin_table = None;
    state.lua = None;
    load_fresh(state, plugin, dir, entry, shared)?;
    Ok(Reply::Reloaded)
}

fn load_fresh(
    state: &mut WorkerState,
    plugin: &PluginId,
    dir: &std::path::Path,
    entry: &str,
    shared: &Arc<Shared>,
) -> Result<(), RuntimeError> {
    set_status(shared, plugin, LoadStatus::Loading);

    let context = SandboxContext {
        plugin: plugin.clone(),
        dir: dir.to_path_buf(),
        phase: Rc::clone(&state.phase),
        diagnostics: Arc::clone(&shared.diagnostics),
        tripped: Rc::clone(&state.tripped),
        test_hooks: state.test_hooks,
    };

    let lua = match sandbox::build(&context) {
        Ok(lua) => lua,
        Err(error) => {
            let runtime_error = RuntimeError::Load {
                plugin: plugin.clone(),
                message: error.to_string(),
            };
            fail(shared, plugin, &runtime_error, None);
            return Err(runtime_error);
        }
    };

    let Some(limits) = limits_for(Phase::Load) else {
        let error = protocol(plugin, "Load has no budget row");
        set_status(
            shared,
            plugin,
            LoadStatus::Failed {
                reason: error.to_string(),
            },
        );
        return Err(error);
    };

    state.phase.set(Some(Phase::Load));
    let guard = match BudgetGuard::enter(&lua, limits, Rc::clone(&state.tripped)) {
        Ok(guard) => guard,
        Err(error) => {
            state.phase.set(None);
            let runtime_error = RuntimeError::Load {
                plugin: plugin.clone(),
                message: error.to_string(),
            };
            fail(shared, plugin, &runtime_error, None);
            return Err(runtime_error);
        }
    };

    let result = sandbox::load_entry(&lua, dir, entry);
    let tripped = guard.tripped();
    drop(guard);
    state.phase.set(None);

    match result {
        Ok(table) => {
            let key = match lua.create_registry_value(table) {
                Ok(key) => key,
                Err(error) => {
                    let runtime_error = RuntimeError::Load {
                        plugin: plugin.clone(),
                        message: error.to_string(),
                    };
                    fail(shared, plugin, &runtime_error, None);
                    return Err(runtime_error);
                }
            };
            state.plugin_table = Some(key);
            state.lua = Some(lua);
            set_status(shared, plugin, LoadStatus::Loaded);
            Ok(())
        }
        Err(error) => {
            let traceback = traceback_of(&error);
            let runtime_error = classify_load(error, tripped, plugin);
            fail(shared, plugin, &runtime_error, traceback);
            Err(runtime_error)
        }
    }
}

fn is_memory_error(error: &mlua::Error) -> bool {
    match error {
        mlua::Error::MemoryError(_) => true,
        mlua::Error::CallbackError { cause, .. } => is_memory_error(cause),
        _ => false,
    }
}

fn classify_load(
    error: mlua::Error,
    tripped: Option<BudgetKind>,
    plugin: &PluginId,
) -> RuntimeError {
    if let Some(kind) = tripped {
        return RuntimeError::Budget {
            plugin: plugin.clone(),
            phase: Phase::Load,
            kind,
        };
    }
    if is_memory_error(&error) {
        return RuntimeError::Budget {
            plugin: plugin.clone(),
            phase: Phase::Load,
            kind: BudgetKind::Memory,
        };
    }
    RuntimeError::Load {
        plugin: plugin.clone(),
        message: error.to_string(),
    }
}

fn fail(shared: &Arc<Shared>, plugin: &PluginId, error: &RuntimeError, traceback: Option<String>) {
    let diagnostic = Diagnostic::for_plugin(
        plugin,
        Some(Phase::Load),
        Severity::Error,
        error.to_string(),
    )
    .with_traceback(traceback);
    shared
        .diagnostics
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .record(plugin, diagnostic);
    set_status(
        shared,
        plugin,
        LoadStatus::Failed {
            reason: error.to_string(),
        },
    );
}

fn traceback_of(error: &mlua::Error) -> Option<String> {
    match error {
        mlua::Error::CallbackError { traceback, .. } => Some(traceback.clone()),
        _ => None,
    }
}

fn set_status(shared: &Shared, plugin: &PluginId, status: LoadStatus) {
    let mut statuses = shared
        .status
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    statuses.insert(plugin.clone(), status);
    drop(statuses);
    shared.status_changed.notify_all();
}

struct ExitGuard {
    plugin: PluginId,
    shared: Arc<Shared>,
}

impl Drop for ExitGuard {
    fn drop(&mut self) {
        let reason = {
            let mut statuses = self
                .shared
                .status
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let terminal = matches!(
                statuses.get(&self.plugin),
                Some(LoadStatus::Failed { .. } | LoadStatus::Stopped)
            );
            if terminal {
                None
            } else {
                let reason = if std::thread::panicking() {
                    "worker panicked outside the request boundary"
                } else {
                    "worker exited unexpectedly"
                };
                statuses.insert(
                    self.plugin.clone(),
                    LoadStatus::Failed {
                        reason: reason.to_owned(),
                    },
                );
                Some(reason)
            }
        };

        if let Some(reason) = reason {
            record(&self.shared, &self.plugin, Severity::Error, reason);
        }
        self.shared.status_changed.notify_all();
    }
}
