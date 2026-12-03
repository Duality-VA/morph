//! The worker thread: owns one plugin's Lua state and serves requests.
//!
//! Why this file exists: Lua state is not Send, so exactly one thread must own each plugin state and serialise its requests.

use std::cell::Cell;
use std::collections::{HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Instant;

#[cfg(feature = "test-hooks")]
use mlua::MultiValue;
use mlua::{Function, Lua, RegistryKey, Table, Value};
use tokio::sync::mpsc::UnboundedSender;

use crate::bridge::{Bridge, CtxRequest};
use crate::budget::{BudgetGuard, BudgetKind, CallMeter, Phase, PhaseLimits, limits_for};
use crate::choice::{Normalised, ScoreInput, normalise};
use crate::contract::{self, ViewSlot};
use crate::convert;
use crate::convert::elements::WarningReason;
use crate::diagnostics::{Diagnostic, Severity};
use crate::error::RuntimeError;
use crate::instance::ViewInstanceId;
use crate::manifest::PluginId;
use crate::protocol::{
    Envelope, MatchesRequest, Message, Queued, Reply, Request, RequestClass, Response, ScoreReport,
    SkipReason, StateChange,
};
use crate::runtime::{
    LoadStatus, Shared, TestConfig, clear_views, mark_failed, panic_message, protocol, record,
};
use crate::sandbox::{self, SandboxContext, is_memory_error};
use view_model::field::FieldRef;
use view_model::icon::{IconName, ViewIcon};

/// The per-worker settings the runtime passes when it spawns a thread.
#[derive(Clone, Default)]
pub(crate) struct SpawnOptions {
    pub(crate) test: TestConfig,
    /// The worker's generation; an older generation must not write shared state.
    pub(crate) generation: u64,
    /// Which slot's responses this worker sends.
    pub(crate) slot: crate::protocol::Slot,
    /// The Permissions in effect when the worker starts (Requirement 47.2).
    pub(crate) permissions: crate::permissions::PermissionSet,
}

pub(crate) fn spawn(
    plugin: PluginId,
    dir: PathBuf,
    entry: String,
    shared: Arc<Shared>,
    responses: UnboundedSender<Response>,
    options: SpawnOptions,
) -> std::io::Result<(Sender<Message>, JoinHandle<()>)> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let thread_name = plugin.as_str().to_owned();
    let join = std::thread::Builder::new()
        .name(thread_name)
        .spawn(move || run(plugin, dir, entry, shared, responses, receiver, options))?;
    Ok((sender, join))
}

struct WorkerState {
    lua: Option<Lua>,
    plugin_table: Option<RegistryKey>,
    views: Vec<ViewSlot>,
    bridge: Bridge,
    phase: Rc<Cell<Option<Phase>>>,
    tripped: Rc<Cell<Option<BudgetKind>>>,
    call_meter: Rc<CallMeter>,
    /// The Permissions in effect. The SandboxContext shares this cell.
    permissions: Rc<std::cell::RefCell<crate::permissions::PermissionSet>>,
    /// The Host_Action tables issued in the current `render`.
    issued_host_actions: Rc<std::cell::RefCell<HashSet<usize>>>,
    instance: Option<WorkerInstance>,
    test_hooks: bool,
    /// Multiplies every Phase's wall-clock limit; 1 outside the tests that set it.
    wall_clock_scale: u32,
    /// The generation this worker belongs to; an older generation must not
    /// write shared status or views.
    generation: u64,
    /// The slot whose status and views this worker writes.
    slot: crate::protocol::Slot,
}

/// The limits for `phase`, with the test-only wall-clock widening applied.
fn phase_limits(scale: u32, phase: Phase) -> Option<PhaseLimits> {
    limits_for(phase).map(|limits| PhaseLimits {
        wall_clock: limits.wall_clock.map(|limit| limit.saturating_mul(scale)),
        ..limits
    })
}

/// One live View_Instance on the worker.
struct WorkerInstance {
    id: ViewInstanceId,
    view: usize,
    /// The View_State; a nil state is still a registry value.
    state: Option<RegistryKey>,
    /// Conversion warnings already recorded for this instance (C-10).
    warned: HashSet<(String, String, String)>,
    last_render_start: Option<Instant>,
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

/// The result of converting a Definition through the real Lua path.
#[cfg(feature = "test-hooks")]
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum TestConversion {
    /// The converted tree.
    Node(view_model::node::ViewNode),
    /// The Converter rejected the Definition.
    Rejected {
        /// The rejection, naming the Element_Path.
        message: String,
    },
}

#[cfg(feature = "test-hooks")]
#[derive(Debug)]
pub(crate) struct TestConvertCall {
    pub(crate) function: String,
    pub(crate) reply: Sender<Result<TestConversion, RuntimeError>>,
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
    options: SpawnOptions,
) {
    let generation = options.generation;
    let slot = options.slot;
    let permissions = options.permissions.clone();
    let test = options.test;
    let _guard = ExitGuard {
        plugin: plugin.clone(),
        shared: Arc::clone(&shared),
        generation,
        slot,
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
        call_meter: CallMeter::new(),
        permissions: Rc::new(std::cell::RefCell::new(permissions)),
        issued_host_actions: Rc::new(std::cell::RefCell::new(HashSet::new())),
        instance: None,
        test_hooks: test.hooks,
        wall_clock_scale: test.wall_clock_scale.unwrap_or(1),
        generation,
        slot,
    };
    let mut queue: VecDeque<Queued> = VecDeque::new();
    let mut arrival = 0_u64;
    let spacing = crate::schedule::spacing(test.render_spacing);
    let mut parked: Option<(Instant, Queued)> = None;

    loop {
        if queue.is_empty() && parked.is_none() {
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

        // R6.6: several queued Renders for one View_Instance collapse into the
        // newest; each older one is answered superseded without running Lua.
        for superseded in crate::schedule::collapse_renders(&mut queue) {
            let _ = responses.send(Response {
                plugin: plugin.clone(),
                slot: options.slot,
                seq: superseded.envelope.seq,
                result: Ok(Reply::Skipped {
                    reason: SkipReason::Superseded,
                }),
            });
        }

        let instance_id = |queued: &Queued| match &queued.envelope.request {
            Request::Render(request) => Some(request.instance),
            _ => None,
        };
        // A newer Render for the parked instance supersedes the parked one.
        if let Some((_, parked_request)) = parked.as_ref()
            && let Some(instance) = instance_id(parked_request)
            && queue
                .iter()
                .any(|queued| instance_id(queued) == Some(instance))
            && let Some((_, superseded)) = parked.take()
        {
            let _ = responses.send(Response {
                plugin: plugin.clone(),
                slot: options.slot,
                seq: superseded.envelope.seq,
                result: Ok(Reply::Skipped {
                    reason: SkipReason::Superseded,
                }),
            });
        }

        let mut current: Option<Queued> = None;
        if let Some((due, parked_request)) = parked.take() {
            if Instant::now() >= due {
                // A due Render joins the merged FIFO at its original arrival.
                queue.push_back(parked_request);
            } else {
                parked = Some((due, parked_request));
            }
        }
        if let Some(queued) = crate::schedule::next_request(&mut queue) {
            let mut park = None;
            if let Some(instance) = instance_id(&queued) {
                let last_start = state
                    .instance
                    .as_ref()
                    .filter(|live| live.id == instance)
                    .and_then(|live| live.last_render_start);
                let now = Instant::now();
                if !crate::schedule::is_due(last_start, spacing, now) {
                    let due = crate::schedule::due_at(last_start, spacing, now);
                    park = Some((due, queued.clone()));
                }
            }
            if let Some((due, queued)) = park {
                if let Some((_, superseded)) = parked.take() {
                    let _ = responses.send(Response {
                        plugin: plugin.clone(),
                        slot: options.slot,
                        seq: superseded.envelope.seq,
                        result: Ok(Reply::Skipped {
                            reason: SkipReason::Superseded,
                        }),
                    });
                }
                parked = Some((due, queued));
            } else {
                current = Some(queued);
            }
        }

        let Some(queued) = current else {
            if let Some((due, _)) = parked {
                let wait = due.saturating_duration_since(Instant::now());
                if wait.is_zero() {
                    continue;
                }
                match receiver.recv_timeout(wait) {
                    Ok(message) => accept(
                        message,
                        &mut state,
                        &plugin,
                        &shared,
                        &mut queue,
                        &mut arrival,
                    ),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            continue;
        };
        let Envelope { seq, request } = queued.envelope;

        // A picked Shutdown answers every other queued request first (R23.5).
        if matches!(request, Request::Shutdown) {
            let mut remaining: Vec<Queued> = queue.drain(..).collect();
            if let Some((_, parked_request)) = parked.take() {
                remaining.push(parked_request);
            }
            for remaining in remaining {
                let _ = responses.send(Response {
                    plugin: plugin.clone(),
                    slot: options.slot,
                    seq: remaining.envelope.seq,
                    result: Err(protocol(&plugin, "runtime is shutting down")),
                });
            }
        }

        if shared.shutting_down.load(Ordering::SeqCst) && !matches!(request, Request::Shutdown) {
            let result = Err(protocol(&plugin, "runtime is shutting down"));
            let _ = responses.send(Response {
                plugin: plugin.clone(),
                slot: options.slot,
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
                    slot: options.slot,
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
                    slot: options.slot,
                    seq,
                    result: Err(error),
                });
                if is_current(&shared, &plugin, state.slot, state.generation) {
                    mark_failed(&shared, &plugin, state.slot, message);
                }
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
        Message::TestConvert(call) => handle_convert(state, plugin, call),
        Message::EndInstance(id) => {
            let lua = state.lua.take();
            end_instance(state, lua.as_ref(), id);
            state.lua = lua;
        }
        Message::Permissions(permissions) => {
            *state.permissions.borrow_mut() = permissions;
        }
        #[cfg(feature = "test-hooks")]
        Message::Test(call) => handle_test(state, plugin, call),
    }
}

/// Releases the View_State of `id` when it is the current instance (R5.4).
fn end_instance(state: &mut WorkerState, lua: Option<&Lua>, id: ViewInstanceId) {
    let Some(instance) = state.instance.as_ref() else {
        return;
    };
    if instance.id != id {
        return;
    }
    if let (Some(lua), Some(instance)) = (lua, state.instance.take())
        && let Some(key) = instance.state
    {
        let _ = lua.remove_registry_value(key);
    }
}

#[cfg(feature = "test-hooks")]
fn handle_convert(state: &mut WorkerState, plugin: &PluginId, call: TestConvertCall) {
    let Some(lua) = state.lua.take() else {
        let _ = call
            .reply
            .send(Err(protocol(plugin, "plugin is not loaded")));
        return;
    };
    let result = convert_inner(state, &lua, plugin, call.function);
    state.lua = Some(lua);
    let _ = call.reply.send(result);
}

#[cfg(feature = "test-hooks")]
fn convert_inner(
    state: &mut WorkerState,
    lua: &Lua,
    plugin: &PluginId,
    function: String,
) -> Result<TestConversion, RuntimeError> {
    let table: Table = match state.plugin_table.as_ref() {
        Some(key) => lua
            .registry_value(key)
            .map_err(|error| protocol(plugin, error.to_string()))?,
        None => return Err(protocol(plugin, "plugin is not loaded")),
    };
    let value: Value = table
        .raw_get(function.as_str())
        .map_err(|error| protocol(plugin, error.to_string()))?;
    let Value::Function(function_value) = value else {
        return Err(protocol(plugin, format!("{function} is not a function")));
    };
    let Some(limits) = phase_limits(state.wall_clock_scale, Phase::Render) else {
        return Err(protocol(plugin, "Render has no budget row"));
    };
    let previous = state.phase.replace(Some(Phase::Render));
    state.issued_host_actions.borrow_mut().clear();
    state.call_meter.reset();
    let guard = match BudgetGuard::enter(
        lua,
        limits,
        Rc::clone(&state.tripped),
        Rc::clone(&state.call_meter),
    ) {
        Ok(guard) => guard,
        Err(error) => {
            state.phase.set(previous);
            return Err(protocol(plugin, error.to_string()));
        }
    };
    let result = function_value.call::<Value>(());
    let tripped = guard.tripped();
    drop(guard);
    state.phase.set(previous);
    match result {
        Ok(value) => match convert::convert_with_issued(
            &crate::convert::source::MluaSource::new(value),
            Some(&state.issued_host_actions.borrow()),
        ) {
            Ok(converted) => Ok(TestConversion::Node(converted.node)),
            Err(rejection) => Ok(TestConversion::Rejected {
                message: rejection.message,
            }),
        },
        Err(error) => Err(call_failure(plugin, Phase::Render, error, tripped)),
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
            let Some(limits) = phase_limits(state.wall_clock_scale, phase)
                .or_else(|| phase_limits(state.wall_clock_scale, Phase::Load))
            else {
                return Err(protocol(plugin, format!("{phase} has no budget row")));
            };
            let previous = state.phase.replace(Some(phase));
            state.call_meter.reset();
            let guard = match BudgetGuard::enter(
                lua,
                limits,
                Rc::clone(&state.tripped),
                Rc::clone(&state.call_meter),
            ) {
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
        Request::Init(request) => init(state, plugin, shared, request),
        Request::Render(request) => render(state, plugin, dir, shared, request),
        Request::Update(request) => update(state, plugin, shared, request),
        Request::Scrape(batch) => scrape(state, plugin, shared, batch),
        Request::Shutdown => {
            state.instance = None;
            state.plugin_table = None;
            state.views.clear();
            state.lua = None;
            set_status(
                shared,
                plugin,
                state.slot,
                state.generation,
                LoadStatus::Stopped,
            );
            Ok(Reply::Stopped)
        }
    }
}

/// The worker's answer to `init`.
fn init(
    state: &mut WorkerState,
    plugin: &PluginId,
    shared: &Arc<Shared>,
    request: crate::protocol::InitRequest,
) -> Result<Reply, RuntimeError> {
    // R6.8: an `Init` whose View_Instance has ended is answered cancelled
    // without running Lua. The Runtime stores the live id before it sends
    // `Init`, so a mismatch can only name an ended instance.
    if shared.live_instance.load(Ordering::SeqCst) != request.instance.get() {
        return Ok(Reply::Skipped {
            reason: SkipReason::Cancelled,
        });
    }
    if let Some(lua) = state.lua.take() {
        end_current(state, &lua);
        state.lua = Some(lua);
    }
    let Some(lua) = state.lua.as_ref() else {
        return Err(protocol(plugin, "plugin is not loaded"));
    };
    let Some(view) = state
        .views
        .iter()
        .position(|slot| slot.info.address == request.address)
    else {
        return Err(protocol(plugin, "the view is not registered"));
    };
    let address = state.views[view].info.address.clone();
    let function: Function = lua
        .registry_value(&state.views[view].init)
        .map_err(|error| protocol(plugin, error.to_string()))?;

    let ctx = Bridge::build_ctx(
        lua,
        CtxRequest {
            location: &request.location,
            sample: &request.sample,
        },
    )
    .map_err(|error| protocol(plugin, format!("cannot build ctx: {error}")))?;

    let Some(limits) = phase_limits(state.wall_clock_scale, Phase::Init) else {
        return Err(protocol(plugin, "Init has no budget row"));
    };
    let previous = state.phase.replace(Some(Phase::Init));
    state.call_meter.reset();
    let guard = match BudgetGuard::enter(
        lua,
        limits,
        Rc::clone(&state.tripped),
        Rc::clone(&state.call_meter),
    ) {
        Ok(guard) => guard,
        Err(error) => {
            state.phase.set(previous);
            return Err(protocol(plugin, error.to_string()));
        }
    };
    let result = function.call::<Value>(ctx);
    let tripped = guard.tripped();
    drop(guard);
    state.phase.set(previous);

    match result {
        Ok(value) => {
            let key = lua
                .create_registry_value(value)
                .map_err(|error| protocol(plugin, error.to_string()))?;
            state.instance = Some(WorkerInstance {
                id: request.instance,
                view,
                state: Some(key),
                warned: HashSet::new(),
                last_render_start: None,
            });
            Ok(Reply::Initialised {
                instance: request.instance,
            })
        }
        Err(error) => {
            let traceback = traceback_of(&error);
            let runtime_error = call_failure(plugin, Phase::Init, error, tripped);
            // The one error Diagnostic of the Failed_Instance (R8.2), recorded
            // where the Lua traceback is known; the Runtime records none.
            record_view(
                shared,
                plugin,
                &address,
                Phase::Init,
                Severity::Error,
                first_line(&runtime_error.to_string()),
                traceback,
            );
            Err(runtime_error)
        }
    }
}

/// The worker's answer to `render`.
fn render(
    state: &mut WorkerState,
    plugin: &PluginId,
    dir: &std::path::Path,
    shared: &Arc<Shared>,
    request: crate::protocol::RenderRequest,
) -> Result<Reply, RuntimeError> {
    let Some(lua) = state.lua.as_ref() else {
        return Err(protocol(plugin, "plugin is not loaded"));
    };
    let Some(instance) = state.instance.as_ref() else {
        return Ok(Reply::Skipped {
            reason: SkipReason::Cancelled,
        });
    };
    if instance.id != request.instance {
        return Ok(Reply::Skipped {
            reason: SkipReason::Cancelled,
        });
    }
    let view = instance.view;
    let address = state.views[view].info.address.clone();
    let function: Function = lua
        .registry_value(&state.views[view].render)
        .map_err(|error| protocol(plugin, error.to_string()))?;
    let state_value = view_state(state, lua);
    let data_value = data_value(state, lua);

    let Some(limits) = phase_limits(state.wall_clock_scale, Phase::Render) else {
        return Err(protocol(plugin, "Render has no budget row"));
    };
    let now = now_ms();
    if let Some(instance) = state.instance.as_ref() {
        let _ = instance;
    }
    set_now(state, lua, now);
    if let Some(instance) = state.instance.as_mut() {
        instance.last_render_start = Some(Instant::now());
    }

    #[cfg(feature = "test-hooks")]
    {
        let mut stats = shared
            .stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let stats = stats.entry(plugin.clone()).or_default();
        stats.render += 1;
        stats.render_starts.push(Instant::now());
    }
    let previous = state.phase.replace(Some(Phase::Render));
    state.issued_host_actions.borrow_mut().clear();
    state.call_meter.reset();
    let guard = match BudgetGuard::enter(
        lua,
        limits,
        Rc::clone(&state.tripped),
        Rc::clone(&state.call_meter),
    ) {
        Ok(guard) => guard,
        Err(error) => {
            state.phase.set(previous);
            return Err(protocol(plugin, error.to_string()));
        }
    };
    let result = function.call::<Value>((state_value, data_value));
    let tripped = guard.tripped();
    drop(guard);
    state.phase.set(previous);

    let value = match result {
        Ok(value) => value,
        Err(error) => {
            let traceback = traceback_of(&error);
            let runtime_error = call_failure(plugin, Phase::Render, error, tripped);
            // The one error Diagnostic of the Failed_Instance (R8.2), recorded
            // where the Lua traceback is known; the Runtime records none.
            record_view(
                shared,
                plugin,
                &address,
                Phase::Render,
                Severity::Error,
                first_line(&runtime_error.to_string()),
                traceback,
            );
            return Err(runtime_error);
        }
    };
    let mut converted = match convert::convert_with_dir(
        &crate::convert::source::MluaSource::new(value),
        Some(&state.issued_host_actions.borrow()),
        Some(dir),
    ) {
        Ok(converted) => converted,
        Err(rejection) => {
            record_view(
                shared,
                plugin,
                &address,
                Phase::Render,
                Severity::Error,
                rejection.message.clone(),
                None,
            );
            return Err(protocol(plugin, rejection.message));
        }
    };
    if let Some(instance) = state.instance.as_mut() {
        for warning in &converted.warnings {
            let reason = warning_reason(&warning.reason);
            let key = (warning.path.render(), warning.key.clone(), reason.clone());
            if instance.warned.insert(key) {
                let detail = warning
                    .detail
                    .as_deref()
                    .map(|detail| format!(" ({detail})"))
                    .unwrap_or_default();
                record_view(
                    shared,
                    plugin,
                    &address,
                    Phase::Render,
                    Severity::Warning,
                    format!(
                        "{}: `{}`: {reason}{detail}",
                        warning.path.render(),
                        warning.key
                    ),
                    None,
                );
            }
        }
    }
    if let Some(spec) = table_spec_mut(&mut converted.node)
        && let Some(field) = spec.icon.clone()
    {
        let data = self::data_value(state, lua);
        spec.icons = resolve_icons(&data, &field, dir, shared, plugin, &address);
    }
    Ok(Reply::Rendered {
        instance: request.instance,
        node: converted.node,
    })
}

/// The Definition's table or tree, wherever it sits in the layout. A
/// Definition holds at most one template, so the first one found is it; a
/// tree beside a side panel gets its per-entry icons like a root tree does.
fn table_spec_mut(
    node: &mut view_model::node::ViewNode,
) -> Option<&mut view_model::template::TableSpec> {
    use view_model::node::ViewNode;
    match node {
        ViewNode::Table(spec) | ViewNode::Tree(spec) => Some(spec),
        ViewNode::Column(layout) | ViewNode::Row(layout) => {
            layout.children.iter_mut().find_map(table_spec_mut)
        }
        ViewNode::Container { child, .. } | ViewNode::Scrollable { child, .. } => {
            table_spec_mut(child)
        }
        _ => None,
    }
}

/// Resolves `icon = "fields.<name>"` values for the entries a render holds.
///
/// A value may be a host icon name or a plugin-relative `assets/*.svg`. The
/// bytes travel with the definition so the Shell never reads plugin files.
fn resolve_icons(
    data: &Value,
    field: &FieldRef,
    dir: &std::path::Path,
    shared: &Arc<Shared>,
    plugin: &PluginId,
    address: &crate::view::ViewAddress,
) -> Vec<(view_model::action::SessionId, ViewIcon)> {
    let FieldRef::Scraped(name) = field else {
        return Vec::new();
    };
    let Some(data) = data.as_table() else {
        return Vec::new();
    };
    let mut icons = Vec::new();
    let mut cache: std::collections::HashMap<String, Option<ViewIcon>> =
        std::collections::HashMap::new();
    let mut visits: Vec<Table> = Vec::new();
    if let Ok(entries) = data.raw_get::<Table>("entries") {
        visits.push(entries);
    }
    if let Ok(children) = data.raw_get::<Table>("children") {
        for pair in children.pairs::<Value, Value>() {
            let Ok((_, value)) = pair else { continue };
            if let Some(group) = value.as_table() {
                visits.push(group.clone());
            }
        }
    }
    for group in visits {
        for entry in group.sequence_values::<Table>() {
            let Ok(entry) = entry else { continue };
            let Ok(Value::String(id)) = entry.raw_get::<Value>("id") else {
                continue;
            };
            let Ok(Value::String(value)) = entry
                .raw_get::<Table>("fields")
                .and_then(|fields| fields.raw_get::<Value>(name.as_str()))
            else {
                continue;
            };
            let Ok(text) = value.to_str() else { continue };
            if text.is_empty() {
                continue;
            }
            let resolved = if let Some(cached) = cache.get(text.as_ref()) {
                cached.clone()
            } else {
                let resolved = if let Some(icon) = IconName::from_name(text.as_ref()) {
                    Some(ViewIcon::Host(icon))
                } else {
                    match crate::contract::read_icon_asset(dir, text.as_ref()) {
                        Ok(bytes) => Some(ViewIcon::Asset {
                            path: text.to_string(),
                            bytes,
                        }),
                        Err(reason) => {
                            record_view(
                                shared,
                                plugin,
                                address,
                                Phase::Render,
                                Severity::Warning,
                                format!(
                                    "`{}`: {reason}; using the entry's default icon",
                                    name.as_str()
                                ),
                                None,
                            );
                            None
                        }
                    }
                };
                cache.insert(text.to_string(), resolved.clone());
                resolved
            };
            if let Some(icon) = resolved {
                let id = id.to_str().map(|text| text.to_string()).unwrap_or_default();
                icons.push((view_model::action::SessionId::new(id), icon));
            }
        }
    }
    icons
}

/// The worker's answer to `update`.
fn update(
    state: &mut WorkerState,
    plugin: &PluginId,
    shared: &Arc<Shared>,
    request: crate::protocol::UpdateRequest,
) -> Result<Reply, RuntimeError> {
    let Some(lua) = state.lua.as_ref() else {
        return Err(protocol(plugin, "plugin is not loaded"));
    };
    let Some(instance) = state.instance.as_ref() else {
        return Ok(Reply::Skipped {
            reason: SkipReason::Cancelled,
        });
    };
    if instance.id != request.instance {
        return Ok(Reply::Skipped {
            reason: SkipReason::Cancelled,
        });
    }
    let view = instance.view;
    let Some(update_key) = state.views[view].update.as_ref() else {
        return Ok(Reply::Skipped {
            reason: SkipReason::NoUpdate,
        });
    };
    let function: Function = lua
        .registry_value(update_key)
        .map_err(|error| protocol(plugin, error.to_string()))?;
    let address = state.views[view].info.address.clone();
    let state_value = view_state(state, lua);
    let data_value = data_value(state, lua);
    let action = crate::convert::action::action_to_lua(lua, &request.action)
        .map_err(|error| protocol(plugin, error.to_string()))?;

    let Some(limits) = phase_limits(state.wall_clock_scale, Phase::Update) else {
        return Err(protocol(plugin, "Update has no budget row"));
    };
    set_now(state, lua, now_ms());
    #[cfg(feature = "test-hooks")]
    {
        let mut stats = shared
            .stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        stats.entry(plugin.clone()).or_default().update += 1;
    }
    let previous = state.phase.replace(Some(Phase::Update));
    state.call_meter.reset();
    let guard = match BudgetGuard::enter(
        lua,
        limits,
        Rc::clone(&state.tripped),
        Rc::clone(&state.call_meter),
    ) {
        Ok(guard) => guard,
        Err(error) => {
            state.phase.set(previous);
            return Err(protocol(plugin, error.to_string()));
        }
    };
    let result = function.call::<Value>((state_value, action, data_value));
    let tripped = guard.tripped();
    drop(guard);
    state.phase.set(previous);

    match result {
        Ok(Value::Nil) => Ok(Reply::Updated {
            instance: request.instance,
            state: StateChange::Kept,
        }),
        Ok(value) => {
            let key = lua
                .create_registry_value(value)
                .map_err(|error| protocol(plugin, error.to_string()))?;
            if let Some(instance) = state.instance.as_mut()
                && let Some(old) = instance.state.replace(key)
            {
                let _ = lua.remove_registry_value(old);
            }
            Ok(Reply::Updated {
                instance: request.instance,
                state: StateChange::Replaced,
            })
        }
        Err(error) => {
            // A memory breach is a Budget failure like any other (R3.6): the
            // View_Instance fails instead of staying Ready with a `Raised`.
            let kind = tripped
                .or_else(|| crate::sandbox::is_memory_error(&error).then_some(BudgetKind::Memory));
            if let Some(kind) = kind {
                record_view(
                    shared,
                    plugin,
                    &address,
                    Phase::Update,
                    Severity::Error,
                    format!("update exceeded its {kind} budget"),
                    traceback_of(&error),
                );
                return Err(RuntimeError::Budget {
                    plugin: plugin.clone(),
                    phase: Phase::Update,
                    kind,
                });
            }
            record_view(
                shared,
                plugin,
                &address,
                Phase::Update,
                Severity::Error,
                format!("update failed: {}", first_line(&error.to_string())),
                traceback_of(&error),
            );
            Ok(Reply::Updated {
                instance: request.instance,
                state: StateChange::Raised,
            })
        }
    }
}

/// Runs one Scrape_Batch (Requirement 19.4, 20, 21).
fn scrape(
    state: &mut WorkerState,
    plugin: &PluginId,
    shared: &Arc<Shared>,
    batch: crate::protocol::ScrapeBatch,
) -> Result<Reply, RuntimeError> {
    if batch.items.is_empty() {
        return Err(protocol(plugin, "no View_Instance to scrape"));
    }
    let Some(lua) = state.lua.as_ref() else {
        return Err(protocol(plugin, "plugin is not loaded"));
    };
    let (view, address) = match state.instance.as_ref() {
        Some(instance) if instance.id == batch.instance => (
            instance.view,
            state.views[instance.view].info.address.clone(),
        ),
        _ => {
            return Ok(Reply::Skipped {
                reason: SkipReason::Cancelled,
            });
        }
    };
    let Some(wants_key) = state.views[view].wants.as_ref() else {
        return Ok(Reply::Skipped {
            reason: SkipReason::Cancelled,
        });
    };
    #[cfg(feature = "test-hooks")]
    {
        let mut stats = shared
            .stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let stats = stats.entry(plugin.clone()).or_default();
        stats.scrapes += 1;
        if stats.render == 0 {
            stats.scrape_before_render = true;
        }
    }
    let run_key = state.views[view].run.as_ref();
    let wants_function: Function = lua
        .registry_value(wants_key)
        .map_err(|error| protocol(plugin, error.to_string()))?;
    let run_function: Option<Function> = match run_key {
        Some(key) => Some(
            lua.registry_value(key)
                .map_err(|error| protocol(plugin, error.to_string()))?,
        ),
        None => None,
    };
    let Some(spec) = state.views[view].scraper.clone() else {
        return Ok(Reply::Skipped {
            reason: SkipReason::Cancelled,
        });
    };
    let phase = Rc::clone(&state.phase);
    let tripped = Rc::clone(&state.tripped);
    let meter = Rc::clone(&state.call_meter);
    let mut warned = state.instance.as_mut().map(|instance| &mut instance.warned);

    let tables: Option<mlua::Table> = match &state.bridge.tables {
        Some(key) => lua.registry_value(key).ok(),
        None => None,
    };
    let mut results = Vec::with_capacity(batch.items.len());
    let mut consecutive = batch.consecutive_failures;
    let mut runs = 0_u32;
    let mut runs_left = batch.runs_left;
    let mut stopped = None;
    let warned = &mut warned;
    for item in &batch.items {
        if shared.live_instance.load(Ordering::SeqCst) != batch.instance.get() {
            break;
        }
        let entry: mlua::Table = match tables.as_ref().and_then(|tables| {
            tables
                .raw_get::<Value>(item.id.as_str())
                .ok()
                .and_then(|value| match value {
                    Value::Table(table) => Some(table),
                    _ => None,
                })
        }) {
            Some(table) => table,
            None => match crate::bridge::entry_table(lua, &item.record, None) {
                Ok(table) => table,
                Err(error) => {
                    return Err(protocol(plugin, error.to_string()));
                }
            },
        };
        let in_data = tables.as_ref().is_some_and(|tables| {
            matches!(
                tables.raw_get::<Value>(item.id.as_str()),
                Ok(Value::Table(_))
            )
        });

        let wants = match item.wants {
            Some(wants) => wants,
            None => match call_wants(
                lua,
                &phase,
                &tripped,
                &meter,
                state.wall_clock_scale,
                plugin,
                shared,
                &wants_function,
                &entry,
            ) {
                WantsAnswer::Wanted(wanted) => wanted,
                WantsAnswer::NotWanted => {
                    results.push(crate::scrape::ScrapeResult {
                        id: item.id.clone(),
                        record: item.record.clone(),
                        outcome: crate::scrape::ScrapeOutcome::NotWanted,
                        wants: Some(false),
                        in_data,
                        cached: false,
                    });
                    continue;
                }
            },
        };
        if !wants {
            results.push(crate::scrape::ScrapeResult {
                id: item.id.clone(),
                record: item.record.clone(),
                outcome: crate::scrape::ScrapeOutcome::NotWanted,
                wants: Some(false),
                in_data,
                cached: false,
            });
            continue;
        }

        if let Some(cached) = &item.cached {
            if in_data {
                let _ = crate::bridge::write_fields(lua, &entry, cached);
            }
            results.push(crate::scrape::ScrapeResult {
                id: item.id.clone(),
                record: item.record.clone(),
                outcome: crate::scrape::ScrapeOutcome::Settled(cached.clone()),
                wants: Some(true),
                in_data,
                cached: true,
            });
            continue;
        }

        let Some(run_function) = run_function.as_ref() else {
            results.push(crate::scrape::ScrapeResult {
                id: item.id.clone(),
                record: item.record.clone(),
                outcome: crate::scrape::ScrapeOutcome::Failed,
                wants: Some(true),
                in_data,
                cached: false,
            });
            continue;
        };
        runs_left = runs_left.saturating_sub(1);
        runs += 1;
        let outcome = call_run(
            lua,
            &phase,
            &tripped,
            &meter,
            state.wall_clock_scale,
            plugin,
            shared,
            run_function,
            &entry,
            &item.id,
            &spec,
            &address,
            warned.as_mut().map(|inner| &mut **inner),
        );
        let failed = matches!(outcome, RunAnswer::Failed);
        if failed && in_data {
            // A Scrape_Failure gives the entry no fields (R21.2, R22.7).
            let _ = crate::bridge::write_fields(lua, &entry, &crate::scrape::ScrapedFields::new());
        }
        if let RunAnswer::Settled(fields) = &outcome {
            if in_data {
                let _ = crate::bridge::write_fields(lua, &entry, fields);
            }
            results.push(crate::scrape::ScrapeResult {
                id: item.id.clone(),
                record: item.record.clone(),
                outcome: crate::scrape::ScrapeOutcome::Settled(fields.clone()),
                wants: Some(true),
                in_data,
                cached: false,
            });
        } else {
            results.push(crate::scrape::ScrapeResult {
                id: item.id.clone(),
                record: item.record.clone(),
                outcome: crate::scrape::ScrapeOutcome::Failed,
                wants: Some(true),
                in_data,
                cached: false,
            });
        }
        if failed {
            consecutive = consecutive.saturating_add(1);
        } else {
            consecutive = 0;
        }
        if consecutive >= crate::scrape::job::FAILURE_LIMIT {
            stopped = Some(crate::scrape::ScrapeStop::Failures);
            break;
        }
        if runs_left == 0 {
            stopped = Some(crate::scrape::ScrapeStop::Limit);
            break;
        }
    }

    Ok(Reply::Scraped(crate::scrape::ScrapeReport {
        instance: batch.instance,
        results,
        stopped,
        consecutive_failures: consecutive,
        runs,
    }))
}

enum WantsAnswer {
    Wanted(bool),
    NotWanted,
}

#[allow(clippy::too_many_arguments)]
fn call_wants(
    lua: &Lua,
    phase: &Rc<Cell<Option<Phase>>>,
    tripped: &Rc<Cell<Option<BudgetKind>>>,
    meter: &Rc<CallMeter>,
    scale: u32,
    plugin: &PluginId,
    shared: &Arc<Shared>,
    function: &Function,
    entry: &mlua::Table,
) -> WantsAnswer {
    let Some(limits) = phase_limits(scale, Phase::ScrapeWants) else {
        return WantsAnswer::NotWanted;
    };
    let previous = phase.replace(Some(Phase::ScrapeWants));
    meter.reset();
    let guard = match BudgetGuard::enter(lua, limits, Rc::clone(tripped), Rc::clone(meter)) {
        Ok(guard) => guard,
        Err(_) => {
            phase.set(previous);
            return WantsAnswer::NotWanted;
        }
    };
    let result = function.call::<Value>(entry.clone());
    let tripped = guard.tripped();
    drop(guard);
    phase.set(previous);
    let answer = match result {
        Ok(Value::Boolean(value)) if tripped.is_none() => WantsAnswer::Wanted(value),
        _ => {
            record_scrape_warning(
                shared,
                plugin,
                "`wants` failed, breached its budget or returned a non-boolean; treated as not wanted",
            );
            WantsAnswer::NotWanted
        }
    };
    // The counter means "the call ran and was answered", so a test that polls
    // it sees any warning this call recorded (review nit: it used to tick
    // before the call, racing the warning write).
    #[cfg(feature = "test-hooks")]
    {
        let mut stats = shared
            .stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        stats.entry(plugin.clone()).or_default().wants += 1;
    }
    answer
}

enum RunAnswer {
    Settled(crate::scrape::ScrapedFields),
    Failed,
}

#[allow(clippy::too_many_arguments)]
fn call_run(
    lua: &Lua,
    phase: &Rc<Cell<Option<Phase>>>,
    tripped_state: &Rc<Cell<Option<BudgetKind>>>,
    meter: &Rc<CallMeter>,
    scale: u32,
    plugin: &PluginId,
    shared: &Arc<Shared>,
    function: &Function,
    entry: &mlua::Table,
    scraped: &crate::session::SessionId,
    spec: &crate::scrape::spec::ScraperSpec,
    address: &crate::view::ViewAddress,
    mut warned: Option<&mut HashSet<(String, String, String)>>,
) -> RunAnswer {
    let Some(limits) = phase_limits(scale, Phase::ScrapeRun) else {
        return RunAnswer::Failed;
    };
    let previous = phase.replace(Some(Phase::ScrapeRun));
    meter.reset();
    let guard = match BudgetGuard::enter(lua, limits, Rc::clone(tripped_state), Rc::clone(meter)) {
        Ok(guard) => guard,
        Err(_) => {
            phase.set(previous);
            return RunAnswer::Failed;
        }
    };
    let result = function.call::<Value>(entry.clone());
    let tripped = guard.tripped();
    let read_exceeded = meter.read_exceeded.get();
    drop(guard);
    phase.set(previous);
    // The counter means "the call ran and was answered", so a test that polls
    // it sees any warning this call recorded.
    #[cfg(feature = "test-hooks")]
    {
        let mut stats = shared
            .stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        stats.entry(plugin.clone()).or_default().run += 1;
    }

    if tripped.is_some() || read_exceeded {
        record_scrape_warning(
            shared,
            plugin,
            if read_exceeded {
                "`run` read more than 4 MiB; the entry was not scraped"
            } else {
                "`run` exceeded its budget; the entry was not scraped"
            },
        );
        return RunAnswer::Failed;
    }
    let value = match result {
        Ok(value) => value,
        Err(error) => {
            record_scrape_warning(
                shared,
                plugin,
                &format!("`run` failed: {}", first_line(&error.to_string())),
            );
            return RunAnswer::Failed;
        }
    };
    match value {
        Value::Nil => RunAnswer::Settled(crate::scrape::ScrapedFields::new()),
        Value::Table(_) => {
            let source = crate::convert::source::MluaSource::new(value);
            let ids = shared
                .ids
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let validated = crate::scrape::fields::validate(&source, spec, scraped, &ids);
            drop(ids);
            for (field, reason) in &validated.drops {
                let key = (
                    "scrape".to_owned(),
                    field.clone(),
                    reason.as_str().to_owned(),
                );
                let fresh = warned
                    .as_deref_mut()
                    .map(|warned| warned.insert(key))
                    .unwrap_or(false);
                if fresh {
                    record_view(
                        shared,
                        plugin,
                        address,
                        Phase::ScrapeRun,
                        Severity::Warning,
                        format!("field {field:?} dropped: {}", reason.as_str()),
                        None,
                    );
                }
            }
            RunAnswer::Settled(validated.fields)
        }
        other => {
            record_scrape_warning(
                shared,
                plugin,
                &format!("`run` returned {}, not nil or a table", other.type_name()),
            );
            RunAnswer::Failed
        }
    }
}

fn record_scrape_warning(shared: &Shared, plugin: &PluginId, message: &str) {
    crate::runtime::record(shared, plugin, Severity::Warning, message);
}

fn end_current(state: &mut WorkerState, lua: &Lua) {
    if let Some(instance) = state.instance.take()
        && let Some(key) = instance.state
    {
        let _ = lua.remove_registry_value(key);
    }
}

fn view_state(state: &WorkerState, lua: &Lua) -> Value {
    let Some(instance) = state.instance.as_ref() else {
        return Value::Nil;
    };
    match &instance.state {
        Some(key) => lua.registry_value::<Value>(key).unwrap_or(Value::Nil),
        None => Value::Nil,
    }
}

fn data_value(state: &WorkerState, lua: &Lua) -> Value {
    match &state.bridge.data {
        Some(key) => lua.registry_value::<Value>(key).unwrap_or(Value::Nil),
        None => Value::Nil,
    }
}

fn set_now(state: &WorkerState, lua: &Lua, now: i64) {
    if let Some(key) = state.bridge.data.as_ref()
        && let Ok(data) = lua.registry_value::<mlua::Table>(key)
    {
        let _ = data.raw_set("now", now);
    }
}

fn call_failure(
    plugin: &PluginId,
    phase: Phase,
    error: mlua::Error,
    tripped: Option<BudgetKind>,
) -> RuntimeError {
    let kind =
        tripped.or_else(|| crate::sandbox::is_memory_error(&error).then_some(BudgetKind::Memory));
    if let Some(kind) = kind {
        return RuntimeError::Budget {
            plugin: plugin.clone(),
            phase,
            kind,
        };
    }
    protocol(plugin, first_line(&error.to_string()))
}

fn warning_reason(reason: &WarningReason) -> String {
    match reason {
        WarningReason::UnknownKey => "unknown property".to_owned(),
        WarningReason::NonStringKey(name) => format!("non-string key of type {name}"),
        WarningReason::InvalidUtf8 => "invalid UTF-8 was replaced".to_owned(),
        WarningReason::ValueCleared => "the value matches no option and was cleared".to_owned(),
        WarningReason::SequenceIgnored => "values in the sequence part were ignored".to_owned(),
        WarningReason::ActionTooLarge => {
            "the action is over the 4,096-byte limit and was dropped".to_owned()
        }
        WarningReason::ActionUnissued => {
            "the host action must come from its action function in the same render and was dropped"
                .to_owned()
        }
        WarningReason::NameColumnMoved => "the `name` column was moved first".to_owned(),
        WarningReason::NameColumnInserted => "a `name` column was inserted first".to_owned(),
        WarningReason::InvalidToken => "a value outside its token set was ignored".to_owned(),
        WarningReason::RuleDropped => "a cell rule was dropped".to_owned(),
        WarningReason::TooMany => "extra items over the limit were ignored".to_owned(),
        WarningReason::GroupsWin => {
            "`groups` and `group_by` were both set; `groups` was used".to_owned()
        }
        WarningReason::UnknownComputed => {
            "a `computed.<key>` reference names no computed column".to_owned()
        }
        WarningReason::Ignored => "the property does not apply here and was ignored".to_owned(),
    }
}

fn record_view(
    shared: &Shared,
    plugin: &PluginId,
    address: &crate::view::ViewAddress,
    phase: Phase,
    severity: Severity,
    message: String,
    traceback: Option<String>,
) {
    let diagnostic = Diagnostic::for_plugin(plugin, Some(phase), severity, message)
        .with_view(address.view().as_str())
        .with_traceback(traceback);
    shared
        .diagnostics
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .record(plugin, diagnostic);
}

fn first_line(message: &str) -> String {
    let line = message.lines().next().unwrap_or("");
    let mut limited = String::new();
    for character in line.chars() {
        if limited.len() + character.len_utf8() > 256 {
            break;
        }
        limited.push(character);
    }
    limited
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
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
        let Some(limits) = phase_limits(state.wall_clock_scale, Phase::Matches) else {
            return Err(protocol(plugin, "Matches has no budget row"));
        };

        phase.set(Some(Phase::Matches));
        state.call_meter.reset();
        let guard = match BudgetGuard::enter(
            lua,
            limits,
            Rc::clone(&tripped),
            Rc::clone(&state.call_meter),
        ) {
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
    // The old View_Instance's `view` index points into the old view list and
    // its View_State belongs to the dropped Lua state; a late Render, Update
    // or Scrape for it must be answered cancelled, never run (R5.4).
    state.instance = None;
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
    let generation = state.generation;
    set_status(shared, plugin, state.slot, generation, LoadStatus::Loading);

    let context = SandboxContext {
        plugin: plugin.clone(),
        dir: dir.to_path_buf(),
        phase: Rc::clone(&state.phase),
        diagnostics: Arc::clone(&shared.diagnostics),
        ids: Arc::clone(&shared.ids),
        fs: shared.fs.clone(),
        reader: shared.reader_pool.clone(),
        tripped: Rc::clone(&state.tripped),
        call_meter: Rc::clone(&state.call_meter),
        permissions: Rc::clone(&state.permissions),
        issued_host_actions: Rc::clone(&state.issued_host_actions),
        zone: shared.zone.clone(),
        test_hooks: state.test_hooks,
    };

    let lua = match sandbox::build(&context) {
        Ok(lua) => lua,
        Err(error) => {
            let runtime_error = RuntimeError::Load {
                plugin: plugin.clone(),
                message: error.to_string(),
            };
            fail(shared, plugin, state.slot, generation, &runtime_error, None);
            return Err(runtime_error);
        }
    };

    let Some(limits) = phase_limits(state.wall_clock_scale, Phase::Load) else {
        let error = protocol(plugin, "Load has no budget row");
        set_status(
            shared,
            plugin,
            state.slot,
            generation,
            LoadStatus::Failed {
                reason: error.to_string(),
            },
        );
        return Err(error);
    };

    state.phase.set(Some(Phase::Load));
    state.call_meter.reset();
    let guard = match BudgetGuard::enter(
        &lua,
        limits,
        Rc::clone(&state.tripped),
        Rc::clone(&state.call_meter),
    ) {
        Ok(guard) => guard,
        Err(error) => {
            state.phase.set(None);
            let runtime_error = RuntimeError::Load {
                plugin: plugin.clone(),
                message: error.to_string(),
            };
            fail(shared, plugin, state.slot, generation, &runtime_error, None);
            return Err(runtime_error);
        }
    };

    let result = sandbox::load_entry(&lua, dir, entry);
    let tripped = guard.tripped();
    drop(guard);
    state.phase.set(None);

    match result {
        Ok(table) => {
            let validated = match contract::validate(&lua, plugin, &table, dir, &shared.diagnostics)
            {
                Ok(validated) => validated,
                Err(error) => {
                    fail(shared, plugin, state.slot, generation, &error, None);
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
                    fail(shared, plugin, state.slot, generation, &runtime_error, None);
                    return Err(runtime_error);
                }
            };
            state.plugin_table = Some(key);
            state.views = validated.slots;
            // The same reason as in `set_status`: a Preview_Worker must not
            // replace the views, scrapers and update hooks the plugin's real
            // worker registered.
            if state.slot != crate::protocol::Slot::Preview
                && is_current(shared, plugin, state.slot, generation)
            {
                let mut infos = validated.infos;
                for info in &mut infos {
                    info.draft = state.slot == crate::protocol::Slot::Draft;
                }
                shared
                    .views
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(plugin.clone(), infos);
                {
                    let mut updatable = shared
                        .updatable
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    updatable.retain(|address| address.plugin() != plugin);
                    updatable.extend(validated.updatable);
                }
                {
                    let mut scrapers = shared
                        .scrapers
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    scrapers.retain(|address, _| address.plugin() != plugin);
                    scrapers.extend(validated.scrapers);
                }
            }
            state.lua = Some(lua);
            set_status(shared, plugin, state.slot, generation, LoadStatus::Loaded);
            Ok(())
        }
        Err(error) => {
            let traceback = traceback_of(&error);
            let runtime_error = classify_load(error, tripped, plugin);
            fail(
                shared,
                plugin,
                state.slot,
                generation,
                &runtime_error,
                traceback,
            );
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

fn fail(
    shared: &Arc<Shared>,
    plugin: &PluginId,
    slot: crate::protocol::Slot,
    generation: u64,
    error: &RuntimeError,
    traceback: Option<String>,
) {
    if !is_current(shared, plugin, slot, generation) {
        return;
    }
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
        slot,
        generation,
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

fn set_status(
    shared: &Shared,
    plugin: &PluginId,
    slot: crate::protocol::Slot,
    generation: u64,
    status: LoadStatus,
) {
    // A Preview_Worker loads a copy of the plugin for one job. Its status is
    // not the plugin's: writing it would flip the draft's status to `Loading`
    // for the length of the job, and a view activated in that moment would
    // find no loaded plugin and be dropped.
    if slot == crate::protocol::Slot::Preview {
        return;
    }
    if !is_current(shared, plugin, slot, generation) {
        return;
    }
    if slot == crate::protocol::Slot::Saved
        && matches!(status, LoadStatus::Failed { .. } | LoadStatus::Stopped)
    {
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

/// Whether `generation` is still the current one for `plugin`'s `slot`.
///
/// A worker that was replaced keeps running until it observes `Shutdown`; it
/// must not overwrite the replacement's status or views in the meantime.
fn is_current(
    shared: &Shared,
    plugin: &PluginId,
    slot: crate::protocol::Slot,
    generation: u64,
) -> bool {
    shared
        .generations
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&(plugin.clone(), slot))
        .copied()
        .unwrap_or(0)
        == generation
}

struct ExitGuard {
    plugin: PluginId,
    shared: Arc<Shared>,
    generation: u64,
    slot: crate::protocol::Slot,
}

impl Drop for ExitGuard {
    fn drop(&mut self) {
        // A Preview_Worker ends after every job. Its exit says nothing about
        // the plugin, which a Saved or Draft worker carries.
        if self.slot == crate::protocol::Slot::Preview {
            return;
        }
        if !is_current(&self.shared, &self.plugin, self.slot, self.generation) {
            return;
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_test_scale_widens_the_wall_clock_and_leaves_the_rest_alone() {
        let plain = phase_limits(1, Phase::Render).expect("Render has a row");
        let widened = phase_limits(10, Phase::Render).expect("Render has a row");

        assert_eq!(plain.wall_clock, Some(Duration::from_millis(50)));
        assert_eq!(widened.wall_clock, Some(Duration::from_millis(500)));
        assert_eq!(widened.instructions, plain.instructions);
    }
}
