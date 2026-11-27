//! The Lua `fmt` namespace (`plugin.md` §11), over `view_model::format`.

use mlua::{Lua, MultiValue, Value, Variadic};
use view_model::format::{self, FixedOffset, ZoneOffsets};

use crate::budget::Phase;
use crate::sandbox::SandboxContext;
use crate::ui_api::lock;

/// Installs the locked `fmt` table.
pub(crate) fn install(lua: &Lua, context: &SandboxContext) -> mlua::Result<()> {
    let fmt = lua.create_table()?;

    let size_context = context.clone();
    fmt.set(
        "size",
        lua.create_function(move |lua, args: Variadic<Value>| {
            if let Some(values) = unavailable(lua, &size_context, "fmt.size")? {
                return Ok(values);
            }
            let bytes = number_arg(&args, 0, "fmt.size", "bytes")?;
            if !(0.0..=(u64::MAX as f64)).contains(&bytes) {
                return Err(argument_error(
                    "fmt.size: argument `bytes` must be a non-negative integer".to_owned(),
                ));
            }
            text(lua, format::size(bytes as u64))
        })?,
    )?;

    let date_context = context.clone();
    fmt.set(
        "date",
        lua.create_function(move |lua, args: Variadic<Value>| {
            if let Some(values) = unavailable(lua, &date_context, "fmt.date")? {
                return Ok(values);
            }
            let ms = integer_arg(&args, 0, "fmt.date", "ms")?;
            let zone: &dyn ZoneOffsets = match date_context.zone.as_deref() {
                Some(zone) => zone,
                None => &FixedOffset::UTC,
            };
            text(lua, format::date(ms, zone))
        })?,
    )?;

    let relative_context = context.clone();
    fmt.set(
        "relative",
        lua.create_function(move |lua, args: Variadic<Value>| {
            if let Some(values) = unavailable(lua, &relative_context, "fmt.relative")? {
                return Ok(values);
            }
            let ms = integer_arg(&args, 0, "fmt.relative", "ms")?;
            let now = integer_arg(&args, 1, "fmt.relative", "now")?;
            text(lua, format::relative(ms, now))
        })?,
    )?;

    let count_context = context.clone();
    fmt.set(
        "count",
        lua.create_function(move |lua, args: Variadic<Value>| {
            if let Some(values) = unavailable(lua, &count_context, "fmt.count")? {
                return Ok(values);
            }
            let n = number_arg(&args, 0, "fmt.count", "n")?;
            if !(0.0..=(u64::MAX as f64)).contains(&n) {
                return Err(argument_error(
                    "fmt.count: argument `n` must be a non-negative integer".to_owned(),
                ));
            }
            let noun = match args.get(1) {
                Some(Value::String(text)) => String::from_utf8_lossy(&text.as_bytes()).into_owned(),
                _ => {
                    return Err(argument_error(
                        "fmt.count: argument `noun` must be a string".to_owned(),
                    ));
                }
            };
            text(lua, format::count(n as u64, &noun))
        })?,
    )?;

    lock(lua, &fmt, "fmt")?;
    lua.globals().set("fmt", fmt)
}

/// Returns `nil, {code = "NotAvailable"}` during `Load` (Addition C-3).
fn unavailable(
    lua: &Lua,
    context: &SandboxContext,
    function: &str,
) -> mlua::Result<Option<MultiValue>> {
    if !matches!(context.phase.get(), Some(Phase::Load) | None) {
        return Ok(None);
    }
    let message = match context.phase.get() {
        Some(phase) => format!("{function} is not available in the {phase} phase"),
        None => format!("{function} is not available in this phase"),
    };
    let table = lua.create_table()?;
    table.raw_set("code", "NotAvailable")?;
    table.raw_set("message", message)?;
    let mut values = MultiValue::new();
    values.push_back(Value::Nil);
    values.push_back(Value::Table(table));
    Ok(Some(values))
}

fn number_arg(
    args: &Variadic<Value>,
    index: usize,
    function: &str,
    name: &str,
) -> mlua::Result<f64> {
    match args.get(index) {
        Some(Value::Integer(value)) => Ok(*value as f64),
        Some(Value::Number(value)) if value.is_finite() && value.fract() == 0.0 => Ok(*value),
        _ => Err(argument_error(format!(
            "{function}: argument `{name}` must be a number"
        ))),
    }
}

fn integer_arg(
    args: &Variadic<Value>,
    index: usize,
    function: &str,
    name: &str,
) -> mlua::Result<i64> {
    let value = number_arg(args, index, function, name)?;
    if value < i64::MIN as f64 || value > i64::MAX as f64 {
        return Err(argument_error(format!(
            "{function}: argument `{name}` is outside the integer range"
        )));
    }
    Ok(value as i64)
}

fn text(lua: &Lua, value: String) -> mlua::Result<MultiValue> {
    let mut values = MultiValue::new();
    values.push_back(Value::String(lua.create_string(&value)?));
    Ok(values)
}

fn argument_error(message: String) -> mlua::Error {
    mlua::Error::RuntimeError(message)
}
