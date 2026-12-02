//! The Lua `doc` namespace: bounded file readers and `doc.parse_date`.
//!
//! Why this file exists: a scraper needs office, PDF and data files, and the
//! parsing must never run on a Lua thread or exceed its bounds. This file does
//! the checks, hands the bytes to the reader pool and turns the result into
//! Lua tables.

use std::time::{Duration, Instant};

use engine_core::ReadOptions;
use mlua::{Lua, MultiValue, Value, Variadic};

use crate::api_args::{
    argument_error, display_id, engine_code, error_result, ids, integer_option, one, record,
    string_arg, table_arg, timeout,
};
use crate::budget::Phase;
use crate::diagnostics::Severity;
use crate::limits::{
    FS_CALL_TIMEOUT_MS, READER_INPUT_BYTES, READER_MAX_PAGES, READER_MAX_ROWS,
    READER_MAX_TEXT_BYTES,
};
use crate::reader::date::parse_date;
use crate::reader::{
    Cell, MetaValue, ReadJob, ReadOpts, ReaderError, ReaderKind, ReaderResult, ReaderTable,
    SheetSel,
};
use crate::sandbox::SandboxContext;
use crate::session::SessionId;

/// Installs the locked `doc` table.
pub(crate) fn install(lua: &Lua, context: &SandboxContext) -> mlua::Result<()> {
    let doc = lua.create_table()?;

    let read_context = context.clone();
    doc.set(
        "read",
        lua.create_function(move |lua, args: Variadic<Value>| {
            read(lua, &read_context, args.into_iter().collect())
        })?,
    )?;

    let date_context = context.clone();
    doc.set(
        "parse_date",
        lua.create_function(move |lua, args: Variadic<Value>| {
            parse_date_call(lua, &date_context, args.into_iter().collect())
        })?,
    )?;

    let doc = crate::ui_api::lock(lua, &doc, "doc")?;
    lua.globals().set("doc", doc)
}

fn read(lua: &Lua, context: &SandboxContext, args: Vec<Value>) -> mlua::Result<MultiValue> {
    if !matches!(context.phase.get(), Some(Phase::Update | Phase::ScrapeRun)) {
        let id = display_id(&args);
        return error_result(lua, "NotAvailable", format!("doc.read({id}): NotAvailable"));
    }
    let id = string_arg(&args, 0, "doc.read")?;
    let options = table_arg(&args, 1, "doc.read")?;

    let sheets = sheets_option(&options)?;
    if sheets.len() > 8 {
        return Err(argument_error(
            "doc.read: option `sheets` must hold at most 8 entries".to_owned(),
        ));
    }
    let max_rows = integer_option(&options, "max_rows", "doc.read")?
        .unwrap_or(i64::from(crate::reader::ReadOpts::default().max_rows));
    if !(1..=i64::from(READER_MAX_ROWS)).contains(&max_rows) {
        return Err(argument_error(format!(
            "doc.read: option `max_rows` must be 1 to {READER_MAX_ROWS}, got {max_rows}"
        )));
    }
    let max_text = integer_option(&options, "max_text", "doc.read")?
        .unwrap_or(i64::from(crate::reader::ReadOpts::default().max_text));
    if !(1..=i64::from(READER_MAX_TEXT_BYTES)).contains(&max_text) {
        return Err(argument_error(format!(
            "doc.read: option `max_text` must be 1 to {READER_MAX_TEXT_BYTES}, got {max_text}"
        )));
    }
    let pages = integer_option(&options, "pages", "doc.read")?
        .unwrap_or(i64::from(crate::reader::ReadOpts::default().pages));
    if !(1..=i64::from(READER_MAX_PAGES)).contains(&pages) {
        return Err(argument_error(format!(
            "doc.read: option `pages` must be 1 to {READER_MAX_PAGES}, got {pages}"
        )));
    }

    let Some(access) = context.fs.as_ref() else {
        return error_result(lua, "Unsupported", format!("doc.read({id}): Unsupported"));
    };

    let (path, session, name) = {
        let ids = ids(context);
        let Some(record) = ids.lookup(&SessionId::new(id.clone())).cloned() else {
            return error_result(lua, "OutOfScope", format!("doc.read({id}): OutOfScope"));
        };
        if record.is_symlink() {
            return error_result(lua, "OutOfScope", format!("doc.read({id}): OutOfScope"));
        }
        if record.is_directory() {
            return error_result(lua, "IsDirectory", format!("doc.read({id}): IsDirectory"));
        }
        if crate::fs_api::hidden_refused(context, &ids, &record) {
            return error_result(
                lua,
                "NotGranted",
                "hidden entries need the \"hidden_entries\" permission, which is not granted"
                    .to_owned(),
            );
        }
        (
            record.path.clone(),
            ids.session(),
            record.path.display_name().unwrap_or_default(),
        )
    };

    if context.phase.get() == Some(Phase::ScrapeRun) {
        if context.call_meter.doc_reads() >= crate::limits::DOC_READS_PER_ENTRY {
            return error_result(lua, "TooLarge", format!("doc.read({id}): TooLarge"));
        }
        context.call_meter.count_doc_read();
    }

    let stat = match crate::fs_api::wait(access, context, {
        let vfs = std::sync::Arc::clone(&access.vfs);
        let path = path.clone();
        async move { vfs.stat(&path).await }
    }) {
        Ok(Ok(entry)) => entry,
        Ok(Err(error)) => {
            let code = engine_code(&error);
            return error_result(lua, code, format!("doc.read({id}): {code}"));
        }
        Err(()) => {
            timeout(context, "doc.read", &id);
            return error_result(lua, "Timeout", format!("doc.read({id}): Timeout"));
        }
    };
    if stat.size.is_some_and(|size| size > READER_INPUT_BYTES) {
        return error_result(lua, "TooLarge", format!("doc.read({id}): TooLarge"));
    }

    let read_options = ReadOptions {
        offset: 0,
        max_bytes: READER_INPUT_BYTES + 1,
    };
    let bytes = match crate::fs_api::wait(access, context, {
        let vfs = std::sync::Arc::clone(&access.vfs);
        let path = path.clone();
        async move { vfs.read(&path, read_options).await }
    }) {
        Ok(Ok(result)) => result.bytes,
        Ok(Err(error)) => {
            let code = engine_code(&error);
            return error_result(lua, code, format!("doc.read({id}): {code}"));
        }
        Err(()) => {
            timeout(context, "doc.read", &id);
            return error_result(lua, "Timeout", format!("doc.read({id}): Timeout"));
        }
    };
    if bytes.len() as u64 > READER_INPUT_BYTES {
        return error_result(lua, "TooLarge", format!("doc.read({id}): TooLarge"));
    }

    if ids(context).session() != session {
        return error_result(lua, "OutOfScope", format!("doc.read({id}): OutOfScope"));
    }

    let remaining = context.call_meter.fs_remaining();
    if remaining.is_zero() {
        return error_result(lua, "Timeout", format!("doc.read({id}): Timeout"));
    }
    let deadline = Instant::now() + Duration::from_millis(FS_CALL_TIMEOUT_MS).min(remaining);
    let ext = path
        .file_name()
        .and_then(|name| std::path::Path::new(name).extension())
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_owned();
    let opts = ReadOpts {
        sheets,
        max_rows: max_rows as u32,
        max_text: max_text as u32,
        pages: pages as u8,
        name: Some(name),
    };

    let (sender, receiver) = std::sync::mpsc::channel();
    context.reader.submit(
        ReadJob::new(bytes, ext, opts, deadline),
        Box::new(move |result| {
            let _ = sender.send(result);
        }),
    );
    let started = Instant::now();
    let outcome = match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(result) => result,
        Err(_) => {
            context.reader.abandon();
            Err(ReaderError::Timeout)
        }
    };
    context.call_meter.add_fs(started.elapsed());

    if ids(context).session() != session {
        return error_result(lua, "OutOfScope", format!("doc.read({id}): OutOfScope"));
    }

    match outcome {
        Ok(result) => Ok(one(Value::Table(result_table(lua, &result)?))),
        Err(error) => {
            let code = reader_code(&error);
            if matches!(error, ReaderError::Internal { .. }) {
                record(
                    context,
                    Severity::Warning,
                    format!(
                        "doc.read: the {} reader failed (internal error)",
                        kind_name(reader_kind(&error))
                    ),
                );
            }
            let reason = match &error {
                ReaderError::Unsupported { what } => format!(" ({what})"),
                ReaderError::Corrupt { detail, .. } => format!(" ({detail})"),
                _ => String::new(),
            };
            error_result(lua, code, format!("doc.read({id}): {code}{reason}"))
        }
    }
}

fn sheets_option(options: &Option<mlua::Table>) -> mlua::Result<Vec<SheetSel>> {
    let Some(options) = options else {
        return Ok(Vec::new());
    };
    match options.raw_get::<Value>("sheets") {
        Ok(Value::Nil) => Ok(Vec::new()),
        Ok(Value::Table(sheets)) => {
            let mut selected = Vec::new();
            for value in sheets.sequence_values::<Value>() {
                match value? {
                    Value::String(text) => selected.push(SheetSel::Name(
                        text.to_str()
                            .map_err(|_| {
                                argument_error(
                                    "doc.read: option `sheets` names must be UTF-8".to_owned(),
                                )
                            })?
                            .to_string(),
                    )),
                    Value::Integer(index) if index >= 1 => {
                        selected.push(SheetSel::Index(index as u32));
                    }
                    _ => {
                        return Err(argument_error(
                            "doc.read: option `sheets` must hold names or 1-based indexes"
                                .to_owned(),
                        ));
                    }
                }
            }
            Ok(selected)
        }
        Ok(other) => Err(argument_error(format!(
            "doc.read: option `sheets` must be a table, got {}",
            other.type_name()
        ))),
        Err(error) => Err(argument_error(format!(
            "doc.read: cannot read option `sheets`: {error}"
        ))),
    }
}

fn result_table(lua: &Lua, result: &ReaderResult) -> mlua::Result<mlua::Table> {
    let table = lua.create_table()?;
    table.raw_set("kind", kind_name(result.kind))?;
    table.raw_set("meta", meta_table(lua, &result.meta)?)?;
    table.raw_set(
        "text",
        match &result.text {
            Some(text) => Value::String(lua.create_string(text)?),
            None => Value::Nil,
        },
    )?;
    let tables = lua.create_table()?;
    for (index, sheet) in result.tables.iter().enumerate() {
        tables.raw_set(index + 1, table_table(lua, sheet)?)?;
    }
    table.raw_set("tables", tables)?;
    table.raw_set("truncated", result.truncated)?;
    Ok(table)
}

fn table_table(lua: &Lua, table: &ReaderTable) -> mlua::Result<mlua::Table> {
    let value = lua.create_table()?;
    value.raw_set("name", lua.create_string(&table.name)?)?;
    value.raw_set("columns", table.columns)?;
    let rows = lua.create_table()?;
    for (index, row) in table.rows.iter().enumerate() {
        let lua_row = lua.create_table()?;
        for (cell_index, cell) in row.iter().enumerate() {
            if let Some(cell) = cell_value(lua, cell)? {
                lua_row.raw_set(cell_index + 1, cell)?;
            }
        }
        rows.raw_set(index + 1, lua_row)?;
    }
    value.raw_set("rows", rows)?;
    match &table.header {
        Some(header) => {
            let lua_header = lua.create_table()?;
            for (index, text) in header.iter().enumerate() {
                lua_header.raw_set(index + 1, lua.create_string(text)?)?;
            }
            value.raw_set("header", lua_header)?;
            value.raw_set("records", records(lua, table, header)?)?;
        }
        None => {
            value.raw_set("header", Value::Nil)?;
            value.raw_set("records", Value::Nil)?;
        }
    }
    Ok(value)
}

fn records(lua: &Lua, table: &ReaderTable, header: &[String]) -> mlua::Result<mlua::Table> {
    let records = lua.create_table()?;
    let keys = unique_keys(header);
    let mut bytes = 0_usize;
    for (index, row) in table.rows.iter().skip(1).enumerate() {
        let record = lua.create_table()?;
        for (column, key) in keys.iter().enumerate() {
            let Some(cell) = row.get(column) else {
                continue;
            };
            if let Some(value) = cell_value(lua, cell)? {
                bytes += key.len() + cell_size(cell) + 16;
                if bytes > 64 * 1024 {
                    return Ok(records);
                }
                record.raw_set(key.as_str(), value)?;
            }
        }
        records.raw_set(index + 1, record)?;
    }
    Ok(records)
}

fn cell_size(cell: &Cell) -> usize {
    match cell {
        Cell::Text(text) => text.len(),
        _ => 16,
    }
}

fn unique_keys(header: &[String]) -> Vec<String> {
    let mut keys: Vec<String> = Vec::with_capacity(header.len());
    for text in header {
        let mut key = text.clone();
        let mut suffix = 2_u32;
        while keys.contains(&key) {
            key = format!("{text}_{suffix}");
            suffix += 1;
        }
        keys.push(key);
    }
    keys
}

fn cell_value(lua: &Lua, cell: &Cell) -> mlua::Result<Option<Value>> {
    Ok(match cell {
        Cell::Empty => None,
        Cell::Text(text) => Some(Value::String(lua.create_string(text)?)),
        Cell::Integer(value) => Some(Value::Integer(*value)),
        Cell::Number(value) => Some(Value::Number(*value)),
        Cell::Bool(value) => Some(Value::Boolean(*value)),
    })
}

fn meta_table(
    lua: &Lua,
    meta: &std::collections::BTreeMap<String, MetaValue>,
) -> mlua::Result<mlua::Table> {
    let table = lua.create_table()?;
    for (key, value) in meta {
        table.raw_set(key.as_str(), meta_value(lua, value)?)?;
    }
    Ok(table)
}

fn meta_value(lua: &Lua, value: &MetaValue) -> mlua::Result<Value> {
    Ok(match value {
        MetaValue::Text(text) => Value::String(lua.create_string(text)?),
        MetaValue::Integer(value) => Value::Integer(*value),
        MetaValue::Number(value) => Value::Number(*value),
        MetaValue::Bool(value) => Value::Boolean(*value),
        MetaValue::List(values) => {
            let list = lua.create_table()?;
            for (index, value) in values.iter().enumerate() {
                list.raw_set(index + 1, meta_value(lua, value)?)?;
            }
            Value::Table(list)
        }
        MetaValue::Map(map) => Value::Table(meta_table(lua, map)?),
    })
}

fn reader_code(error: &ReaderError) -> &'static str {
    match error {
        ReaderError::TooLarge { .. } => "TooLarge",
        ReaderError::Timeout => "Timeout",
        ReaderError::Unsupported { .. } => "Unsupported",
        ReaderError::Corrupt { .. } => "Corrupt",
        ReaderError::Internal { .. } => "Internal",
    }
}

fn reader_kind(error: &ReaderError) -> ReaderKind {
    match error {
        ReaderError::Corrupt { kind, .. } | ReaderError::Internal { kind } => *kind,
        _ => ReaderKind::Unknown,
    }
}

fn kind_name(kind: ReaderKind) -> &'static str {
    match kind {
        ReaderKind::Spreadsheet => "spreadsheet",
        ReaderKind::Pdf => "pdf",
        ReaderKind::Docx => "docx",
        ReaderKind::Image => "image",
        ReaderKind::Text => "text",
        ReaderKind::Json => "json",
        ReaderKind::Archive => "archive",
        ReaderKind::Unknown => "unknown",
    }
}

fn parse_date_call(
    lua: &Lua,
    context: &SandboxContext,
    args: Vec<Value>,
) -> mlua::Result<MultiValue> {
    if !matches!(context.phase.get(), Some(phase) if phase != Phase::Load) {
        let mut values = MultiValue::new();
        values.push_back(Value::Nil);
        let table = lua.create_table()?;
        table.raw_set("code", "NotAvailable")?;
        table.raw_set("message", "doc.parse_date is not available in this phase")?;
        values.push_back(Value::Table(table));
        return Ok(values);
    }
    let text = string_arg(&args, 0, "doc.parse_date")?;
    Ok(one(match parse_date(&text) {
        Some(ms) => Value::Integer(ms),
        None => Value::Nil,
    }))
}
