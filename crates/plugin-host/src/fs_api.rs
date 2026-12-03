//! The Lua `fs` namespace: id-scoped listing, stat, and bounded reads.
//!
//! Why this file exists: filesystem access is the widest hole a plugin can reach through, so every check before the Vfs call belongs in one place.

use std::collections::VecDeque;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use engine_core::{Entry, EntryKind, ListOptions, ReadOptions, VfsPath};
use mlua::{Lua, MultiValue, Value, Variadic};

use crate::api_args::{
    argument_error, display_id, engine_code, error_result, ids, integer_option, one, string_arg,
    string_option, table_arg, timeout,
};
use crate::bridge::entry_table;
use crate::budget::Phase;
use crate::projection::project;
use crate::runtime::FsAccess;
use crate::sandbox::SandboxContext;
use crate::session::SessionId;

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

    let find_context = context.clone();
    fs.set(
        "find",
        lua.create_function(move |lua, args: Variadic<Value>| {
            find(lua, &find_context, args.into_iter().collect())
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
    let requested_hidden = hidden_option(&options, "fs.list")?;
    if requested_hidden == Some(true) && !hidden_granted(context) {
        return error_result(lua, "NotGranted", NOT_GRANTED.to_owned());
    }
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
        if hidden_refused(context, &ids, &record) {
            return error_result(lua, "NotGranted", NOT_GRANTED.to_owned());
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
        (
            record,
            session,
            engine_cursor,
            requested_hidden.unwrap_or_else(|| ids.show_hidden()),
        )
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
        let session_id = ids.entry_id(&entry, depth);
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

/// `fs.find`: a bounded, breadth-first name search below one folder.
fn find(lua: &Lua, context: &SandboxContext, args: Vec<Value>) -> mlua::Result<MultiValue> {
    if !phase_allows(context) {
        let id = display_id(&args);
        return error_result(lua, "NotAvailable", format!("fs.find({id}): NotAvailable"));
    }
    let id = string_arg(&args, 0, "fs.find")?;
    let pattern = string_arg(&args, 1, "fs.find")?;
    if pattern.is_empty() || pattern.len() > crate::limits::FS_FIND_PATTERN_BYTES {
        return Err(argument_error(format!(
            "fs.find: argument `pattern` must be 1 to {} bytes, got {}",
            crate::limits::FS_FIND_PATTERN_BYTES,
            pattern.len()
        )));
    }
    let options = table_arg(&args, 2, "fs.find")?;
    let requested_hidden = hidden_option(&options, "fs.find")?;
    if requested_hidden == Some(true) && !hidden_granted(context) {
        return error_result(lua, "NotGranted", NOT_GRANTED.to_owned());
    }
    let max_depth = integer_option(&options, "max_depth", "fs.find")?.unwrap_or(1);
    if !(1..=crate::limits::FS_FIND_MAX_DEPTH).contains(&max_depth) {
        return Err(argument_error(format!(
            "fs.find: argument `max_depth` must be 1 to {}, got {max_depth}",
            crate::limits::FS_FIND_MAX_DEPTH
        )));
    }
    let limit = integer_option(&options, "limit", "fs.find")?
        .unwrap_or(crate::limits::FS_FIND_DEFAULT_LIMIT);
    if !(1..=crate::limits::FS_FIND_MAX_LIMIT).contains(&limit) {
        return Err(argument_error(format!(
            "fs.find: argument `limit` must be 1 to {}, got {limit}",
            crate::limits::FS_FIND_MAX_LIMIT
        )));
    }

    let Some(access) = context.fs.as_ref() else {
        return error_result(lua, "Unsupported", format!("fs.find({id}): Unsupported"));
    };

    let (root, session, show_hidden) = {
        let ids = ids(context);
        let Some(record) = ids.lookup(&SessionId::new(id.clone())).cloned() else {
            return error_result(lua, "OutOfScope", format!("fs.find({id}): OutOfScope"));
        };
        if record.is_symlink() {
            return error_result(lua, "OutOfScope", format!("fs.find({id}): OutOfScope"));
        }
        if !record.is_directory() {
            return error_result(lua, "NotDirectory", format!("fs.find({id}): NotDirectory"));
        }
        if hidden_refused(context, &ids, &record) {
            return error_result(lua, "NotGranted", NOT_GRANTED.to_owned());
        }
        (
            record,
            ids.session(),
            requested_hidden.unwrap_or_else(|| ids.show_hidden()),
        )
    };

    // A match keeps the components below the searched folder for the natural
    // order, the engine entry, and its depth below the folder.
    let mut queue: VecDeque<(VfsPath, i64)> = VecDeque::new();
    queue.push_back((root.path.clone(), 0));
    let mut visited = 0_usize;
    let mut partial = false;
    let mut matches: Vec<(Vec<String>, Entry, i64)> = Vec::new();

    'walk: while let Some((folder, depth)) = queue.pop_front() {
        if visited >= crate::limits::FS_FIND_MAX_FOLDERS {
            partial = true;
            break;
        }
        visited += 1;
        let mut cursor = None;
        loop {
            let options = ListOptions {
                include_hidden: show_hidden,
                follow_symlinks: false,
                cursor,
                limit: Some(crate::limits::FS_LIST_MAX_LIMIT as u32),
            };
            let vfs = Arc::clone(&access.vfs);
            let page_path = folder.clone();
            let result = wait(access, context, async move {
                vfs.list(&page_path, options).await
            });
            let page = match result {
                Ok(Ok(page)) => page,
                Ok(Err(error)) => {
                    let code = engine_code(&error);
                    return error_result(lua, code, format!("fs.find({id}): {code}"));
                }
                Err(()) => {
                    // The call's or the phase's budget ended: return what the
                    // walk found so far instead of failing the whole call.
                    partial = true;
                    break 'walk;
                }
            };
            for entry in page.entries {
                if name_matches(&pattern, &entry.display_name) {
                    matches.push((
                        relative_components(&entry.path, &root.path),
                        entry.clone(),
                        depth + 1,
                    ));
                }
                if entry.kind == EntryKind::Directory && depth + 1 < max_depth {
                    queue.push_back((entry.path.clone(), depth + 1));
                }
            }
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
    }

    matches.sort_by(|(a, _, _), (b, _, _)| compare_paths(a, b));
    if matches.len() as i64 > limit {
        matches.truncate(limit as usize);
        partial = true;
    }

    let mut ids = ids(context);
    if ids.session() != session {
        return error_result(lua, "OutOfScope", format!("fs.find({id}): OutOfScope"));
    }
    let entries = lua.create_table()?;
    for (_, entry, depth) in matches {
        let session_id = ids.entry_id(&entry, root.depth.saturating_add(depth as u8));
        let projected = project(&session_id, &entry);
        entries.raw_push(entry_table(lua, &projected, None)?)?;
    }
    let result = lua.create_table()?;
    result.raw_set("entries", entries)?;
    result.raw_set("partial", partial)?;
    Ok(one(Value::Table(result)))
}

fn relative_components(path: &VfsPath, root: &VfsPath) -> Vec<String> {
    match path.as_path().strip_prefix(root.as_path()) {
        Ok(relative) => relative
            .components()
            .filter_map(|component| match component {
                std::path::Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect(),
        Err(_) => vec![path.display()],
    }
}

/// Compares two relative paths component by component in natural order.
fn compare_paths(a: &[String], b: &[String]) -> std::cmp::Ordering {
    for (left, right) in a.iter().zip(b.iter()) {
        let order = view_model::natural::cmp(left, right);
        if order != std::cmp::Ordering::Equal {
            return order;
        }
    }
    a.len().cmp(&b.len())
}

/// Whether `name` matches `pattern` (Requirement 32.2).
///
/// Case-insensitive. With `*` or `?` the pattern must match the whole name;
/// without either, it is a plain word that matches anywhere. No other character
/// is special.
pub fn name_matches(pattern: &str, name: &str) -> bool {
    let pattern = pattern.to_lowercase();
    let name = name.to_lowercase();
    if pattern.contains(['*', '?']) {
        glob(&pattern, &name)
    } else {
        name.contains(&pattern)
    }
}

/// A `*`/`?` glob over characters, where `?` is exactly one.
fn glob(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    let (mut p, mut n) = (0_usize, 0_usize);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name[n]) {
            p += 1;
            n += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if let Some((star_p, star_n)) = star {
            p = star_p + 1;
            n = star_n + 1;
            star = Some((star_p, star_n + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|character| *character == '*')
}

fn stat(lua: &Lua, context: &SandboxContext, args: Vec<Value>) -> mlua::Result<MultiValue> {
    if !phase_allows(context) {
        let id = display_id(&args);
        return error_result(lua, "NotAvailable", format!("fs.stat({id}): NotAvailable"));
    }
    let id = string_arg(&args, 0, "fs.stat")?;
    let requested_hidden = match args.get(1) {
        None | Some(Value::Nil) => None,
        Some(Value::Table(options)) => hidden_option(&Some(options.clone()), "fs.stat")?,
        Some(_) => {
            return Err(argument_error(
                "fs.stat: argument 2 must be a table".to_owned(),
            ));
        }
    };
    if requested_hidden == Some(true) && !hidden_granted(context) {
        return error_result(lua, "NotGranted", NOT_GRANTED.to_owned());
    }
    let Some(access) = context.fs.as_ref() else {
        return error_result(lua, "Unsupported", format!("fs.stat({id}): Unsupported"));
    };

    let (path, session, depth) = {
        let ids = ids(context);
        let Some(record) = ids.lookup(&SessionId::new(id.clone())).cloned() else {
            return error_result(lua, "OutOfScope", format!("fs.stat({id}): OutOfScope"));
        };
        if hidden_refused(context, &ids, &record) {
            return error_result(lua, "NotGranted", NOT_GRANTED.to_owned());
        }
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
    let session_id = ids.entry_id(&entry, depth);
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
        if hidden_refused(context, &ids, &record) {
            return error_result(lua, "NotGranted", NOT_GRANTED.to_owned());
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

/// The refusal text for a hidden entry without the Permission.
const NOT_GRANTED: &str =
    "hidden entries need the \"hidden_entries\" permission, which is not granted";

fn hidden_granted(context: &SandboxContext) -> bool {
    context
        .permissions
        .borrow()
        .contains(&crate::permissions::Permission::HiddenEntries)
}

/// Reads `include_hidden`; a non-boolean value is an argument error.
fn hidden_option(options: &Option<mlua::Table>, function: &str) -> mlua::Result<Option<bool>> {
    let Some(options) = options else {
        return Ok(None);
    };
    match options.get::<Value>("include_hidden") {
        Ok(Value::Nil) => Ok(None),
        Ok(Value::Boolean(value)) => Ok(Some(value)),
        Ok(_) => Err(argument_error(format!(
            "{function}: argument `include_hidden` must be a boolean"
        ))),
        Err(error) => Err(error),
    }
}

/// Whether one id names a hidden entry the caller may not touch right now.
pub(crate) fn hidden_refused(
    context: &SandboxContext,
    ids: &crate::session::IdTable,
    record: &crate::session::IdRecord,
) -> bool {
    record.hidden && !hidden_granted(context) && !ids.show_hidden()
}

fn phase_allows(context: &SandboxContext) -> bool {
    // `init` may inspect the open folder itself: it receives no entry, so
    // reading the root's `.git` or README is the only way a project view can
    // show the current repository's state. `render` stays pure.
    matches!(
        context.phase.get(),
        Some(Phase::Init | Phase::Update | Phase::ScrapeRun)
    )
}

pub(crate) fn wait<T: Send + 'static>(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_word_matches_anywhere_case_insensitively() {
        assert!(name_matches("poster", "Poster.PNG"));
        assert!(name_matches("OST", "poster.png"));
        assert!(!name_matches("poster", "cover.png"));
        assert!(name_matches("a.txt", "A.TXT"));
    }

    #[test]
    fn stars_and_questions_match_the_whole_name() {
        assert!(name_matches("poster.*", "poster.png"));
        assert!(name_matches("*.png", "poster.png"));
        assert!(name_matches("*", "anything"));
        assert!(name_matches("p?ster.png", "poster.png"));
        assert!(!name_matches("p?ster.png", "poster.jpeg"));
        assert!(name_matches("info.json", "info.json"));
        assert!(name_matches("a*b*c", "axxbyyc"));
        assert!(!name_matches("a*b*c", "axxbyy"));
    }

    #[test]
    fn brackets_braces_and_backslashes_are_literal() {
        assert!(name_matches("[draft].txt", "x [draft].txt"));
        assert!(name_matches("{a,b}", "the {a,b} file"));
        assert!(name_matches(r"back\slash", r"a\back\slash"));
        assert!(!name_matches("[draft]", "draft"));
    }

    #[test]
    fn unicode_case_folding_is_the_lowercase_form() {
        assert!(name_matches("über", "ÜBER.txt"));
        assert!(name_matches("ÜBER", "über.txt"));
    }

    #[test]
    fn a_pattern_with_hyphens_and_dots_is_a_word() {
        assert!(name_matches("my-file.txt", "a/my-file.txt"));
        assert!(name_matches("my-file.txt", "my-file.txt"));
    }
}
