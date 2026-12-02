//! The Lua `fs` namespace: id-scoped listing, stat, and bounded reads.
//!
//! Why this file exists: filesystem access is the widest hole a plugin can reach through, so every check before the Vfs call belongs in one place.

use std::future::Future;
use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::Duration;

use engine_core::{EngineError, ListOptions, ReadOptions};
use mlua::{Lua, MultiValue, Table, Value, Variadic};

use crate::bridge::entry_table;
use crate::budget::Phase;
use crate::diagnostics::{Diagnostic, Severity};
use crate::projection::project;
use crate::runtime::FsAccess;
use crate::sandbox::SandboxContext;
use crate::session::{IdTable, SessionId};

/// `fs.list` hides the engine's cursor behind these tokens (B-19).
const DEFAULT_LIMIT: i64 = crate::limits::FS_LIST_DEFAULT_LIMIT;
const MAX_LIMIT: i64 = crate::limits::FS_LIST_MAX_LIMIT;
/// One `fs.read` call may ask for at most this many bytes (requirement 12.4).
const MAX_READ_BYTES: i64 = crate::limits::FS_READ_MAX_BYTES;
/// How long one Fs_Api call may block its worker (requirement 10.10).
const CALL_TIMEOUT: Duration = Duration::from_millis(crate::limits::FS_CALL_TIMEOUT_MS);

/// Installs the locked `fs` table.
pub(crate) fn install(lua: &Lua, context: &SandboxContext) -> mlua::Result<()> {
    let fs = lua.create_table()?;

    let list_context = context.clone();
    fs.set(
        "list",
        lua.create_function(move |lua, args: Variadic<Value>| {
            list(lua, &list_context, args.into_iter().collect())
        })?,
    )?;

    let stat_context = context.clone();
    fs.set(
        "stat",
        lua.create_function(move |lua, args: Variadic<Value>| {
            stat(lua, &stat_context, args.into_iter().collect())
        })?,
    )?;

    let read_context = context.clone();
    fs.set(
        "read",
        lua.create_function(move |lua, args: Variadic<Value>| {
            read(lua, &read_context, args.into_iter().collect())
        })?,
    )?;

    let count_context = context.clone();
    fs.set(
        "count",
        lua.create_function(move |lua, args: Variadic<Value>| {
            count(lua, &count_context, args.into_iter().collect())
        })?,
    )?;

    let fs = crate::ui_api::lock(lua, &fs, "fs")?;
    lua.globals().set("fs", fs)
}

fn list(lua: &Lua, context: &SandboxContext, args: Vec<Value>) -> mlua::Result<MultiValue> {
    if !phase_allows(context) {
        let id = display_id(&args);
        return error_result(lua, "NotAvailable", format!("fs.list({id}): NotAvailable"));
    }
    let id = string_arg(&args, 0, "fs.list")?;
    let options = table_arg(&args, 1, "fs.list")?;
    let limit = integer_option(&options, "limit", "fs.list")?.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(argument_error(format!(
            "fs.list: argument `limit` must be 1 to {MAX_LIMIT}, got {limit}"
        )));
    }
    let cursor_token = string_option(&options, "cursor", "fs.list")?;

    let Some(access) = context.fs.as_ref() else {
        return error_result(lua, "Unsupported", format!("fs.list({id}): Unsupported"));
    };

    let (record, session, engine_cursor, show_hidden) = {
        let ids = ids(context);
        let Some(record) = ids.lookup(&SessionId::new(id.clone())).cloned() else {
            return error_result(lua, "OutOfScope", format!("fs.list({id}): OutOfScope"));
        };
        if record.is_symlink() {
            return error_result(lua, "OutOfScope", format!("fs.list({id}): OutOfScope"));
        }
        if !record.is_directory() {
            return error_result(lua, "NotDirectory", format!("fs.list({id}): NotDirectory"));
        }
        let session = ids.session();
        let engine_cursor = match cursor_token {
            Some(token) => match ids.cursor(&token, &id) {
                Some(cursor) => Some(cursor),
                None => {
                    return error_result(lua, "OutOfScope", format!("fs.list({id}): OutOfScope"));
                }
            },
            None => None,
        };
        (record, session, engine_cursor, ids.show_hidden())
    };

    let options = ListOptions {
        include_hidden: show_hidden,
        follow_symlinks: false,
        cursor: engine_cursor,
        limit: Some(limit as u32),
    };
    let vfs = Arc::clone(&access.vfs);
    let path = record.path.clone();
    let result = wait(
        access,
        context,
        async move { vfs.list(&path, options).await },
    );

    let page = match result {
        Ok(Ok(page)) => page,
        Ok(Err(error)) => {
            let code = engine_code(&error);
            return error_result(lua, code, format!("fs.list({id}): {code}"));
        }
        Err(()) => {
            timeout(context, "fs.list", &id);
            return error_result(lua, "Timeout", format!("fs.list({id}): Timeout"));
        }
    };

    let entries = lua.create_table()?;
    let mut ids = ids(context);
    if ids.session() != session {
        return error_result(lua, "OutOfScope", format!("fs.list({id}): OutOfScope"));
    }
    let depth = record.depth.saturating_add(1);
    for entry in page.entries {
        let session_id = ids.entry_id(&entry.id, entry.path.clone(), entry.kind, depth);
        let projected = project(&session_id, &entry);
        entries.raw_push(entry_table(lua, &projected, None)?)?;
    }
    let cursor = match page.next_cursor {
        Some(cursor) => {
            Value::String(lua.create_string(ids.issue_cursor(&SessionId::new(id.clone()), cursor))?)
        }
        None => Value::Nil,
    };
    let result = lua.create_table()?;
    result.raw_set("entries", entries)?;
    result.raw_set("cursor", cursor)?;
    Ok(one(Value::Table(result)))
}

/// `fs.count`: pages a folder and counts its entries, cut at `max`.
fn count(lua: &Lua, context: &SandboxContext, args: Vec<Value>) -> mlua::Result<MultiValue> {
    if !phase_allows(context) {
        let id = display_id(&args);
        return error_result(lua, "NotAvailable", format!("fs.count({id}): NotAvailable"));
    }
    let id = string_arg(&args, 0, "fs.count")?;
    let options = table_arg(&args, 1, "fs.count")?;
    let max = integer_option(&options, "max", "fs.count")?.unwrap_or(crate::limits::FS_COUNT_MAX);
    if !(1..=crate::limits::FS_COUNT_MAX).contains(&max) {
        return Err(argument_error(format!(
            "fs.count: argument `max` must be 1 to {}, got {max}",
            crate::limits::FS_COUNT_MAX
        )));
    }

    let Some(access) = context.fs.as_ref() else {
        return error_result(lua, "Unsupported", format!("fs.count({id}): Unsupported"));
    };

    let (path, session, show_hidden) = {
        let ids = ids(context);
        let Some(record) = ids.lookup(&SessionId::new(id.clone())).cloned() else {
            return error_result(lua, "OutOfScope", format!("fs.count({id}): OutOfScope"));
        };
        if record.is_symlink() {
            return error_result(lua, "OutOfScope", format!("fs.count({id}): OutOfScope"));
        }
        if !record.is_directory() {
            return error_result(lua, "NotDirectory", format!("fs.count({id}): NotDirectory"));
        }
        (record.path, ids.session(), ids.show_hidden())
    };

    let mut cursor = None;
    let mut total = 0_u32;
    let mut cut = false;
    loop {
        let vfs = Arc::clone(&access.vfs);
        let page_path = path.clone();
        let options = ListOptions {
            include_hidden: show_hidden,
            follow_symlinks: false,
            cursor,
            limit: Some(crate::limits::FS_LIST_MAX_LIMIT as u32),
        };
        let result = wait(access, context, async move {
            vfs.list(&page_path, options).await
        });
        let page = match result {
            Ok(Ok(page)) => page,
            Ok(Err(error)) => {
                let code = engine_code(&error);
                return error_result(lua, code, format!("fs.count({id}): {code}"));
            }
            Err(()) => {
                timeout(context, "fs.count", &id);
                return error_result(lua, "Timeout", format!("fs.count({id}): Timeout"));
            }
        };
        let remaining = max - i64::from(total);
        if page.entries.len() as i64 > remaining {
            total = max as u32;
            cut = true;
            break;
        }
        total += page.entries.len() as u32;
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }

    if ids(context).session() != session {
        return error_result(lua, "OutOfScope", format!("fs.count({id}): OutOfScope"));
    }
    let result = lua.create_table()?;
    result.raw_set("count", total)?;
    result.raw_set("cut", cut)?;
    Ok(one(Value::Table(result)))
}

fn stat(lua: &Lua, context: &SandboxContext, args: Vec<Value>) -> mlua::Result<MultiValue> {
    if !phase_allows(context) {
        let id = display_id(&args);
        return error_result(lua, "NotAvailable", format!("fs.stat({id}): NotAvailable"));
    }
    let id = string_arg(&args, 0, "fs.stat")?;
    let Some(access) = context.fs.as_ref() else {
        return error_result(lua, "Unsupported", format!("fs.stat({id}): Unsupported"));
    };

    let (path, session, depth) = {
        let ids = ids(context);
        let Some(record) = ids.lookup(&SessionId::new(id.clone())).cloned() else {
            return error_result(lua, "OutOfScope", format!("fs.stat({id}): OutOfScope"));
        };
        (record.path, ids.session(), record.depth)
    };

    let vfs = Arc::clone(&access.vfs);
    let result = wait(access, context, async move { vfs.stat(&path).await });
    let entry = match result {
        Ok(Ok(entry)) => entry,
        Ok(Err(error)) => {
            let code = engine_code(&error);
            return error_result(lua, code, format!("fs.stat({id}): {code}"));
        }
        Err(()) => {
            timeout(context, "fs.stat", &id);
            return error_result(lua, "Timeout", format!("fs.stat({id}): Timeout"));
        }
    };

    let mut ids = ids(context);
    if ids.session() != session {
        return error_result(lua, "OutOfScope", format!("fs.stat({id}): OutOfScope"));
    }
    let session_id = ids.entry_id(&entry.id, entry.path.clone(), entry.kind, depth);
    let projected = project(&session_id, &entry);
    Ok(one(Value::Table(entry_table(lua, &projected, None)?)))
}

fn read(lua: &Lua, context: &SandboxContext, args: Vec<Value>) -> mlua::Result<MultiValue> {
    if !phase_allows(context) {
        let id = display_id(&args);
        return error_result(lua, "NotAvailable", format!("fs.read({id}): NotAvailable"));
    }
    let id = string_arg(&args, 0, "fs.read")?;
    let options = table_arg(&args, 1, "fs.read")?;
    let offset = integer_option(&options, "offset", "fs.read")?.unwrap_or(0);
    if offset < 0 {
        return Err(argument_error(format!(
            "fs.read: argument `offset` must be non-negative, got {offset}"
        )));
    }
    let max_bytes = integer_option(&options, "max_bytes", "fs.read")?.unwrap_or(MAX_READ_BYTES);
    if max_bytes <= 0 {
        return Err(argument_error(format!(
            "fs.read: argument `max_bytes` must be positive, got {max_bytes}"
        )));
    }

    let Some(access) = context.fs.as_ref() else {
        return error_result(lua, "Unsupported", format!("fs.read({id}): Unsupported"));
    };
    if max_bytes > MAX_READ_BYTES {
        return error_result(lua, "TooLarge", format!("fs.read({id}): TooLarge"));
    }

    let (path, session) = {
        let ids = ids(context);
        let Some(record) = ids.lookup(&SessionId::new(id.clone())).cloned() else {
            return error_result(lua, "OutOfScope", format!("fs.read({id}): OutOfScope"));
        };
        if record.is_symlink() {
            return error_result(lua, "OutOfScope", format!("fs.read({id}): OutOfScope"));
        }
        (record.path.clone(), ids.session())
    };

    let options = ReadOptions {
        offset: offset as u64,
        max_bytes: max_bytes as u64,
    };
    let scraped = context.phase.get() == Some(Phase::ScrapeRun);
    if scraped && context.call_meter.read_exceeded.get() {
        return error_result(lua, "TooLarge", format!("fs.read({id}): TooLarge"));
    }
    let vfs = Arc::clone(&access.vfs);
    let result = wait(
        access,
        context,
        async move { vfs.read(&path, options).await },
    );
    let result = match result {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => {
            let code = engine_code(&error);
            return error_result(lua, code, format!("fs.read({id}): {code}"));
        }
        Err(()) => {
            timeout(context, "fs.read", &id);
            return error_result(lua, "Timeout", format!("fs.read({id}): Timeout"));
        }
    };

    let mut values = MultiValue::new();
    // A read started before the Location_Session ended must not return bytes
    // after it, matching `fs.list` and `fs.stat`.
    if ids(context).session() != session {
        return error_result(lua, "OutOfScope", format!("fs.read({id}): OutOfScope"));
    }
    if scraped {
        let returned = result.bytes.len() as u64;
        if context.call_meter.read_would_exceed(returned) {
            context.call_meter.read_exceeded.set(true);
            return error_result(lua, "TooLarge", format!("fs.read({id}): TooLarge"));
        }
        context.call_meter.add_read(returned);
    }
    values.push_back(Value::String(lua.create_string(&result.bytes)?));
    values.push_back(Value::Boolean(result.eof));
    Ok(values)
}

fn phase_allows(context: &SandboxContext) -> bool {
    matches!(context.phase.get(), Some(Phase::Update | Phase::ScrapeRun))
}

fn display_id(args: &[Value]) -> String {
    match args.first() {
        Some(Value::String(text)) => text
            .to_str()
            .map(|text| text.to_string())
            .unwrap_or_else(|_| "?".to_owned()),
        Some(Value::Integer(value)) => value.to_string(),
        _ => "?".to_owned(),
    }
}

fn ids(context: &SandboxContext) -> MutexGuard<'_, IdTable> {
    context.ids.lock().unwrap_or_else(PoisonError::into_inner)
}

fn string_arg(args: &[Value], index: usize, function: &str) -> mlua::Result<String> {
    match args.get(index) {
        Some(Value::String(text)) => text
            .to_str()
            .map(|text| text.to_string())
            .map_err(|_| argument_error(format!("{function}: argument 1 must be a UTF-8 string"))),
        _ => Err(argument_error(format!(
            "{function}: argument 1 must be a string"
        ))),
    }
}

fn table_arg(args: &[Value], index: usize, function: &str) -> mlua::Result<Option<Table>> {
    match args.get(index) {
        None | Some(Value::Nil) => Ok(None),
        Some(Value::Table(table)) => Ok(Some(table.clone())),
        _ => Err(argument_error(format!(
            "{function}: argument 2 must be a table"
        ))),
    }
}

fn integer_option(options: &Option<Table>, key: &str, function: &str) -> mlua::Result<Option<i64>> {
    let Some(options) = options else {
        return Ok(None);
    };
    match options.raw_get::<Value>(key) {
        Ok(Value::Nil) => Ok(None),
        Ok(Value::Integer(value)) => Ok(Some(value)),
        Ok(other) => Err(argument_error(format!(
            "{function}: option `{key}` must be an integer, got {}",
            other.type_name()
        ))),
        Err(error) => Err(argument_error(format!(
            "{function}: cannot read option `{key}`: {error}"
        ))),
    }
}

fn string_option(
    options: &Option<Table>,
    key: &str,
    function: &str,
) -> mlua::Result<Option<String>> {
    let Some(options) = options else {
        return Ok(None);
    };
    match options.raw_get::<Value>(key) {
        Ok(Value::Nil) => Ok(None),
        Ok(Value::String(value)) => {
            value
                .to_str()
                .map(|value| Some(value.to_string()))
                .map_err(|_| {
                    argument_error(format!("{function}: option `{key}` must be a UTF-8 string"))
                })
        }
        Ok(other) => Err(argument_error(format!(
            "{function}: option `{key}` must be a string, got {}",
            other.type_name()
        ))),
        Err(error) => Err(argument_error(format!(
            "{function}: cannot read option `{key}`: {error}"
        ))),
    }
}

fn argument_error(message: String) -> mlua::Error {
    mlua::Error::RuntimeError(message)
}

fn one(value: Value) -> MultiValue {
    let mut values = MultiValue::new();
    values.push_back(value);
    values
}

fn error_result(lua: &Lua, code: &str, message: String) -> mlua::Result<MultiValue> {
    let table = lua.create_table()?;
    table.raw_set("code", code)?;
    table.raw_set("message", message)?;
    let mut values = MultiValue::new();
    values.push_back(Value::Nil);
    values.push_back(Value::Table(table));
    Ok(values)
}

fn wait<T: Send + 'static>(
    access: &FsAccess,
    context: &SandboxContext,
    future: impl Future<Output = T> + Send + 'static,
) -> Result<T, ()> {
    let meter = &context.call_meter;
    if meter.fs_exhausted() {
        return Err(());
    }
    // A call whose own budget is exactly the remaining total may still finish:
    // the small slack absorbs scheduling jitter without letting a later call start.
    let timeout = CALL_TIMEOUT.min(meter.fs_remaining() + Duration::from_millis(5));
    let started = std::time::Instant::now();
    let (sender, receiver) = std::sync::mpsc::channel();
    let task = access.handle.spawn(async move {
        let _ = sender.send(future.await);
    });
    let result = match receiver.recv_timeout(timeout) {
        Ok(value) => Ok(value),
        Err(_) => {
            task.abort();
            Err(())
        }
    };
    meter.add_fs(started.elapsed().min(timeout));
    result
}

fn timeout(context: &SandboxContext, function: &str, id: &str) {
    record(
        context,
        Severity::Warning,
        format!("{function}({id}): Timeout"),
    );
}

fn record(context: &SandboxContext, severity: Severity, message: String) {
    let diagnostic =
        Diagnostic::for_plugin(&context.plugin, context.phase.get(), severity, message);
    context
        .diagnostics
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .record(&context.plugin, diagnostic);
}

fn engine_code(error: &EngineError) -> &'static str {
    match error {
        EngineError::NotFound { .. } => "NotFound",
        EngineError::PermissionDenied { .. } => "PermissionDenied",
        EngineError::InvalidPath { .. } => "InvalidPath",
        EngineError::NotDirectory { .. } => "NotDirectory",
        EngineError::IsDirectory { .. } => "IsDirectory",
        EngineError::Unsupported { .. } => "Unsupported",
        EngineError::Io { .. } => "Io",
        EngineError::Cancelled => "Cancelled",
        EngineError::Internal { .. } => "Internal",
        _ => "Internal",
    }
}
