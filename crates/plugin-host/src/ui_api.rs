//! The Lua `ui` and `action` namespaces (`plugin.md` §11).
//!
//! Both are only usable during `render`; outside it they return `nil` and a
//! `NotAvailable` table without looking at their arguments. Inside `render`
//! they copy a plain table and add `type`, and never validate.

use mlua::{Lua, MultiValue, Table, Value, Variadic};

use crate::budget::Phase;
use crate::sandbox::SandboxContext;

/// The 19 Element_Type constructor names.
const ELEMENT_TYPES: [&str; 19] = [
    "column",
    "row",
    "container",
    "scrollable",
    "spacer",
    "divider",
    "text",
    "icon",
    "badge",
    "progress",
    "button",
    "input",
    "toggle",
    "select",
    "table",
    "tree",
    "grid",
    "cards",
    "image",
];

/// Installs the locked `ui` and `action` tables.
pub(crate) fn install(lua: &Lua, context: &SandboxContext) -> mlua::Result<()> {
    let ui = lua.create_table()?;
    for element_type in ELEMENT_TYPES {
        let function = ui_function(lua, context, element_type)?;
        ui.set(element_type, function)?;
    }
    let ui = lock(lua, &ui, "ui")?;
    lua.globals().set("ui", ui)?;

    let action = lua.create_table()?;
    let open = action_function(lua, context, ActionFunction::Open)?;
    action.set("open", open)?;
    let select = action_function(lua, context, ActionFunction::Select)?;
    action.set("select", select)?;
    let open_uri = action_function(lua, context, ActionFunction::OpenUri)?;
    action.set("open_uri", open_uri)?;
    let open_with = action_function(lua, context, ActionFunction::OpenWith)?;
    action.set("open_with", open_with)?;
    let action = lock(lua, &action, "action")?;
    lua.globals().set("action", action)
}

/// Locks a namespace table and returns the proxy to install as the global.
///
/// The proxy reads through to `namespace` and raises on every assignment, to
/// a new key and to an existing one alike (Requirement 4.1; assigning an
/// existing key on a plain table would bypass `__newindex`). The namespace
/// itself stays reachable only through the proxy, and the sandbox exposes no
/// `rawset`/`rawget` that could reach around it.
pub(crate) fn lock(lua: &Lua, namespace: &Table, name: &str) -> mlua::Result<Table> {
    let chunk = lua
        .load(
            r#"
            local ns, ns_name = ...
            local proxy = {}
            setmetatable(proxy, {
                __index = function(_, key)
                    local value = ns[key]
                    if value == nil then
                        error(ns_name .. "." .. tostring(key) .. " is not defined", 2)
                    end
                    return value
                end,
                __newindex = function(_, key, _)
                    error(ns_name .. "." .. tostring(key) .. " cannot be assigned", 2)
                end,
                __metatable = "locked",
            })
            return proxy
            "#,
        )
        .set_name(format!("@lock:{name}"));
    chunk.call::<Table>((namespace.clone(), name.to_owned()))
}

fn ui_function(
    lua: &Lua,
    context: &SandboxContext,
    element_type: &'static str,
) -> mlua::Result<mlua::Function> {
    let context = context.clone();
    lua.create_function(move |lua, args: Variadic<Value>| {
        let function = format!("ui.{element_type}");
        if !in_render(&context) {
            return not_available(lua, &function, context.phase.get());
        }

        let table = lua.create_table()?;
        if element_type == "divider" || element_type == "spacer" {
            // R9.2 applies to every constructor: a table argument is copied,
            // `grow` included. No argument or nil is an empty table (R9.3),
            // and a wrong-type argument raises no error (R9.8 exempts them).
            if let Some(Value::Table(argument)) = args.first() {
                copy_raw(argument, &table)?;
            }
        } else {
            let Some(Value::Table(argument)) = args.first() else {
                return Err(argument_error(format!(
                    "{function}: argument 1 must be a table"
                )));
            };
            copy_raw(argument, &table)?;
        }
        table.raw_set("type", element_type)?;
        Ok(one(Value::Table(table)))
    })
}

fn copy_raw(from: &Table, to: &Table) -> mlua::Result<()> {
    for pair in from.pairs::<Value, Value>() {
        let (key, value) = pair?;
        to.raw_set(key, value)?;
    }
    Ok(())
}

enum ActionFunction {
    Open,
    Select,
    OpenUri,
    OpenWith,
}

fn action_function(
    lua: &Lua,
    context: &SandboxContext,
    kind: ActionFunction,
) -> mlua::Result<mlua::Function> {
    let context = context.clone();
    let name = match kind {
        ActionFunction::Open => "open",
        ActionFunction::Select => "select",
        ActionFunction::OpenUri => "open_uri",
        ActionFunction::OpenWith => "open_with",
    };
    lua.create_function(move |lua, args: Variadic<Value>| {
        let function = format!("action.{name}");
        if !in_render(&context) {
            return not_available(lua, &function, context.phase.get());
        }
        match kind {
            ActionFunction::Open => {
                let Some(Value::String(id)) = args.first() else {
                    return Err(argument_error(format!(
                        "{function}: argument `id` must be a string"
                    )));
                };
                let table = lua.create_table()?;
                table.raw_set("type", "host.open")?;
                table.raw_set("id", Value::String(id.clone()))?;
                Ok(one(Value::Table(table)))
            }
            ActionFunction::Select => {
                let Some(Value::Table(ids)) = args.first() else {
                    return Err(argument_error(format!(
                        "{function}: argument `ids` must be a table"
                    )));
                };
                let copy = select_ids(lua, ids, &function)?;
                let table = lua.create_table()?;
                table.raw_set("type", "host.select")?;
                table.raw_set("ids", copy)?;
                Ok(one(Value::Table(table)))
            }
            ActionFunction::OpenUri => {
                let Some(Value::String(uri)) = args.first() else {
                    return Err(argument_error(format!(
                        "{function}: argument `uri` must be a string"
                    )));
                };
                let bytes = uri.as_bytes();
                if bytes.is_empty() || bytes.len() > URI_ARGUMENT_BYTES {
                    return Err(argument_error(format!(
                        "{function}: argument `uri` must be 1 to {URI_ARGUMENT_BYTES} bytes"
                    )));
                }
                let table = lua.create_table()?;
                table.raw_set("type", "host.open_uri")?;
                table.raw_set("uri", Value::String(uri.clone()))?;
                context
                    .issued_host_actions
                    .borrow_mut()
                    .insert(table.to_pointer() as usize);
                Ok(one(Value::Table(table)))
            }
            ActionFunction::OpenWith => {
                let Some(Value::String(id)) = args.first() else {
                    return Err(argument_error(format!(
                        "{function}: argument `id` must be a string"
                    )));
                };
                let Some(Value::String(role)) = args.get(1) else {
                    return Err(argument_error(format!(
                        "{function}: argument `role` must be a string"
                    )));
                };
                let role_text = role.to_str()?;
                let Some(role) = view_model::action::Role::parse(&role_text) else {
                    return Err(argument_error(format!(
                        "{function}: argument `role` must be one of: editor"
                    )));
                };
                let table = lua.create_table()?;
                table.raw_set("type", "host.open_with")?;
                table.raw_set("id", Value::String(id.clone()))?;
                table.raw_set("role", role.as_str())?;
                context
                    .issued_host_actions
                    .borrow_mut()
                    .insert(table.to_pointer() as usize);
                Ok(one(Value::Table(table)))
            }
        }
    })
}

/// The largest URI `action.open_uri` accepts.
const URI_ARGUMENT_BYTES: usize = 2_048;

/// Copies `ids` into a fresh table, checking the keys of `action.select`.
///
/// The entries are collected and checked in sorted order, never by walking a
/// plugin-chosen index range: `ids[10^9] = "x"` costs one key, not a billion
/// raw reads (Requirement 15.4, B3).
fn select_ids(lua: &Lua, ids: &Table, function: &str) -> mlua::Result<Table> {
    let copy = lua.create_table()?;
    let mut entries: Vec<(i64, mlua::LuaString)> = Vec::new();
    for pair in ids.pairs::<Value, Value>() {
        let (key, value) = pair?;
        match key {
            Value::Integer(index) if index >= 1 => {
                let Value::String(text) = value else {
                    return Err(argument_error(format!(
                        "{function}: `ids`[{index}] must be a string"
                    )));
                };
                entries.push((index, text));
            }
            Value::Integer(index) => {
                return Err(argument_error(format!(
                    "{function}: `ids` has an invalid key {index}; keys must be the integers 1 to n"
                )));
            }
            other => {
                return Err(argument_error(format!(
                    "{function}: `ids` has a key of type {}; keys must be the integers 1 to n",
                    other.type_name()
                )));
            }
        }
    }
    entries.sort_by_key(|(index, _)| *index);
    for (position, (index, text)) in entries.into_iter().enumerate() {
        let expected = position as i64 + 1;
        if index != expected {
            return Err(argument_error(format!(
                "{function}: `ids` must have the integer keys 1 to n with no gaps; found key {index}"
            )));
        }
        copy.raw_set(expected, Value::String(text))?;
    }
    Ok(copy)
}

fn in_render(context: &SandboxContext) -> bool {
    context.phase.get() == Some(Phase::Render)
}

fn not_available(lua: &Lua, function: &str, phase: Option<Phase>) -> mlua::Result<MultiValue> {
    let message = match phase {
        Some(phase) => format!("{function} is not available in the {phase} phase"),
        None => format!("{function} is not available in this phase"),
    };
    let table = lua.create_table()?;
    table.raw_set("code", "NotAvailable")?;
    table.raw_set("message", message)?;
    let mut values = MultiValue::new();
    values.push_back(Value::Nil);
    values.push_back(Value::Table(table));
    Ok(values)
}

fn one(value: Value) -> MultiValue {
    let mut values = MultiValue::new();
    values.push_back(value);
    values
}

fn argument_error(message: String) -> mlua::Error {
    mlua::Error::RuntimeError(message)
}
