//! Action_Table conversion, Action_Size and the inverse conversion for `update`.

use std::collections::BTreeMap;

use mlua::{Lua, Table, Value};
use view_model::action::{Action, ActionKey, ActionValue};

use super::source::{KeyShape, Shape, Source};

/// The deepest nesting an Action_Table may have, counting the table itself as 1.
pub(crate) const ACTION_DEPTH: usize = 8;

/// The largest Action_Size, for a definition property and for a delivered
/// action alike (`plugin.md` §14).
pub(crate) const ACTION_SIZE_LIMIT: usize = 4_096;

/// Why an Action_Table could not be converted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActionFault {
    /// One sentence, naming the rule.
    pub(crate) message: String,
    /// A Host_Action table the current render did not issue. The converter
    /// drops the action from its widget instead of failing the Definition.
    pub(crate) unissued: bool,
}

impl ActionFault {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            unissued: false,
        }
    }

    fn unissued(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            unissued: true,
        }
    }
}

/// Converts one Action_Table into an owned [`Action`].
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn convert<S: Source>(source: &S) -> Result<Action, ActionFault> {
    convert_with_issued(source, None)
}

/// Converts one Action_Table, applying the same-render rule to Host_Actions.
pub(crate) fn convert_with_issued<S: Source>(
    source: &S,
    issued: Option<&std::collections::HashSet<usize>>,
) -> Result<Action, ActionFault> {
    let fields = convert_table(source, 1)?;
    if let Some(issued) = issued {
        let action_type = match fields.get(&ActionKey::Name("type".to_owned())) {
            Some(ActionValue::String(action_type)) => action_type.as_str(),
            _ => "",
        };
        if matches!(action_type, "host.open_uri" | "host.open_with")
            && !source
                .identity()
                .is_some_and(|identity| issued.contains(&identity))
        {
            return Err(ActionFault::unissued(format!(
                "{action_type} must come from action.{} in the same render",
                &action_type["host.".len()..]
            )));
        }
    }
    Action::new(fields).map_err(|error| ActionFault::new(format!("the action is invalid: {error}")))
}

fn convert_table<S: Source>(
    source: &S,
    depth: usize,
) -> Result<BTreeMap<ActionKey, ActionValue>, ActionFault> {
    let Shape::Table(table) = source.shape() else {
        return Err(ActionFault::new("an action must be a table"));
    };
    let entries = table.keys().map_err(|error| {
        ActionFault::new(format!("the action table cannot be read: {}", error.0))
    })?;

    let mut fields = BTreeMap::new();
    for key in entries {
        let action_key = match key {
            KeyShape::Str(bytes) => {
                let text = String::from_utf8(bytes)
                    .map_err(|_| ActionFault::new("an action key is not valid UTF-8"))?;
                ActionKey::Name(text)
            }
            KeyShape::Integer(value) => ActionKey::Index(value),
            KeyShape::Other(name) => {
                return Err(ActionFault::new(format!(
                    "an action key of type {name} is not allowed"
                )));
            }
        };

        let value = match &action_key {
            ActionKey::Name(name) => table.get(name).map_err(|error| {
                ActionFault::new(format!("the action cannot be read: {}", error.0))
            })?,
            ActionKey::Index(index) => table.index(*index).map_err(|error| {
                ActionFault::new(format!("the action cannot be read: {}", error.0))
            })?,
        };
        let action_value = convert_value(&value, depth)?;
        fields.insert(action_key, action_value);
    }
    Ok(fields)
}

fn convert_value<S: Source>(source: &S, depth: usize) -> Result<ActionValue, ActionFault> {
    match source.shape() {
        Shape::Nil => Err(ActionFault::new("an action value must not be nil")),
        Shape::Bool(value) => Ok(ActionValue::Bool(value)),
        Shape::Integer(value) => Ok(ActionValue::Integer(value)),
        Shape::Number(value) if value.is_finite() => Ok(ActionValue::Number(value)),
        Shape::Number(_) => Err(ActionFault::new("an action number must be finite")),
        Shape::Str(bytes) => String::from_utf8(bytes.to_vec())
            .map(ActionValue::String)
            .map_err(|_| ActionFault::new("an action string is not valid UTF-8")),
        Shape::Table(table) => {
            if depth >= ACTION_DEPTH {
                return Err(ActionFault::new(format!(
                    "an action table nests deeper than {ACTION_DEPTH} levels"
                )));
            }
            convert_table(&table, depth + 1).map(ActionValue::Table)
        }
        Shape::Other(name) => Err(ActionFault::new(format!(
            "an action value of type {name} is not allowed"
        ))),
    }
}

/// Action_Size: string bytes, 8 per integer or number, 1 per boolean,
/// summed over every key and value (Addition C-15).
///
/// Iterative by design: the Caller builds the delivered Action, so its
/// nesting depth is untrusted; the size of any Action is measured without a
/// recursion that could overflow the stack.
pub(crate) fn action_size(action: &Action) -> usize {
    let mut size = 0;
    let mut stack = vec![action.fields()];
    while let Some(fields) = stack.pop() {
        for (key, value) in fields {
            size += match key {
                ActionKey::Name(name) => name.len(),
                ActionKey::Index(_) => 8,
            };
            match value {
                ActionValue::Bool(_) => size += 1,
                ActionValue::Integer(_) | ActionValue::Number(_) => size += 8,
                ActionValue::String(text) => size += text.len(),
                ActionValue::Table(table) => stack.push(table),
            }
        }
    }
    size
}

/// Builds a fresh Lua table for `update`, the inverse of [`convert`].
///
/// Iterative like [`action_size`]: each nested table is created empty, set on
/// its parent, and filled when the work list reaches it, so no recursion
/// depth exists at all.
pub(crate) fn action_to_lua(lua: &Lua, action: &Action) -> mlua::Result<Table> {
    let root = lua.create_table()?;
    let mut stack: Vec<(&BTreeMap<ActionKey, ActionValue>, Table)> =
        vec![(action.fields(), root.clone())];
    while let Some((fields, table)) = stack.pop() {
        for (key, value) in fields {
            let lua_key = match key {
                ActionKey::Name(name) => Value::String(lua.create_string(name)?),
                ActionKey::Index(index) => Value::Integer(*index),
            };
            let lua_value = match value {
                ActionValue::Bool(value) => Value::Boolean(*value),
                ActionValue::Integer(value) => Value::Integer(*value),
                ActionValue::Number(value) => Value::Number(*value),
                ActionValue::String(text) => Value::String(lua.create_string(text)?),
                ActionValue::Table(nested) => {
                    let nested_table = lua.create_table()?;
                    stack.push((nested, nested_table.clone()));
                    Value::Table(nested_table)
                }
            };
            table.raw_set(lua_key, lua_value)?;
        }
    }
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::source::OwnedSource;

    fn action_table(extra: Vec<(&str, OwnedSource)>) -> OwnedSource {
        let mut table = OwnedSource::table().with("type", OwnedSource::string("notes.toggle"));
        for (key, value) in extra {
            table = table.with(key, value);
        }
        table
    }

    #[test]
    fn simple_actions_convert_and_keep_integer_and_float_apart() {
        let source = action_table(vec![
            ("count", OwnedSource::integer(3)),
            ("ratio", OwnedSource::number(0.5)),
            ("on", OwnedSource::boolean(true)),
            ("name", OwnedSource::string("x")),
        ])
        .with_index(1, OwnedSource::string("first"));

        let action = convert(&source).expect("valid action");
        assert_eq!(action.action_type(), "notes.toggle");
        assert_eq!(
            action.fields().get(&ActionKey::Name("count".to_owned())),
            Some(&ActionValue::Integer(3))
        );
        assert_eq!(
            action.fields().get(&ActionKey::Name("ratio".to_owned())),
            Some(&ActionValue::Number(0.5))
        );
        assert_eq!(
            action.fields().get(&ActionKey::Index(1)),
            Some(&ActionValue::String("first".to_owned()))
        );
    }

    #[test]
    fn a_missing_or_empty_type_is_rejected() {
        for source in [
            OwnedSource::table().with("x", OwnedSource::integer(1)),
            OwnedSource::table().with("type", OwnedSource::string("")),
            OwnedSource::table().with("type", OwnedSource::boolean(true)),
        ] {
            assert!(convert(&source).is_err());
        }
    }

    #[test]
    fn non_finite_numbers_functions_and_bad_keys_are_rejected() {
        assert!(convert(&action_table(vec![("x", OwnedSource::number(f64::NAN))])).is_err());
        assert!(
            convert(&action_table(vec![(
                "x",
                OwnedSource::number(f64::INFINITY)
            )]))
            .is_err()
        );
        assert!(convert(&action_table(vec![("x", OwnedSource::other("function"))])).is_err());

        let bad_key = OwnedSource::table().with("type", OwnedSource::string("x"));
        bad_key.set_key(KeyShape::Other("boolean"), OwnedSource::string("value"));
        assert!(convert(&bad_key).is_err());
    }

    #[test]
    fn invalid_utf8_in_a_value_is_rejected_without_replacement() {
        let invalid = OwnedSource::bytes(vec![b'a', 0xFF, b'b']);
        assert!(convert(&action_table(vec![("x", invalid)])).is_err());
    }

    #[test]
    fn the_depth_limit_is_eight_and_cycles_are_rejected() {
        // A deepest table plus seven wrappers is eight levels in total: accepted.
        let mut nested = OwnedSource::table().with("type", OwnedSource::string("deep"));
        for _ in 0..7 {
            nested = OwnedSource::table()
                .with("type", OwnedSource::string("deep"))
                .with_index(1, nested);
        }
        assert!(convert(&nested).is_ok());

        let deeper = OwnedSource::table()
            .with("type", OwnedSource::string("deep"))
            .with_index(1, nested.clone());
        assert!(convert(&deeper).is_err(), "nine levels are rejected");

        let cycle = OwnedSource::table().with("type", OwnedSource::string("cycle"));
        cycle.set_index(1, cycle.clone());
        assert!(convert(&cycle).is_err());
    }

    #[test]
    fn action_size_counts_keys_values_and_nesting() {
        let source = action_table(vec![
            ("x", OwnedSource::integer(1)),
            ("y", OwnedSource::string("ab")),
            (
                "z",
                OwnedSource::table().with_index(1, OwnedSource::boolean(true)),
            ),
        ]);
        let action = convert(&source).expect("valid action");
        // type + notes.toggle = 4 + 12; x + 8; y + "ab"; z + (1 key + 1 bool)
        let expected = 4 + "notes.toggle".len() + 1 + 8 + 1 + 2 + 1 + 8 + 1;
        assert_eq!(action_size(&action), expected);
    }

    #[test]
    fn action_to_lua_round_trips_through_the_converter() {
        let lua = Lua::new();
        let source = action_table(vec![
            ("count", OwnedSource::integer(3)),
            ("ratio", OwnedSource::number(0.5)),
            ("name", OwnedSource::string("x")),
        ])
        .with_index(
            2,
            OwnedSource::table().with("nested", OwnedSource::boolean(false)),
        );
        let action = convert(&source).expect("valid action");

        let table = action_to_lua(&lua, &action).expect("lua table");
        let round_trip = convert(&super::super::source::MluaSource::new(Value::Table(table)))
            .expect("round trip");
        assert_eq!(round_trip, action);
    }
}
