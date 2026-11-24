//! The Lua sandbox and the host API available in MOR-19.
//!
//! Why this file exists: plugins are untrusted code, so this is the security boundary and the only place a Lua state is created.
//!
//! `plugin.md` §12 defines the libraries a plugin may use; §11 defines `print`,
//! `log`, `host`, and the restricted `require`. The `fs`, `ui`, `action`, and
//! `fmt` namespaces arrive with MOR-20/21.

use std::cell::Cell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use mlua::chunk::ChunkMode;
use mlua::{Function, Lua, LuaOptions, MultiValue, StdLib, Table, Value, Variadic};

use crate::budget::{BudgetKind, MEMORY_LIMIT_BYTES, Phase, budget_error};
use crate::diagnostics::{Diagnostic, DiagnosticStore, Severity};
use crate::manifest::{API_MAJOR, PluginId, entry_path_from};

/// Everything a sandbox needs to tag diagnostics and resolve plugin files.
#[derive(Clone)]
pub(crate) struct SandboxContext {
    pub(crate) plugin: PluginId,
    pub(crate) dir: PathBuf,
    pub(crate) phase: Rc<Cell<Option<Phase>>>,
    pub(crate) diagnostics: Arc<Mutex<DiagnosticStore>>,
    pub(crate) tripped: Rc<Cell<Option<BudgetKind>>>,
    pub(crate) test_hooks: bool,
}

/// Builds a sandboxed Lua state for one plugin.
pub(crate) fn build(context: &SandboxContext) -> mlua::Result<Lua> {
    let lua = Lua::new_with(
        StdLib::STRING | StdLib::TABLE | StdLib::MATH | StdLib::UTF8,
        LuaOptions::new().catch_rust_panics(false),
    )?;
    lua.set_memory_limit(MEMORY_LIMIT_BYTES)?;

    let globals = lua.globals();
    for name in ["dofile", "loadfile", "load", "collectgarbage"] {
        globals.set(name, Value::Nil)?;
    }
    if let Ok(string_library) = globals.get::<Table>("string") {
        string_library.set("dump", Value::Nil)?;
    }

    install_print(&lua, context)?;
    install_log(&lua, context)?;
    install_host(&lua)?;
    install_require(&lua, context)?;
    install_error_handlers(&lua, context)?;

    if context.test_hooks {
        #[cfg(feature = "test-hooks")]
        install_test(&lua)?;
    }

    Ok(lua)
}

/// Loads the entry script and returns the table it produced.
///
/// The caller runs this under the `Load` budget and owns the Lua state.
pub(crate) fn load_entry(lua: &Lua, dir: &Path, entry: &str) -> mlua::Result<Table> {
    let path = check_entry(dir, entry).map_err(mlua::Error::RuntimeError)?;
    let metadata = std::fs::metadata(&path)
        .map_err(|error| mlua::Error::RuntimeError(format!("cannot inspect the entry: {error}")))?;
    if metadata.len() > MAX_SOURCE_BYTES {
        return Err(mlua::Error::RuntimeError(format!(
            "entry {entry:?} is larger than {MAX_SOURCE_BYTES} bytes"
        )));
    }
    let bytes = std::fs::read(&path)
        .map_err(|error| mlua::Error::RuntimeError(format!("cannot read the entry: {error}")))?;
    let value: Value = lua
        .load(bytes.as_slice())
        .set_name(format!("@{}", entry))
        .set_mode(ChunkMode::Text)
        .eval()?;

    match value {
        Value::Table(table) => Ok(table),
        other => Err(mlua::Error::RuntimeError(format!(
            "the entry script returned {}, not a table",
            other.type_name()
        ))),
    }
}

/// The largest source file accepted, for the entry script and for modules.
pub(crate) const MAX_SOURCE_BYTES: u64 = 1024 * 1024;

fn install_error_handlers(lua: &Lua, context: &SandboxContext) -> mlua::Result<()> {
    let pcall: Function = lua.globals().get("pcall")?;
    let tripped = Rc::clone(&context.tripped);
    let wrapped = lua.create_function(move |lua, args: Variadic<Value>| {
        let result = pcall.call::<MultiValue>(args);
        finish_pcall(lua, result, &tripped)
    })?;
    lua.globals().set("pcall", wrapped)?;

    let xpcall: Function = lua.globals().get("xpcall")?;
    let tripped = Rc::clone(&context.tripped);
    let wrapped = lua.create_function(move |lua, args: Variadic<Value>| {
        let result = xpcall.call::<MultiValue>(args);
        finish_pcall(lua, result, &tripped)
    })?;
    lua.globals().set("xpcall", wrapped)
}

fn finish_pcall(
    lua: &Lua,
    result: mlua::Result<MultiValue>,
    tripped: &Rc<Cell<Option<BudgetKind>>>,
) -> mlua::Result<MultiValue> {
    match result {
        Ok(values) => {
            if let Some(kind) = tripped.get() {
                return Err(budget_error(kind));
            }
            Ok(values)
        }
        Err(error) => {
            if matches!(error, mlua::Error::MemoryError(_))
                || error.to_string().contains("not enough memory")
            {
                tripped.set(Some(BudgetKind::Memory));
            }
            if let Some(kind) = tripped.get() {
                return Err(budget_error(kind));
            }
            let mut values = MultiValue::new();
            values.push_back(Value::Boolean(false));
            values.push_back(Value::String(lua.create_string(error.to_string())?));
            Ok(values)
        }
    }
}

fn install_print(lua: &Lua, context: &SandboxContext) -> mlua::Result<()> {
    let context = context.clone();
    let print = lua.create_function(move |lua, values: Variadic<Value>| {
        let message = values
            .iter()
            .map(|value| tostring(lua, value))
            .collect::<Vec<_>>()
            .join("\t");
        record(&context, Severity::Info, message);
        Ok(())
    })?;
    lua.globals().set("print", print)
}

fn install_log(lua: &Lua, context: &SandboxContext) -> mlua::Result<()> {
    let log = lua.create_table()?;

    let info = context.clone();
    log.set(
        "info",
        lua.create_function(move |lua, value: Value| {
            record(&info, Severity::Info, tostring(lua, &value));
            Ok(())
        })?,
    )?;

    let warn = context.clone();
    log.set(
        "warn",
        lua.create_function(move |lua, value: Value| {
            record(&warn, Severity::Warning, tostring(lua, &value));
            Ok(())
        })?,
    )?;

    let error = context.clone();
    log.set(
        "error",
        lua.create_function(move |lua, value: Value| {
            record(&error, Severity::Error, tostring(lua, &value));
            Ok(())
        })?,
    )?;

    let metatable = lua.create_table()?;
    metatable.set(
        "__index",
        lua.create_function(|_, (_table, key): (Value, String)| -> mlua::Result<Value> {
            Err(mlua::Error::RuntimeError(format!(
                "log.{key} is not defined"
            )))
        })?,
    )?;
    metatable.set(
        "__newindex",
        lua.create_function(
            |_, (_table, key, _value): (Value, String, Value)| -> mlua::Result<()> {
                Err(mlua::Error::RuntimeError(format!(
                    "log.{key} cannot be assigned"
                )))
            },
        )?,
    )?;
    metatable.set("__metatable", "locked")?;
    log.set_metatable(Some(metatable))?;

    lua.globals().set("log", log)
}

fn install_host(lua: &Lua) -> mlua::Result<()> {
    let host = lua.create_table()?;
    host.set("api_version", API_MAJOR)?;
    host.set("platform", std::env::consts::OS)?;

    let metatable = lua.create_table()?;
    metatable.set(
        "__index",
        lua.create_function(|_, (_table, key): (Value, String)| -> mlua::Result<Value> {
            Err(mlua::Error::RuntimeError(format!(
                "host.{key} is not defined"
            )))
        })?,
    )?;
    metatable.set(
        "__newindex",
        lua.create_function(
            |_, (_table, key, _value): (Value, String, Value)| -> mlua::Result<()> {
                Err(mlua::Error::RuntimeError(format!(
                    "host.{key} cannot be assigned"
                )))
            },
        )?,
    )?;
    metatable.set("__metatable", "locked")?;
    host.set_metatable(Some(metatable))?;

    lua.globals().set("host", host)
}

fn install_require(lua: &Lua, context: &SandboxContext) -> mlua::Result<()> {
    let cache = lua.create_table()?;
    let cache_key = lua.create_registry_value(cache)?;
    let loading = Rc::new(std::cell::RefCell::new(HashSet::<String>::new()));
    let context = context.clone();

    let require = lua.create_function(move |lua, name: String| -> mlua::Result<Value> {
        let segments = module_segments(&name).map_err(mlua::Error::RuntimeError)?;
        let cache: Table = lua.registry_value(&cache_key)?;

        let cached: Value = cache.get(name.as_str())?;
        if !cached.is_nil() {
            return Ok(cached);
        }

        if !loading.borrow_mut().insert(name.clone()) {
            return Err(mlua::Error::RuntimeError(format!(
                "require {name:?}: cyclic require"
            )));
        }

        let result = load_module(lua, &context, &name, &segments);
        loading.borrow_mut().remove(&name);
        let value = result
            .map_err(|reason| mlua::Error::RuntimeError(format!("require {name:?}: {reason}")))?;

        cache.set(name.as_str(), value.clone())?;
        Ok(value)
    })?;

    lua.globals().set("require", require)
}

fn load_module(
    lua: &Lua,
    context: &SandboxContext,
    name: &str,
    segments: &[&str],
) -> Result<Value, String> {
    let (path, relative) = resolve_module(&context.dir, name, segments)?;
    let metadata =
        std::fs::metadata(&path).map_err(|error| format!("cannot inspect the module: {error}"))?;
    if metadata.len() > MAX_SOURCE_BYTES {
        return Err(format!(
            "module file is larger than {MAX_SOURCE_BYTES} bytes"
        ));
    }
    let bytes = std::fs::read(&path).map_err(|error| format!("cannot read the module: {error}"))?;
    let value: Value = lua
        .load(bytes.as_slice())
        .set_name(format!("@{relative}"))
        .set_mode(ChunkMode::Text)
        .call(name)
        .map_err(|error| error.to_string())?;
    Ok(if value.is_nil() {
        Value::Boolean(true)
    } else {
        value
    })
}

fn module_segments(name: &str) -> Result<Vec<&str>, String> {
    let segments: Vec<&str> = name.split('.').collect();
    if segments.is_empty()
        || segments.iter().any(|segment| {
            segment.is_empty()
                || !segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        })
    {
        return Err(format!(
            "invalid module name {name:?}: segments must be [A-Za-z0-9_-] and non-empty"
        ));
    }
    Ok(segments)
}

fn resolve_module(dir: &Path, name: &str, segments: &[&str]) -> Result<(PathBuf, String), String> {
    let canonical_dir = std::fs::canonicalize(dir)
        .map_err(|error| format!("cannot resolve the plugin directory: {error}"))?;

    let mut path = dir.to_path_buf();
    let mut expected = Vec::with_capacity(segments.len());
    let mut relative = String::new();
    for (index, segment) in segments.iter().enumerate() {
        if index > 0 {
            relative.push('/');
        }
        relative.push_str(segment);
        if index + 1 == segments.len() {
            let file = format!("{segment}.lua");
            relative.push_str(".lua");
            path.push(&file);
            expected.push(file);
        } else {
            path.push(segment);
            expected.push((*segment).to_owned());
        }
    }

    let canonical = std::fs::canonicalize(&path)
        .map_err(|error| format!("module {name:?} was not found: {error}"))?;
    if !canonical.starts_with(&canonical_dir) {
        return Err(format!(
            "module {name:?} resolves outside the plugin directory"
        ));
    }
    let metadata = std::fs::metadata(&canonical)
        .map_err(|error| format!("cannot inspect module {name:?}: {error}"))?;
    if !metadata.is_file() {
        return Err(format!("module {name:?} is not a regular file"));
    }
    check_case(&canonical_dir, &expected, name)?;

    Ok((canonical, relative))
}

/// Resolves the entry script and checks containment and on-disk letter case.
pub(crate) fn check_entry(dir: &Path, entry: &str) -> Result<PathBuf, String> {
    let canonical_dir = std::fs::canonicalize(dir)
        .map_err(|error| format!("cannot resolve the plugin directory: {error}"))?;
    let target = dir.join(entry_path_from(entry));
    let canonical = std::fs::canonicalize(&target)
        .map_err(|error| format!("entry {entry:?} cannot be resolved: {error}"))?;

    if !canonical.starts_with(&canonical_dir) {
        return Err(format!(
            "entry {entry:?} resolves outside the plugin directory"
        ));
    }
    let metadata = std::fs::metadata(&canonical)
        .map_err(|error| format!("cannot inspect entry {entry:?}: {error}"))?;
    if !metadata.is_file() {
        return Err(format!("entry {entry:?} is not a regular file"));
    }

    let expected: Vec<String> = entry.split('/').map(str::to_owned).collect();
    check_case(&canonical_dir, &expected, entry)?;
    Ok(canonical)
}

fn check_case(canonical_dir: &Path, expected: &[String], label: &str) -> Result<(), String> {
    let mut current = canonical_dir.to_path_buf();
    for expected in expected {
        let entries = std::fs::read_dir(&current)
            .map_err(|error| format!("cannot read {}: {error}", current.display()))?;
        let names: Vec<String> = entries
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();

        if names.iter().any(|name| name == expected) {
            current.push(expected);
            continue;
        }
        if let Some(actual) = names
            .iter()
            .find(|name| name.eq_ignore_ascii_case(expected))
        {
            return Err(format!(
                "{label:?} is stored as {actual:?} on disk; the manifest says {expected:?}"
            ));
        }
        return Err(format!("{label:?} component {expected:?} was not found"));
    }
    Ok(())
}

fn record(context: &SandboxContext, severity: Severity, message: impl Into<String>) {
    let diagnostic =
        Diagnostic::for_plugin(&context.plugin, context.phase.get(), severity, message);
    let mut store = context
        .diagnostics
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    store.record(&context.plugin, diagnostic);
}

fn tostring(lua: &Lua, value: &Value) -> String {
    match lua.globals().get::<Function>("tostring") {
        Ok(function) => function
            .call::<String>(value.clone())
            .unwrap_or_else(|_| "<?>".to_owned()),
        Err(_) => "<?>".to_owned(),
    }
}

#[cfg(feature = "test-hooks")]
fn install_test(lua: &Lua) -> mlua::Result<()> {
    let table = lua.create_table()?;
    table.set(
        "panic",
        lua.create_function(|_, ()| -> mlua::Result<()> { panic!("test-hooks panic") })?,
    )?;
    table.set(
        "thread_name",
        lua.create_function(|_, ()| Ok(std::thread::current().name().map(str::to_owned)))?,
    )?;
    lua.globals().set("__test", table)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_names_follow_the_addendum() {
        for good in ["cards", "views.cards", "a-b_c.1"] {
            assert!(module_segments(good).is_ok(), "{good}");
        }
        for bad in ["", ".", "a.", ".a", "a..b", "../x", "/x", "a/b", "a b"] {
            assert!(module_segments(bad).is_err(), "{bad}");
        }
    }
}
