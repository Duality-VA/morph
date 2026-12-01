//! Reading a Lua value through a trait, so conversion runs with or without Lua.
//!
//! Two adapters exist: [`MluaSource`] over a real `mlua::Value`, which uses raw
//! table access only, and `OwnedSource`, an owned tree the property tests and
//! the test printer build without a Lua state.

use std::borrow::Cow;
#[cfg(any(test, feature = "test-hooks"))]
use std::cell::RefCell;
#[cfg(any(test, feature = "test-hooks"))]
use std::rc::Rc;

use mlua::{Table, Value};

/// The shape of one value, without its contents.
pub(crate) enum Shape<'a, T> {
    /// `nil` or an absent key.
    Nil,
    /// A boolean.
    Bool(bool),
    /// A Lua integer.
    Integer(i64),
    /// A Lua float.
    Number(f64),
    /// A Lua string, as raw bytes.
    Str(Cow<'a, [u8]>),
    /// A table.
    Table(T),
    /// A function, userdata, thread, ...; the Lua type name.
    Other(&'static str),
}

/// One table key as iteration reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum KeyShape {
    /// An integer key.
    Integer(i64),
    /// A string key, as raw bytes.
    Str(Vec<u8>),
    /// Any other key; the Lua type name.
    #[cfg_attr(not(test), allow(dead_code))]
    Other(&'static str),
}

/// A Lua memory error while reading a value.
#[derive(Clone, Debug)]
pub(crate) struct ReadError(pub(crate) String);

/// One table of a Definition or a scraper result.
pub(crate) trait Source: Clone {
    /// The value's shape.
    fn shape(&self) -> Shape<'_, Self>;
    /// Raw `table[key]`; `Nil` when the value is not a table or the key is absent.
    fn get(&self, key: &str) -> Result<Self, ReadError>;
    /// Raw `table[index]`; `Nil` when the value is not a table or the key is absent.
    fn index(&self, index: i64) -> Result<Self, ReadError>;
    /// Raw iteration, keys only.
    fn keys(&self) -> Result<Vec<KeyShape>, ReadError>;
    /// The identity the same-render Host_Action rule checks (Requirements
    /// 37.2, 49.2), when the source has one.
    fn identity(&self) -> Option<usize> {
        None
    }
}

/// A [`Source`] over a real `mlua::Value`.
#[derive(Clone)]
pub(crate) struct MluaSource {
    value: Value,
}

impl MluaSource {
    /// Wraps one Lua value.
    pub(crate) fn new(value: Value) -> Self {
        Self { value }
    }

    fn table(&self) -> Option<Table> {
        match &self.value {
            Value::Table(table) => Some(table.clone()),
            _ => None,
        }
    }
}

impl Source for MluaSource {
    fn shape(&self) -> Shape<'_, Self> {
        match &self.value {
            Value::Nil => Shape::Nil,
            Value::Boolean(value) => Shape::Bool(*value),
            Value::Integer(value) => Shape::Integer(*value),
            Value::Number(value) => Shape::Number(*value),
            Value::String(text) => Shape::Str(Cow::Owned(text.as_bytes().to_vec())),
            Value::Table(_) => Shape::Table(self.clone()),
            other => Shape::Other(other.type_name()),
        }
    }

    fn get(&self, key: &str) -> Result<Self, ReadError> {
        let Some(table) = self.table() else {
            return Ok(Self::new(Value::Nil));
        };
        table
            .raw_get::<Value>(key)
            .map(Self::new)
            .map_err(|error| ReadError(error.to_string()))
    }

    fn index(&self, index: i64) -> Result<Self, ReadError> {
        let Some(table) = self.table() else {
            return Ok(Self::new(Value::Nil));
        };
        table
            .raw_get::<Value>(index)
            .map(Self::new)
            .map_err(|error| ReadError(error.to_string()))
    }

    fn identity(&self) -> Option<usize> {
        self.table().map(|table| table.to_pointer() as usize)
    }

    fn keys(&self) -> Result<Vec<KeyShape>, ReadError> {
        let Some(table) = self.table() else {
            return Ok(Vec::new());
        };
        let mut keys = Vec::new();
        for pair in table.pairs::<Value, Value>() {
            let (key, _) = pair.map_err(|error| ReadError(error.to_string()))?;
            keys.push(match key {
                Value::Integer(value) => KeyShape::Integer(value),
                Value::String(text) => KeyShape::Str(text.as_bytes().to_vec()),
                other => KeyShape::Other(other.type_name()),
            });
        }
        Ok(keys)
    }
}

/// The value stored in one `OwnedSource` node.
#[cfg(any(test, feature = "test-hooks"))]
#[derive(Clone, Debug)]
#[cfg(any(test, feature = "test-hooks"))]
pub(crate) enum OwnedValue {
    /// `nil`.
    Nil,
    /// A boolean.
    Bool(bool),
    /// An integer.
    Integer(i64),
    /// A float.
    Number(f64),
    /// A string, as raw bytes.
    String(Vec<u8>),
    /// A table; the entries live beside the value.
    Table,
    /// A function, userdata, thread, ...; the Lua type name.
    Other(&'static str),
}

/// One owned node. Table entries are mutable so cycles are expressible.
#[cfg(any(test, feature = "test-hooks"))]
pub(crate) struct OwnedNode {
    value: OwnedValue,
    entries: RefCell<Vec<(KeyShape, OwnedSource)>>,
}

/// A [`Source`] over an owned tree.
///
/// Test support: the property tests build definitions with it, and `cargo doc`
/// does not see it because it is only compiled for tests.
#[cfg(any(test, feature = "test-hooks"))]
#[derive(Clone)]
#[cfg(any(test, feature = "test-hooks"))]
pub struct OwnedSource(Rc<OwnedNode>);

#[cfg(any(test, feature = "test-hooks"))]
impl std::fmt::Debug for OwnedSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0.value {
            OwnedValue::Nil => formatter.write_str("nil"),
            OwnedValue::Bool(value) => write!(formatter, "bool({value})"),
            OwnedValue::Integer(value) => write!(formatter, "int({value})"),
            OwnedValue::Number(value) => write!(formatter, "number({value})"),
            OwnedValue::String(bytes) => write!(formatter, "string({bytes:?})"),
            OwnedValue::Table => write!(
                formatter,
                "table({} entries)",
                self.0.entries.borrow().len()
            ),
            OwnedValue::Other(name) => write!(formatter, "other({name})"),
        }
    }
}

#[cfg(any(test, feature = "test-hooks"))]
impl OwnedSource {
    fn alloc(value: OwnedValue) -> Self {
        Self(Rc::new(OwnedNode {
            value,
            entries: RefCell::new(Vec::new()),
        }))
    }

    /// `nil`.
    pub(crate) fn nil() -> Self {
        Self::alloc(OwnedValue::Nil)
    }

    /// A boolean.
    pub(crate) fn boolean(value: bool) -> Self {
        Self::alloc(OwnedValue::Bool(value))
    }

    /// An integer.
    pub(crate) fn integer(value: i64) -> Self {
        Self::alloc(OwnedValue::Integer(value))
    }

    /// A float.
    pub(crate) fn number(value: f64) -> Self {
        Self::alloc(OwnedValue::Number(value))
    }

    /// A string from raw bytes.
    pub(crate) fn bytes(value: impl Into<Vec<u8>>) -> Self {
        Self::alloc(OwnedValue::String(value.into()))
    }

    /// A string from `text`.
    pub(crate) fn string(text: &str) -> Self {
        Self::bytes(text.as_bytes().to_vec())
    }

    /// A function, userdata or thread marker.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn other(type_name: &'static str) -> Self {
        Self::alloc(OwnedValue::Other(type_name))
    }

    /// An empty table.
    pub(crate) fn table() -> Self {
        Self::alloc(OwnedValue::Table)
    }

    /// Sets `key` to `value`, returning the table.
    pub(crate) fn with(self, key: &str, value: OwnedSource) -> Self {
        self.0
            .entries
            .borrow_mut()
            .push((KeyShape::Str(key.as_bytes().to_vec()), value));
        self
    }

    /// Sets sequence position `index` to `value`, returning the table.
    pub(crate) fn with_index(self, index: i64, value: OwnedSource) -> Self {
        self.0
            .entries
            .borrow_mut()
            .push((KeyShape::Integer(index), value));
        self
    }

    /// Sets sequence position `index` on an existing table.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn set_index(&self, index: i64, value: OwnedSource) {
        self.0
            .entries
            .borrow_mut()
            .push((KeyShape::Integer(index), value));
    }

    /// Sets a key whose shape the caller chooses.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn set_key(&self, key: KeyShape, value: OwnedSource) {
        self.0.entries.borrow_mut().push((key, value));
    }
}

#[cfg(any(test, feature = "test-hooks"))]
impl Source for OwnedSource {
    fn identity(&self) -> Option<usize> {
        Some(Rc::as_ptr(&self.0) as usize)
    }

    fn shape(&self) -> Shape<'_, Self> {
        match &self.0.value {
            OwnedValue::Nil => Shape::Nil,
            OwnedValue::Bool(value) => Shape::Bool(*value),
            OwnedValue::Integer(value) => Shape::Integer(*value),
            OwnedValue::Number(value) => Shape::Number(*value),
            OwnedValue::String(bytes) => Shape::Str(Cow::Borrowed(bytes)),
            OwnedValue::Table => Shape::Table(self.clone()),
            OwnedValue::Other(name) => Shape::Other(name),
        }
    }

    fn get(&self, key: &str) -> Result<Self, ReadError> {
        if !matches!(self.0.value, OwnedValue::Table) {
            return Ok(Self::nil());
        }
        let wanted = key.as_bytes();
        Ok(self
            .0
            .entries
            .borrow()
            .iter()
            .find_map(|(candidate, value)| match candidate {
                KeyShape::Str(bytes) if bytes.as_slice() == wanted => Some(value.clone()),
                _ => None,
            })
            .unwrap_or_else(Self::nil))
    }

    fn index(&self, index: i64) -> Result<Self, ReadError> {
        if !matches!(self.0.value, OwnedValue::Table) {
            return Ok(Self::nil());
        }
        Ok(self
            .0
            .entries
            .borrow()
            .iter()
            .find_map(|(candidate, value)| match candidate {
                KeyShape::Integer(position) if *position == index => Some(value.clone()),
                _ => None,
            })
            .unwrap_or_else(Self::nil))
    }

    fn keys(&self) -> Result<Vec<KeyShape>, ReadError> {
        if !matches!(self.0.value, OwnedValue::Table) {
            return Ok(Vec::new());
        }
        Ok(self
            .0
            .entries
            .borrow()
            .iter()
            .map(|(key, _)| key.clone())
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn owned_tables_read_and_iterate_raw_entries() {
        let table = OwnedSource::table()
            .with("type", OwnedSource::string("text"))
            .with_index(1, OwnedSource::string("one"))
            .with_index(2, OwnedSource::string("two"));

        assert!(matches!(table.shape(), Shape::Table(_)));
        assert!(matches!(
            table.get("type").expect("get").shape(),
            Shape::Str(_)
        ));
        assert!(matches!(
            table.index(2).expect("index").shape(),
            Shape::Str(_)
        ));
        assert!(matches!(table.index(3).expect("index").shape(), Shape::Nil));
        let keys = table.keys().expect("keys");
        assert_eq!(keys.len(), 3);
        assert!(matches!(
            table.get("missing").expect("get").shape(),
            Shape::Nil
        ));
    }

    #[test]
    fn a_cycle_is_readable_without_looping() {
        let table = OwnedSource::table().with("type", OwnedSource::string("column"));
        table.set_index(1, table.clone());

        let child = table.index(1).expect("child");
        assert!(matches!(child.shape(), Shape::Table(_)));
        assert_eq!(
            child.index(1).expect("again").keys().expect("keys").len(),
            2
        );
    }

    #[test]
    fn a_lua_metatable_is_never_read() {
        let lua = mlua::Lua::new();
        let table = lua.create_table().expect("table");
        let calls = Rc::new(Cell::new(0));
        let hook = Rc::clone(&calls);
        let index = lua
            .create_function(move |_, _: Value| -> mlua::Result<Value> {
                hook.set(hook.get() + 1);
                Ok(Value::Nil)
            })
            .expect("function");
        let pairs_hook = Rc::clone(&calls);
        let pairs = lua
            .create_function(move |_, _: Value| -> mlua::Result<Value> {
                pairs_hook.set(pairs_hook.get() + 1);
                Ok(Value::Nil)
            })
            .expect("function");
        let metatable = lua.create_table().expect("metatable");
        metatable.set("__index", index).expect("set index");
        metatable.set("__pairs", pairs).expect("set pairs");
        table.set_metatable(Some(metatable)).expect("metatable");

        let source = MluaSource::new(Value::Table(table));
        assert!(matches!(
            source.get("anything").expect("raw get").shape(),
            Shape::Nil
        ));
        assert!(source.keys().expect("raw pairs").is_empty());
        assert_eq!(calls.get(), 0, "no metamethod may run");
    }
}
