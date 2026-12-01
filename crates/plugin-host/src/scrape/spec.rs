//! Scraper declarations, validated at Load (Requirement 18).
//!
//! Every read is raw, so a declaration with a metatable runs no plugin code.

use std::collections::BTreeMap;

use mlua::{Table, Value};
use view_model::field::FieldName;
use view_model::value::FieldType;

/// One validated `scrape` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScraperSpec {
    pub(crate) version: i64,
    pub(crate) fields: BTreeMap<FieldName, FieldType>,
}

/// The values read from the `scrape` table.
pub(crate) struct ScrapeDeclaration {
    pub(crate) spec: ScraperSpec,
    pub(crate) wants: Value,
    pub(crate) run: Value,
}

/// The four accepted keys.
pub(crate) const KEYS: [&str; 4] = ["version", "fields", "wants", "run"];

/// Validates one `scrape` table, reporting only the first failing key in
/// `version`, `fields`, `wants`, `run` order (Addition C-44).
pub(crate) fn validate(scrape: &Table) -> Result<ScrapeDeclaration, String> {
    let version = match scrape.raw_get::<Value>("version") {
        Ok(Value::Integer(value)) if value >= 0 => value,
        Ok(Value::Integer(_)) => {
            return Err("`version` must be a non-negative integer".to_owned());
        }
        Ok(_) => return Err("`version` must be a Lua integer".to_owned()),
        Err(error) => return Err(format!("cannot read `version`: {error}")),
    };

    let fields_value = match scrape.raw_get::<Value>("fields") {
        Ok(Value::Table(fields)) => fields,
        Ok(_) => return Err("`fields` must be a table".to_owned()),
        Err(error) => return Err(format!("cannot read `fields`: {error}")),
    };
    let mut fields = BTreeMap::new();
    for pair in fields_value.pairs::<Value, Value>() {
        let (key, value) = pair.map_err(|error| format!("cannot read `fields`: {error}"))?;
        let Value::String(name) = key else {
            return Err(format!(
                "`fields` has a key of type {}; field names must be strings",
                key.type_name()
            ));
        };
        let name = name
            .to_str()
            .map_err(|_| "`fields` has a field name that is not valid UTF-8".to_owned())?;
        let field = FieldName::new(&name)
            .map_err(|_| format!("`fields` has an invalid field name {name:?}"))?;
        let Value::String(type_name) = value else {
            return Err(format!(
                "`fields.{name}` must be a field type string, found {}",
                value.type_name()
            ));
        };
        let type_name = type_name
            .to_str()
            .map_err(|_| format!("`fields.{name}` is not valid UTF-8"))?;
        let field_type = FieldType::from_name(&type_name)
            .ok_or_else(|| format!("`fields.{name}` has an unknown type {type_name:?}"))?;
        if fields.insert(field, field_type).is_some() {
            return Err(format!("`fields` declares {name:?} twice"));
        }
    }
    if fields.is_empty() || fields.len() > crate::limits::VIEW_MAX_FIELDS {
        return Err(format!(
            "`fields` must declare 1 to {} fields, found {}",
            crate::limits::VIEW_MAX_FIELDS,
            fields.len()
        ));
    }

    let wants = match scrape.raw_get::<Value>("wants") {
        Ok(value @ Value::Function(_)) => value,
        Ok(_) => return Err("`wants` must be a function".to_owned()),
        Err(error) => return Err(format!("cannot read `wants`: {error}")),
    };
    let run = match scrape.raw_get::<Value>("run") {
        Ok(value @ Value::Function(_)) => value,
        Ok(_) => return Err("`run` must be a function".to_owned()),
        Err(error) => return Err(format!("cannot read `run`: {error}")),
    };

    Ok(ScrapeDeclaration {
        spec: ScraperSpec { version, fields },
        wants,
        run,
    })
}
