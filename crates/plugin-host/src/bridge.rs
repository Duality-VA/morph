//! The data bridge: worker-side Ctx and Data tables, and Data updates.
//!
//! Why this file exists: incremental updates and Ctx/Data construction are one contract, and this is where the payload shapes and the raw Lua writes live.
//!
//! `data` is read-only for plugin code (B-14). A change a plugin makes may be
//! overwritten by the next update, and the host never reads plugin edits back.

use mlua::{Lua, RegistryKey, Table, Value};

use crate::projection::EntryRecord;
use crate::session::SessionId;

/// The Location fields shared by Ctx and Data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LocationSnapshot {
    pub(crate) id: SessionId,
    pub(crate) name: String,
    pub(crate) display_path: String,
}

/// Everything needed to build `data` from scratch.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DataSnapshot {
    pub(crate) location: LocationSnapshot,
    pub(crate) entries: Vec<EntryRecord>,
    pub(crate) children: Vec<(SessionId, Vec<EntryRecord>)>,
    pub(crate) selection: Vec<SessionId>,
    pub(crate) loading: bool,
    pub(crate) now: i64,
    /// Each entry's settled fields, so a new Snapshot keeps them (design S12).
    pub(crate) fields: std::collections::BTreeMap<SessionId, crate::scrape::ScrapedFields>,
}

/// One incremental change to `data`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DataUpdate {
    /// Build `data` from scratch.
    Snapshot(Box<DataSnapshot>),
    /// Create or overwrite these entry tables, keeping each table's `fields`.
    Upsert(Vec<EntryRecord>),
    /// Forget these entry tables.
    Drop(Vec<SessionId>),
    /// Append ids to `data.entries`.
    AppendVisible(Vec<SessionId>),
    /// Replace `data.entries` with these ids, in order.
    ResetVisible(Vec<SessionId>),
    /// Replace or remove one expanded folder's children.
    Children {
        dir: SessionId,
        ids: Option<Vec<SessionId>>,
    },
    /// Replace `data.selection`.
    Selection(Vec<SessionId>),
    /// Set `data.loading`.
    Loading(bool),
    /// Set `data.now`.
    Now(i64),
    /// Empty every entry's `fields` table without changing identity.
    ClearFields,
    /// Replace the `fields` table of each listed entry, keeping identity.
    Fields(Vec<(SessionId, crate::scrape::ScrapedFields)>),
    /// Set `data.scrape` from the job's progress.
    Scrape(Option<crate::scrape::ScrapeProgress>),
    /// Release `data` from this Lua state.
    Release,
}

/// The `ctx` table handed to `matches` and, in MOR-21, to `init`.
pub(crate) struct CtxRequest<'a> {
    pub(crate) location: &'a LocationSnapshot,
    pub(crate) sample: &'a [EntryRecord],
}

/// The worker-local tables that hold `data` and every entry table.
#[derive(Debug, Default)]
pub(crate) struct Bridge {
    pub(crate) tables: Option<RegistryKey>,
    pub(crate) data: Option<RegistryKey>,
}

impl Bridge {
    /// Builds a fresh `ctx` table from the request.
    pub(crate) fn build_ctx(lua: &Lua, request: CtxRequest<'_>) -> mlua::Result<Table> {
        let ctx = lua.create_table()?;
        ctx.raw_set("location", location_table(lua, request.location)?)?;

        let sample = lua.create_table()?;
        for record in request.sample {
            sample.raw_push(entry_table(lua, record, None)?)?;
        }
        ctx.raw_set("sample", sample)?;
        ctx.raw_set("platform", std::env::consts::OS)?;
        Ok(ctx)
    }

    /// Applies one update. A memory failure leaves the caller to release Data.
    pub(crate) fn apply(&mut self, lua: Option<&Lua>, update: DataUpdate) -> mlua::Result<()> {
        let Some(lua) = lua else {
            return Ok(());
        };
        match update {
            DataUpdate::Release => {
                self.release(lua);
                Ok(())
            }
            DataUpdate::Snapshot(snapshot) => self.snapshot(lua, *snapshot),
            update => {
                if self.data.is_none() {
                    return Ok(());
                }
                self.patch(lua, update)
            }
        }
    }

    /// Drops `data` and every entry table from this Lua state.
    pub(crate) fn release(&mut self, lua: &Lua) {
        if let Some(key) = self.data.take() {
            let _ = lua.remove_registry_value(key);
        }
        if let Some(key) = self.tables.take() {
            let _ = lua.remove_registry_value(key);
        }
    }

    fn snapshot(&mut self, lua: &Lua, snapshot: DataSnapshot) -> mlua::Result<()> {
        self.release(lua);

        let tables = lua.create_table()?;
        let entries = lua.create_table()?;
        for record in &snapshot.entries {
            let table = entry_table_with_fields(lua, record, snapshot.fields.get(&record.id))?;
            tables.raw_set(record.id.as_str(), table.clone())?;
            entries.raw_push(table)?;
        }

        let children = lua.create_table()?;
        for (dir, records) in &snapshot.children {
            let array = lua.create_table()?;
            for record in records {
                let table: Table = match tables.raw_get::<Value>(record.id.as_str())? {
                    Value::Table(table) => table,
                    _ => {
                        let table =
                            entry_table_with_fields(lua, record, snapshot.fields.get(&record.id))?;
                        tables.raw_set(record.id.as_str(), table.clone())?;
                        table
                    }
                };
                array.raw_push(table)?;
            }
            children.raw_set(dir.as_str(), array)?;
        }

        let selection = lua.create_table()?;
        for id in &snapshot.selection {
            selection.raw_set(id.as_str(), true)?;
        }

        let data = lua.create_table()?;
        data.raw_set("location", location_table(lua, &snapshot.location)?)?;
        data.raw_set("entries", entries)?;
        data.raw_set("children", children)?;
        data.raw_set("selection", selection)?;
        data.raw_set("loading", snapshot.loading)?;
        data.raw_set("now", snapshot.now)?;

        self.tables = Some(lua.create_registry_value(tables)?);
        self.data = Some(lua.create_registry_value(data)?);
        Ok(())
    }

    fn patch(&mut self, lua: &Lua, update: DataUpdate) -> mlua::Result<()> {
        let tables = self.tables(lua)?;
        let data = self.data(lua)?;

        match update {
            DataUpdate::Upsert(records) => {
                for record in &records {
                    let existing: Value = tables.raw_get(record.id.as_str())?;
                    match existing {
                        Value::Table(table) => set_scalars(&table, record)?,
                        _ => {
                            let table = entry_table(lua, record, None)?;
                            tables.raw_set(record.id.as_str(), table)?;
                        }
                    }
                }
            }
            DataUpdate::Drop(ids) => {
                for id in &ids {
                    tables.raw_remove(id.as_str())?;
                }
            }
            DataUpdate::AppendVisible(ids) => {
                let entries: Table = data.raw_get("entries")?;
                for id in &ids {
                    if let Value::Table(table) = tables.raw_get::<Value>(id.as_str())? {
                        entries.raw_push(table)?;
                    }
                }
            }
            DataUpdate::ResetVisible(ids) => {
                let entries = lua.create_table()?;
                for id in &ids {
                    if let Value::Table(table) = tables.raw_get::<Value>(id.as_str())? {
                        entries.raw_push(table)?;
                    }
                }
                data.raw_set("entries", entries)?;
            }
            DataUpdate::Children { dir, ids } => match ids {
                Some(ids) => {
                    let array = lua.create_table()?;
                    for id in &ids {
                        if let Value::Table(table) = tables.raw_get::<Value>(id.as_str())? {
                            array.raw_push(table)?;
                        }
                    }
                    let children: Table = data.raw_get("children")?;
                    children.raw_set(dir.as_str(), array)?;
                }
                None => {
                    let children: Table = data.raw_get("children")?;
                    children.raw_remove(dir.as_str())?;
                }
            },
            DataUpdate::Selection(ids) => {
                let selection = lua.create_table()?;
                for id in &ids {
                    selection.raw_set(id.as_str(), true)?;
                }
                data.raw_set("selection", selection)?;
            }
            DataUpdate::Loading(loading) => data.raw_set("loading", loading)?,
            DataUpdate::Fields(entries) => {
                for (id, fields) in &entries {
                    if let Value::Table(table) = tables.raw_get::<Value>(id.as_str())? {
                        write_fields(lua, &table, fields)?;
                    }
                }
            }
            DataUpdate::ClearFields => {
                let entries: Table = data.raw_get("entries")?;
                clear_fields(&entries)?;
                let children: Table = data.raw_get("children")?;
                for pair in children.pairs::<Value, Value>() {
                    let (_, list) = pair?;
                    if let Value::Table(list) = list {
                        clear_fields(&list)?;
                    }
                }
            }
            DataUpdate::Scrape(progress) => match progress {
                Some(progress) => {
                    let scrape = lua.create_table()?;
                    scrape.raw_set("done", progress.done)?;
                    scrape.raw_set("total", progress.total)?;
                    match progress.stopped {
                        Some(crate::scrape::ScrapeStop::Failures) => {
                            scrape.raw_set("stopped", "failures")?
                        }
                        Some(crate::scrape::ScrapeStop::Limit) => {
                            scrape.raw_set("stopped", "limit")?
                        }
                        None => {}
                    }
                    data.raw_set("scrape", scrape)?;
                }
                None => data.raw_set("scrape", Value::Nil)?,
            },
            DataUpdate::Now(now) => data.raw_set("now", now)?,
            DataUpdate::Snapshot(_) | DataUpdate::Release => unreachable!("handled by apply"),
        }
        Ok(())
    }

    fn tables(&mut self, lua: &Lua) -> mlua::Result<Table> {
        match &self.tables {
            Some(key) => lua.registry_value(key),
            None => {
                let tables = lua.create_table()?;
                self.tables = Some(lua.create_registry_value(tables.clone())?);
                Ok(tables)
            }
        }
    }

    fn data(&mut self, lua: &Lua) -> mlua::Result<Table> {
        match &self.data {
            Some(key) => lua.registry_value(key),
            None => {
                let data = lua.create_table()?;
                self.data = Some(lua.create_registry_value(data.clone())?);
                Ok(data)
            }
        }
    }
}

pub(crate) fn write_fields(
    lua: &Lua,
    table: &Table,
    fields: &crate::scrape::ScrapedFields,
) -> mlua::Result<()> {
    let Value::Table(existing) = table.raw_get::<Value>("fields")? else {
        return Ok(());
    };
    for pair in existing.clone().pairs::<Value, Value>() {
        let (key, _) = pair?;
        existing.raw_remove(key)?;
    }
    for (name, value) in fields {
        existing.raw_set(name.as_str(), field_value_to_lua(lua, value)?)?;
    }
    Ok(())
}

fn field_value_to_lua(lua: &Lua, value: &crate::scrape::ScrapedValue) -> mlua::Result<Value> {
    Ok(match value {
        crate::scrape::ScrapedValue::Text(text) => Value::String(lua.create_string(text)?),
        crate::scrape::ScrapedValue::Integer(value) | crate::scrape::ScrapedValue::Time(value) => {
            Value::Integer(*value)
        }
        crate::scrape::ScrapedValue::Number(value) => Value::Number(*value),
        crate::scrape::ScrapedValue::Bool(value) => Value::Boolean(*value),
        crate::scrape::ScrapedValue::List(items) => {
            let table = lua.create_table()?;
            for (index, item) in items.iter().enumerate() {
                table.raw_set(index + 1, lua.create_string(item)?)?;
            }
            Value::Table(table)
        }
        crate::scrape::ScrapedValue::File(id) => Value::String(lua.create_string(id.as_str())?),
    })
}

fn clear_fields(entries: &Table) -> mlua::Result<()> {
    for pair in entries.pairs::<Value, Value>() {
        let (_, entry) = pair?;
        if let Value::Table(entry) = entry
            && let Ok(Value::Table(fields)) = entry.raw_get::<Value>("fields")
        {
            for key in fields.clone().pairs::<Value, Value>() {
                let (key, _) = key?;
                fields.raw_remove(key)?;
            }
        }
    }
    Ok(())
}

fn location_table(lua: &Lua, location: &LocationSnapshot) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    table.raw_set("id", location.id.as_str())?;
    table.raw_set("name", location.name.as_str())?;
    table.raw_set("display_path", location.display_path.as_str())?;
    Ok(table)
}

pub(crate) fn entry_table(
    lua: &Lua,
    record: &EntryRecord,
    fields: Option<Table>,
) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    set_scalars(&table, record)?;
    let fields = match fields {
        Some(fields) => fields,
        None => lua.create_table()?,
    };
    table.raw_set("fields", fields)?;
    Ok(table)
}

fn entry_table_with_fields(
    lua: &Lua,
    record: &EntryRecord,
    fields: Option<&crate::scrape::ScrapedFields>,
) -> mlua::Result<Table> {
    let fields_table = lua.create_table()?;
    if let Some(fields) = fields {
        for (name, value) in fields {
            fields_table.raw_set(name.as_str(), field_value_to_lua(lua, value)?)?;
        }
    }
    entry_table(lua, record, Some(fields_table))
}

fn set_scalars(table: &Table, record: &EntryRecord) -> mlua::Result<()> {
    table.raw_set("id", record.id.as_str())?;
    table.raw_set("name", record.name.as_str())?;
    table.raw_set("kind", record.kind)?;
    table.raw_set("ext", record.ext.as_str())?;
    table.raw_set("size", record.size)?;
    table.raw_set("modified", record.modified)?;
    table.raw_set("created", record.created)?;
    table.raw_set("accessed", record.accessed)?;
    table.raw_set("hidden", record.hidden)?;
    table.raw_set("readonly", record.readonly)?;
    table.raw_set("link_target", record.link_target.as_deref())?;
    table.raw_set("mode", record.mode.as_deref())?;
    table.raw_set("mode_octal", record.mode_octal.as_deref())?;
    table.raw_set("owner", record.owner.as_deref())?;
    table.raw_set("group", record.group.as_deref())?;
    table.raw_set("system", record.system)?;
    table.raw_set("archive", record.archive)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use engine_core::{Entry, EntryId, EntryKind, ProviderId, VfsPath};

    use super::*;
    use crate::projection::project;

    fn record(id: &str, name: &str) -> EntryRecord {
        let entry = Entry {
            id: EntryId::new(name),
            path: VfsPath::new(
                ProviderId::new("test"),
                std::env::temp_dir().join("morph-bridge").join(name),
            )
            .expect("absolute"),
            display_name: name.to_owned(),
            kind: EntryKind::File,
            size: Some(1),
            modified_at: None,
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
            details: Default::default(),
        };
        project(&SessionId::new(id), &entry)
    }

    fn location() -> LocationSnapshot {
        LocationSnapshot {
            id: SessionId::new("e1"),
            name: "d".to_owned(),
            display_path: "/d".to_owned(),
        }
    }

    #[test]
    fn a_snapshot_builds_entries_children_and_scalars() {
        let lua = Lua::new();
        let mut bridge = Bridge::default();
        bridge
            .apply(
                Some(&lua),
                DataUpdate::Snapshot(Box::new(DataSnapshot {
                    location: location(),
                    entries: vec![record("e2", "a"), record("e3", "b")],
                    children: vec![(SessionId::new("e2"), vec![record("e4", "child")])],
                    selection: vec![SessionId::new("e2")],
                    loading: true,
                    now: 123,
                    fields: std::collections::BTreeMap::new(),
                })),
            )
            .expect("snapshot");

        let data = lua
            .registry_value::<Table>(bridge.data.as_ref().expect("data"))
            .expect("data table");
        assert_eq!(data.raw_get::<i64>("now").expect("now"), 123);
        assert!(data.raw_get::<bool>("loading").expect("loading"));
        let entries: Table = data.raw_get("entries").expect("entries");
        assert_eq!(entries.raw_len(), 2);
        let selection: Table = data.raw_get("selection").expect("selection");
        assert!(selection.raw_get::<bool>("e2").expect("selected"));
    }

    #[test]
    fn an_upsert_keeps_the_fields_table_and_the_lua_identity() {
        let lua = Lua::new();
        let mut bridge = Bridge::default();
        let first = record("e2", "a");
        bridge
            .apply(
                Some(&lua),
                DataUpdate::Snapshot(Box::new(DataSnapshot {
                    location: location(),
                    entries: vec![first.clone()],
                    children: Vec::new(),
                    selection: Vec::new(),
                    loading: false,
                    now: 1,
                    fields: std::collections::BTreeMap::new(),
                })),
            )
            .expect("snapshot");

        let tables = lua
            .registry_value::<Table>(bridge.tables.as_ref().expect("tables"))
            .expect("tables");
        let before: Table = tables.raw_get("e2").expect("entry");
        let fields: Table = before.raw_get("fields").expect("fields");
        fields.raw_set("title", "kept").expect("set field");
        let pointer = before.to_pointer();

        let mut changed = first;
        changed.name = "renamed".to_owned();
        bridge
            .apply(Some(&lua), DataUpdate::Upsert(vec![changed]))
            .expect("upsert");

        let after: Table = tables.raw_get("e2").expect("entry");
        assert_eq!(after.to_pointer(), pointer);
        assert_eq!(after.raw_get::<String>("name").expect("name"), "renamed");
        let fields: Table = after.raw_get("fields").expect("fields");
        assert_eq!(fields.raw_get::<String>("title").expect("title"), "kept");
    }

    #[test]
    fn release_drops_data_and_tables() {
        let lua = Lua::new();
        let mut bridge = Bridge::default();
        bridge
            .apply(
                Some(&lua),
                DataUpdate::Snapshot(Box::new(DataSnapshot {
                    location: location(),
                    entries: vec![record("e2", "a")],
                    children: Vec::new(),
                    selection: Vec::new(),
                    loading: false,
                    now: 1,
                    fields: std::collections::BTreeMap::new(),
                })),
            )
            .expect("snapshot");
        bridge
            .apply(Some(&lua), DataUpdate::Release)
            .expect("release");
        assert!(bridge.data.is_none());
        assert!(bridge.tables.is_none());
    }

    #[test]
    fn ctx_has_location_sample_and_platform() {
        let lua = Lua::new();
        let sample = vec![record("e2", "a"), record("e3", "b")];
        let ctx = Bridge::build_ctx(
            &lua,
            CtxRequest {
                location: &location(),
                sample: &sample,
            },
        )
        .expect("ctx");
        let location: Table = ctx.raw_get("location").expect("location");
        assert_eq!(location.raw_get::<String>("id").expect("id"), "e1");
        let sample: Table = ctx.raw_get("sample").expect("sample");
        assert_eq!(sample.raw_len(), 2);
        assert_eq!(
            ctx.raw_get::<String>("platform").expect("platform"),
            std::env::consts::OS
        );
    }
}
