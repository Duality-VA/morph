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
            let bytes = unsigned_arg(&args, 0, "fmt.size", "bytes")?;
            text(lua, format::size(bytes))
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
            let n = unsigned_arg(&args, 0, "fmt.count", "n")?;
            let noun = match args.get(1) {
                Some(Value::String(text)) => String::from_utf8_lossy(&text.as_bytes()).into_owned(),
                _ => {
                    return Err(argument_error(
                        "fmt.count: argument `noun` must be a string".to_owned(),
                    ));
                }
            };
            text(lua, format::count(n, &noun))
        })?,
    )?;

    let fmt = lock(lua, &fmt, "fmt")?;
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

fn integer_arg(
    args: &Variadic<Value>,
    index: usize,
    function: &str,
    name: &str,
) -> mlua::Result<i64> {
    match args.get(index) {
        Some(Value::Integer(value)) => Ok(*value),
        // R17.5: a float whose integral value lies outside −2^63 ..= 2^63−1
        // counts as non-integral. `i64::MAX as f64` rounds up to exactly
        // 2^63, so the upper bound must be exclusive or 2^63 slips through
        // and saturates.
        Some(Value::Number(value))
            if value.is_finite()
                && value.fract() == 0.0
                && *value >= i64::MIN as f64
                && *value < i64::MAX as f64 =>
        {
            Ok(*value as i64)
        }
        _ => Err(argument_error(format!(
            "{function}: argument `{name}` must be an integer"
        ))),
    }
}

fn unsigned_arg(
    args: &Variadic<Value>,
    index: usize,
    function: &str,
    name: &str,
) -> mlua::Result<u64> {
    match args.get(index) {
        Some(Value::Integer(value)) if *value >= 0 => Ok(*value as u64),
        // The same Lua integer range as `integer_arg` (R17.5).
        Some(Value::Number(value))
            if value.is_finite()
                && value.fract() == 0.0
                && *value >= 0.0
                && *value < i64::MAX as f64 =>
        {
            Ok(*value as u64)
        }
        _ => Err(argument_error(format!(
            "{function}: argument `{name}` must be a non-negative integer"
        ))),
    }
}

fn text(lua: &Lua, value: String) -> mlua::Result<MultiValue> {
    let mut values = MultiValue::new();
    values.push_back(Value::String(lua.create_string(&value)?));
    Ok(values)
}

fn argument_error(message: String) -> mlua::Error {
    mlua::Error::RuntimeError(message)
}
