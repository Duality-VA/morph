//! Argument helpers and error plumbing shared by `fs_api` and `doc_api`.
//!
//! Why this file exists: the two namespaces accept the same id and option
//! shapes, and their errors must read the same way, so the checks live once.

use std::sync::{MutexGuard, PoisonError};

use engine_core::EngineError;
use mlua::{Lua, MultiValue, Table, Value};

use crate::diagnostics::{Diagnostic, Severity};
use crate::sandbox::SandboxContext;
use crate::session::IdTable;

/// The id text printed in an error message.
pub(crate) fn display_id(args: &[Value]) -> String {
    match args.first() {
        Some(Value::String(text)) => text
            .to_str()
            .map(|text| text.to_string())
            .unwrap_or_else(|_| "?".to_owned()),
        Some(Value::Integer(value)) => value.to_string(),
        _ => "?".to_owned(),
    }
}

pub(crate) fn ids(context: &SandboxContext) -> MutexGuard<'_, IdTable> {
    context.ids.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn string_arg(args: &[Value], index: usize, function: &str) -> mlua::Result<String> {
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

pub(crate) fn table_arg(
    args: &[Value],
    index: usize,
    function: &str,
) -> mlua::Result<Option<Table>> {
    match args.get(index) {
        None | Some(Value::Nil) => Ok(None),
        Some(Value::Table(table)) => Ok(Some(table.clone())),
        _ => Err(argument_error(format!(
            "{function}: argument 2 must be a table"
        ))),
    }
}

pub(crate) fn integer_option(
    options: &Option<Table>,
    key: &str,
    function: &str,
) -> mlua::Result<Option<i64>> {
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

pub(crate) fn string_option(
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

pub(crate) fn argument_error(message: String) -> mlua::Error {
    mlua::Error::RuntimeError(message)
}

pub(crate) fn one(value: Value) -> MultiValue {
    let mut values = MultiValue::new();
    values.push_back(value);
    values
}

pub(crate) fn error_result(lua: &Lua, code: &str, message: String) -> mlua::Result<MultiValue> {
    let table = lua.create_table()?;
    table.raw_set("code", code)?;
    table.raw_set("message", message)?;
    let mut values = MultiValue::new();
    values.push_back(Value::Nil);
    values.push_back(Value::Table(table));
    Ok(values)
}

pub(crate) fn record(context: &SandboxContext, severity: Severity, message: String) {
    let diagnostic =
        Diagnostic::for_plugin(&context.plugin, context.phase.get(), severity, message);
    context
        .diagnostics
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .record(&context.plugin, diagnostic);
}

pub(crate) fn timeout(context: &SandboxContext, function: &str, id: &str) {
    record(
        context,
        Severity::Warning,
        format!("{function}({id}): Timeout"),
    );
}

pub(crate) fn engine_code(error: &EngineError) -> &'static str {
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
