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

    let number_context = context.clone();
    fmt.set(
        "number",
        lua.create_function(move |lua, args: Variadic<Value>| {
            if let Some(values) = unavailable(lua, &number_context, "fmt.number")? {
                return Ok(values);
            }
            let value = finite_arg(&args, 0, "fmt.number", "value")?;
            let decimals = integer_arg(&args, 1, "fmt.number", "decimals")?;
            if !(0..=6).contains(&decimals) {
                return Err(argument_error(
                    "fmt.number: argument `decimals` must be between 0 and 6".to_owned(),
                ));
            }
            optional_text(lua, format::number(value, decimals as u8))
        })?,
    )?;

    let money_context = context.clone();
    fmt.set(
        "money",
        lua.create_function(move |lua, args: Variadic<Value>| {
            if let Some(values) = unavailable(lua, &money_context, "fmt.money")? {
                return Ok(values);
            }
            let value = finite_arg(&args, 0, "fmt.money", "value")?;
            let currency = match args.get(1) {
                None | Some(Value::Nil) => None,
                Some(Value::String(text)) => {
                    let code = String::from_utf8_lossy(&text.as_bytes()).into_owned();
                    match view_model::template::Currency::new(&code) {
                        Some(currency) => Some(currency),
                        None => {
                            return Err(argument_error(
                                "fmt.money: argument `currency` must be three uppercase letters"
                                    .to_owned(),
                            ));
                        }
                    }
                }
                _ => {
                    return Err(argument_error(
                        "fmt.money: argument `currency` must be a string".to_owned(),
                    ));
                }
            };
            optional_text(lua, format::money(value, currency))
        })?,
    )?;

    let percent_context = context.clone();
    fmt.set(
        "percent",
        lua.create_function(move |lua, args: Variadic<Value>| {
            if let Some(values) = unavailable(lua, &percent_context, "fmt.percent")? {
                return Ok(values);
            }
            let value = finite_arg(&args, 0, "fmt.percent", "value")?;
            optional_text(lua, format::percent(value))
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

fn finite_arg(
    args: &Variadic<Value>,
    index: usize,
    function: &str,
    name: &str,
) -> mlua::Result<f64> {
    match args.get(index) {
        Some(Value::Integer(value)) => Ok(*value as f64),
        Some(Value::Number(value)) if value.is_finite() => Ok(*value),
        _ => Err(argument_error(format!(
            "{function}: argument `{name}` must be a finite number"
        ))),
    }
}

/// A formatted string, or `nil` when the formatter rejects the value.
fn optional_text(lua: &Lua, value: Option<String>) -> mlua::Result<MultiValue> {
    match value {
        Some(value) => text(lua, value),
        None => Ok(MultiValue::new()),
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
