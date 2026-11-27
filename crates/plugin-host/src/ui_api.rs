//! The Lua `ui` and `action` namespaces (`plugin.md` §11).
//!
//! Both are only usable during `render`; outside it they return `nil` and a
//! `NotAvailable` table without looking at their arguments. Inside `render`
//! they copy a plain table and add `type`, and never validate.

use mlua::{Lua, MultiValue, Table, Value, Variadic};

use crate::budget::Phase;
use crate::sandbox::SandboxContext;

/// The 17 Element_Type constructor names.
const ELEMENT_TYPES: [&str; 17] = [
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
];

/// Installs the locked `ui` and `action` tables.
pub(crate) fn install(lua: &Lua, context: &SandboxContext) -> mlua::Result<()> {
    let ui = lua.create_table()?;
    for element_type in ELEMENT_TYPES {
        let function = ui_function(lua, context, element_type)?;
        ui.set(element_type, function)?;
    }
    lock(lua, &ui, "ui")?;
    lua.globals().set("ui", ui)?;

    let action = lua.create_table()?;
    let open = action_function(lua, context, ActionFunction::Open)?;
    action.set("open", open)?;
    let select = action_function(lua, context, ActionFunction::Select)?;
    action.set("select", select)?;
    lock(lua, &action, "action")?;
    lua.globals().set("action", action)
}

/// Locks a namespace table like `log` and `host`.
pub(crate) fn lock(lua: &Lua, namespace: &Table, name: &'static str) -> mlua::Result<()> {
    let metatable = lua.create_table()?;
    metatable.set(
        "__index",
        lua.create_function(
            move |_, (_table, key): (Value, String)| -> mlua::Result<Value> {
                Err(mlua::Error::RuntimeError(format!(
                    "{name}.{key} is not defined"
                )))
            },
        )?,
    )?;
    metatable.set(
        "__newindex",
        lua.create_function(
            move |_, (_table, key, _value): (Value, String, Value)| -> mlua::Result<()> {
                Err(mlua::Error::RuntimeError(format!(
                    "{name}.{key} cannot be assigned"
                )))
            },
        )?,
    )?;
    metatable.set("__metatable", "locked")?;
    namespace.set_metatable(Some(metatable))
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
        if element_type != "divider" && element_type != "spacer" {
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
        }
    })
}

fn select_ids(lua: &Lua, ids: &Table, function: &str) -> mlua::Result<Table> {
    let copy = lua.create_table()?;
    let mut length = 0_i64;
    for pair in ids.pairs::<Value, Value>() {
        let (key, value) = pair?;
        match key {
            Value::Integer(index) if index >= 1 => {
                length = length.max(index);
                if let Value::String(text) = value {
                    copy.raw_set(index, Value::String(text))?;
                } else {
                    return Err(argument_error(format!(
                        "{function}: `ids`[{index}] must be a string"
                    )));
                }
            }
            other => {
                return Err(argument_error(format!(
                    "{function}: `ids` has an invalid key of type {}",
                    other.type_name()
                )));
            }
        }
    }
    if length > 0 {
        for index in 1..=length {
            if matches!(copy.raw_get::<Value>(index)?, Value::Nil) {
                return Err(argument_error(format!(
                    "{function}: `ids` must have keys 1 to n without gaps"
                )));
            }
        }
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
