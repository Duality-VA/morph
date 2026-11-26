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

use mlua::{Function, Lua, RegistryKey, Value};
#[cfg(feature = "test-hooks")]
use mlua::{MultiValue, Table};
use tokio::sync::mpsc::UnboundedSender;

use crate::bridge::{Bridge, CtxRequest};
use crate::budget::{BudgetGuard, BudgetKind, Phase, limits_for};
use crate::choice::{Normalised, ScoreInput, normalise};
use crate::contract::{self, ViewSlot};
use crate::diagnostics::{Diagnostic, Severity};
use crate::error::RuntimeError;
use crate::manifest::PluginId;
use crate::protocol::{
    Envelope, MatchesRequest, Message, Queued, Reply, Request, RequestClass, Response, ScoreReport,
};
use crate::runtime::{
    LoadStatus, Shared, TestConfig, clear_views, mark_failed, panic_message, protocol, record,
};
use crate::sandbox::{self, SandboxContext, is_memory_error};

pub(crate) fn spawn(
    plugin: PluginId,
    dir: PathBuf,
    entry: String,
    shared: Arc<Shared>,
    responses: UnboundedSender<Response>,
    test: TestConfig,
) -> std::io::Result<(Sender<Message>, JoinHandle<()>)> {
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
    views: Vec<ViewSlot>,
    bridge: Bridge,
    phase: Rc<Cell<Option<Phase>>>,
    tripped: Rc<Cell<Option<BudgetKind>>>,
    test_hooks: bool,
}

/// An owned snapshot of one Lua value. Only with `test-hooks`.
#[cfg(feature = "test-hooks")]
#[derive(Clone, Debug, PartialEq)]
pub enum TestValue {
    /// Nil.
    Nil,
    /// A boolean.
    Bool(bool),
    /// An integer.
    Integer(i64),
    /// A number.
    Number(f64),
    /// A string, as raw bytes.
    String(Vec<u8>),
    /// A table, with pairs sorted by key for stable comparison.
    Table(Vec<(TestValue, TestValue)>),
}

#[cfg(feature = "test-hooks")]
#[derive(Debug)]
pub(crate) struct TestCall {
    pub(crate) op: TestOp,
    pub(crate) reply: Sender<Result<TestValue, RuntimeError>>,
}

#[cfg(feature = "test-hooks")]
#[derive(Debug)]
pub(crate) enum TestOp {
    Call {
        function: String,
        phase: Phase,
        args: Vec<TestValue>,
    },
    Data,
    TableIdentity {
        id: String,
    },
    LuaMemory,
}

fn run(
    plugin: PluginId,
    dir: PathBuf,
    entry: String,
    shared: Arc<Shared>,
    responses: UnboundedSender<Response>,
    receiver: Receiver<Message>,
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
        views: Vec::new(),
        bridge: Bridge::default(),
        phase: Rc::new(Cell::new(None)),
        tripped: Rc::new(Cell::new(None)),
        test_hooks: test.hooks,
    };
    let mut queue: VecDeque<Queued> = VecDeque::new();
    let mut arrival = 0_u64;

    loop {
        if queue.is_empty() {
            match receiver.recv() {
                Ok(message) => accept(
                    message,
                    &mut state,
                    &plugin,
                    &shared,
                    &mut queue,
                    &mut arrival,
                ),
                Err(_) => break,
            }
        }
        while let Ok(message) = receiver.try_recv() {
            accept(
                message,
                &mut state,
                &plugin,
                &shared,
                &mut queue,
                &mut arrival,
            );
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

/// Takes one message from the channel. Data and test messages are handled
/// before the next queued Request (M2).
fn accept(
    message: Message,
    state: &mut WorkerState,
    plugin: &PluginId,
    shared: &Arc<Shared>,
    queue: &mut VecDeque<Queued>,
    arrival: &mut u64,
) {
    match message {
        Message::Request(envelope) => {
            queue.push_back(Queued {
                arrival: *arrival,
                class: RequestClass::of(&envelope.request),
                envelope,
            });
            *arrival += 1;
        }
        Message::Data(update) => {
            let lua = state.lua.take();
            if let Err(error) = state.bridge.apply(lua.as_ref(), update) {
                if let Some(lua) = &lua {
                    state.bridge.release(lua);
                }
                record(
                    shared,
                    plugin,
                    Severity::Error,
                    format!("cannot apply a data update: {error}"),
                );
            }
            state.lua = lua;
        }
        #[cfg(feature = "test-hooks")]
        Message::Test(call) => handle_test(state, plugin, call),
    }
}

#[cfg(feature = "test-hooks")]
fn handle_test(state: &mut WorkerState, plugin: &PluginId, call: TestCall) {
    let Some(lua) = state.lua.take() else {
        let _ = call
            .reply
            .send(Err(protocol(plugin, "plugin is not loaded")));
        return;
    };
    let result = test_inner(state, &lua, plugin, call.op);
    state.lua = Some(lua);
    let _ = call.reply.send(result);
}

#[cfg(feature = "test-hooks")]
fn test_inner(
    state: &mut WorkerState,
    lua: &Lua,
    plugin: &PluginId,
    op: TestOp,
) -> Result<TestValue, RuntimeError> {
    match op {
        TestOp::Call {
            function,
            phase,
            args,
        } => {
            let table: Table = match state.plugin_table.as_ref() {
                Some(key) => lua
                    .registry_value(key)
                    .map_err(|error| protocol(plugin, error.to_string()))?,
                None => return Err(protocol(plugin, "plugin is not loaded")),
            };
            let value: Value = table
                .raw_get(function.as_str())
                .map_err(|error| protocol(plugin, error.to_string()))?;
            let Value::Function(function) = value else {
                return Err(protocol(plugin, format!("{function} is not a function")));
            };
            let Some(limits) = limits_for(phase).or_else(|| limits_for(Phase::Load)) else {
                return Err(protocol(plugin, format!("{phase} has no budget row")));
            };
            let previous = state.phase.replace(Some(phase));
            let guard = match BudgetGuard::enter(lua, limits, Rc::clone(&state.tripped)) {
                Ok(guard) => guard,
                Err(error) => {
                    state.phase.set(previous);
                    return Err(protocol(plugin, error.to_string()));
                }
            };
            let arguments = match test_arguments(lua, &args) {
                Ok(arguments) => arguments,
                Err(error) => {
                    drop(guard);
                    state.phase.set(previous);
                    return Err(protocol(plugin, error.to_string()));
                }
            };
            let result = function.call::<MultiValue>(arguments);
            let tripped = guard.tripped();
            drop(guard);
            state.phase.set(previous);

            match result {
                Ok(values) => {
                    let value = values.into_iter().next().unwrap_or(Value::Nil);
                    test_value(value).map_err(|error| protocol(plugin, error.to_string()))
                }
                Err(_error) if tripped.is_some() => Err(RuntimeError::Budget {
                    plugin: plugin.clone(),
                    phase,
                    kind: tripped.unwrap_or(BudgetKind::Instructions),
                }),
                Err(error) => Err(protocol(plugin, error.to_string())),
            }
        }
        TestOp::Data => {
            let Some(key) = state.bridge.data.as_ref() else {
                return Ok(TestValue::Nil);
            };
            let table: Table = lua
                .registry_value(key)
                .map_err(|error| protocol(plugin, error.to_string()))?;
            test_value(Value::Table(table)).map_err(|error| protocol(plugin, error.to_string()))
        }
        TestOp::LuaMemory => Ok(TestValue::Integer(lua.used_memory() as i64)),
        TestOp::TableIdentity { id } => {
            let Some(key) = state.bridge.tables.as_ref() else {
                return Ok(TestValue::Nil);
            };
            let tables: Table = lua
                .registry_value(key)
                .map_err(|error| protocol(plugin, error.to_string()))?;
            let value: Value = tables
                .raw_get(id.as_str())
                .map_err(|error| protocol(plugin, error.to_string()))?;
            match value {
                Value::Table(table) => Ok(TestValue::Integer(table.to_pointer() as usize as i64)),
                _ => Ok(TestValue::Nil),
            }
        }
    }
}

#[cfg(feature = "test-hooks")]
fn test_arguments(lua: &Lua, args: &[TestValue]) -> mlua::Result<MultiValue> {
    let mut values = MultiValue::new();
    for value in args {
        values.push_back(test_lua_value(lua, value)?);
    }
    Ok(values)
}

#[cfg(feature = "test-hooks")]
fn test_lua_value(lua: &Lua, value: &TestValue) -> mlua::Result<Value> {
    Ok(match value {
        TestValue::Nil => Value::Nil,
        TestValue::Bool(value) => Value::Boolean(*value),
        TestValue::Integer(value) => Value::Integer(*value),
        TestValue::Number(value) => Value::Number(*value),
        TestValue::String(bytes) => Value::String(lua.create_string(bytes)?),
        TestValue::Table(pairs) => {
            let table = lua.create_table()?;
            for (key, value) in pairs {
                table.raw_set(test_lua_value(lua, key)?, test_lua_value(lua, value)?)?;
            }
            Value::Table(table)
        }
    })
}

#[cfg(feature = "test-hooks")]
fn test_value(value: Value) -> mlua::Result<TestValue> {
    Ok(match value {
        Value::Nil => TestValue::Nil,
        Value::Boolean(value) => TestValue::Bool(value),
        Value::Integer(value) => TestValue::Integer(value),
        Value::Number(value) => TestValue::Number(value),
        Value::String(value) => TestValue::String(value.as_bytes().to_vec()),
        Value::Table(table) => {
            let mut pairs = Vec::new();
            for pair in table.pairs::<Value, Value>() {
                let (key, value) = pair?;
                pairs.push((test_value(key)?, test_value(value)?));
            }
            pairs.sort_by(|(left, _), (right, _)| test_cmp(left, right));
            TestValue::Table(pairs)
        }
        other => TestValue::String(other.type_name().as_bytes().to_vec()),
    })
}

#[cfg(feature = "test-hooks")]
fn test_cmp(left: &TestValue, right: &TestValue) -> std::cmp::Ordering {
    use TestValue::{Bool, Integer, Nil, Number, String, Table};
    use std::cmp::Ordering;

    fn rank(value: &TestValue) -> u8 {
        match value {
            Nil => 0,
            Bool(_) => 1,
            Integer(_) | Number(_) => 2,
            String(_) => 3,
            Table(_) => 4,
        }
    }

    match (left, right) {
        (Nil, Nil) => Ordering::Equal,
        (Bool(left), Bool(right)) => left.cmp(right),
        (Integer(left), Integer(right)) => left.cmp(right),
        (Number(left), Number(right)) => left.total_cmp(right),
        (Integer(left), Number(right)) => (*left as f64).total_cmp(right),
        (Number(left), Integer(right)) => left.total_cmp(&(*right as f64)),
        (String(left), String(right)) => left.cmp(right),
        (Table(left), Table(right)) => {
            for ((left_key, left_value), (right_key, right_value)) in left.iter().zip(right.iter())
            {
                let order =
                    test_cmp(left_key, right_key).then_with(|| test_cmp(left_value, right_value));
                if order != Ordering::Equal {
                    return order;
                }
            }
            left.len().cmp(&right.len())
        }
        _ => rank(left).cmp(&rank(right)),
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
        Request::Matches(request) => matches(state, plugin, shared, request),
        Request::Shutdown => {
            state.plugin_table = None;
            state.views.clear();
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

fn matches(
    state: &mut WorkerState,
    plugin: &PluginId,
    shared: &Arc<Shared>,
    request: MatchesRequest,
) -> Result<Reply, RuntimeError> {
    let Some(lua) = state.lua.as_ref() else {
        return Err(protocol(plugin, "plugin is not loaded"));
    };
    let ctx = Bridge::build_ctx(
        lua,
        CtxRequest {
            location: &request.location,
            sample: &request.sample,
        },
    )
    .map_err(|error| protocol(plugin, format!("cannot build ctx: {error}")))?;

    let phase = Rc::clone(&state.phase);
    let tripped = Rc::clone(&state.tripped);
    let mut scores = Vec::new();
    for slot in &state.views {
        let function: Function = match lua.registry_value(&slot.matches) {
            Ok(function) => function,
            Err(error) => {
                match_diagnostic(
                    shared,
                    plugin,
                    &slot.info.address,
                    Severity::Error,
                    format!("matches could not be read: {error}"),
                    None,
                );
                scores.push((slot.info.address.clone(), 0.0));
                continue;
            }
        };
        let Some(limits) = limits_for(Phase::Matches) else {
            return Err(protocol(plugin, "Matches has no budget row"));
        };

        phase.set(Some(Phase::Matches));
        let guard = match BudgetGuard::enter(lua, limits, Rc::clone(&tripped)) {
            Ok(guard) => guard,
            Err(error) => {
                phase.set(None);
                match_diagnostic(
                    shared,
                    plugin,
                    &slot.info.address,
                    Severity::Error,
                    format!("matches could not start: {error}"),
                    None,
                );
                scores.push((slot.info.address.clone(), 0.0));
                continue;
            }
        };
        let result = function.call::<Value>(ctx.clone());
        let tripped_kind = guard.tripped();
        drop(guard);
        phase.set(None);

        let score = match result {
            Ok(value) => {
                let input = match value {
                    Value::Boolean(value) => ScoreInput::Bool(value),
                    Value::Integer(value) => ScoreInput::Number(value as f64),
                    Value::Number(value) => ScoreInput::Number(value),
                    other => ScoreInput::Other(other.type_name()),
                };
                match normalise(&input) {
                    Normalised::Score(score) => score,
                    Normalised::Clamped { score, value } => {
                        match_diagnostic(
                            shared,
                            plugin,
                            &slot.info.address,
                            Severity::Warning,
                            format!("matches returned {value}, which was clamped to {score}"),
                            None,
                        );
                        score
                    }
                    Normalised::Invalid { reason } => {
                        match_diagnostic(
                            shared,
                            plugin,
                            &slot.info.address,
                            Severity::Error,
                            format!("matches {reason}"),
                            None,
                        );
                        0.0
                    }
                }
            }
            Err(error) => {
                let traceback = traceback_of(&error);
                let message = match tripped_kind {
                    Some(kind) => format!("matches exceeded its {kind} budget"),
                    None => format!("matches failed: {error}"),
                };
                match_diagnostic(
                    shared,
                    plugin,
                    &slot.info.address,
                    Severity::Error,
                    message,
                    traceback,
                );
                0.0
            }
        };
        scores.push((slot.info.address.clone(), score));
    }

    Ok(Reply::Scored(ScoreReport {
        session: request.session,
        scores,
    }))
}

fn match_diagnostic(
    shared: &Shared,
    plugin: &PluginId,
    address: &crate::view::ViewAddress,
    severity: Severity,
    message: String,
    traceback: Option<String>,
) {
    let diagnostic = Diagnostic::for_plugin(plugin, Some(Phase::Matches), severity, message)
        .with_view(address.view().as_str())
        .with_traceback(traceback);
    shared
        .diagnostics
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .record(plugin, diagnostic);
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
    state.views.clear();
    state.lua = None;
    // The bridge holds RegistryKeys of the Lua state being dropped; a Data
    // patch that lands before the next Snapshot would fail against them.
    state.bridge = Bridge::default();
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
        ids: Arc::clone(&shared.ids),
        fs: shared.fs.clone(),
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
            let validated = match contract::validate(&lua, plugin, &table, &shared.diagnostics) {
                Ok(validated) => validated,
                Err(error) => {
                    fail(shared, plugin, &error, None);
                    return Err(error);
                }
            };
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
            state.views = validated.slots;
            shared
                .views
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(plugin.clone(), validated.infos);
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
    if matches!(status, LoadStatus::Failed { .. } | LoadStatus::Stopped) {
        clear_views(shared, plugin);
    }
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
                clear_views(&self.shared, &self.plugin);
                Some(reason)
            }
        };

        if let Some(reason) = reason {
            record(&self.shared, &self.plugin, Severity::Error, reason);
        }
        self.shared.status_changed.notify_all();
    }
}
