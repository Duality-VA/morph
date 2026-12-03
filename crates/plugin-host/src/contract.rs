//! Validation of the plugin module's `views` table (`plugin.md` §6).
//!
//! Why this file exists: a bad view table must cost one view and one clear diagnostic, never a Lua call or a crash.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use mlua::{Lua, RegistryKey, Table, Value};

use crate::budget::Phase;
use crate::diagnostics::{Diagnostic, DiagnosticStore, Severity};
use crate::error::RuntimeError;
use crate::manifest::PluginId;
use crate::view::{ViewAddress, ViewId, ViewInfo};

/// The required keys of one View_Table.
const REQUIRED: [&str; 5] = ["id", "title", "matches", "init", "render"];
/// The optional keys of one View_Table.
const OPTIONAL: [&str; 3] = ["icon", "update", "scrape"];

/// The largest SVG a view icon may be.
const MAX_VIEW_ICON_BYTES: u64 = 256 * 1024;

/// One validated view whose Lua functions the worker keeps alive.
#[derive(Debug)]
pub(crate) struct ViewSlot {
    pub(crate) info: ViewInfo,
    pub(crate) matches: RegistryKey,
    pub(crate) init: RegistryKey,
    pub(crate) render: RegistryKey,
    pub(crate) update: Option<RegistryKey>,
    pub(crate) wants: Option<RegistryKey>,
    pub(crate) run: Option<RegistryKey>,
    pub(crate) scraper: Option<crate::scrape::spec::ScraperSpec>,
}

/// The views a successful load publishes.
#[derive(Debug)]
pub(crate) struct ValidatedViews {
    pub(crate) slots: Vec<ViewSlot>,
    pub(crate) infos: Vec<ViewInfo>,
    pub(crate) updatable: Vec<ViewAddress>,
    pub(crate) scrapers: Vec<(ViewAddress, crate::scrape::spec::ScraperSpec)>,
}

/// Validates `plugin_table.views` and keeps each accepted view's functions.
pub(crate) fn validate(
    lua: &Lua,
    plugin: &PluginId,
    plugin_table: &Table,
    dir: &std::path::Path,
    diagnostics: &Arc<Mutex<DiagnosticStore>>,
) -> Result<ValidatedViews, RuntimeError> {
    let views = match plugin_table.raw_get::<Value>("views") {
        Ok(Value::Table(views)) => views,
        Ok(other) => {
            return Err(load_error(
                plugin,
                format!("`views` must be a table, got {}", other.type_name()),
            ));
        }
        Err(error) => return Err(load_error(plugin, format!("cannot read `views`: {error}"))),
    };

    let length = sequence_length(&views)
        .map_err(|reason| load_error(plugin, format!("`views` {reason}")))?;

    let mut slots = Vec::new();
    let mut infos = Vec::new();
    let mut updatable = Vec::new();
    let mut scrapers = Vec::new();
    let mut seen = HashMap::new();

    for index in 1..=length {
        let value = match views.raw_get::<Value>(index) {
            Ok(value) => value,
            Err(error) => {
                record(
                    diagnostics,
                    plugin,
                    None,
                    Severity::Error,
                    format!("view {index}: cannot read the view table: {error}"),
                );
                continue;
            }
        };
        let Value::Table(view) = value else {
            record(
                diagnostics,
                plugin,
                None,
                Severity::Error,
                format!("view {index}: must be a table, got {}", value.type_name()),
            );
            continue;
        };

        match validate_view(lua, plugin, index, &view, dir, diagnostics) {
            Ok(Some(slot)) => {
                let id = slot.info.address.view().as_str().to_owned();
                if let Some(first) = seen.get(&id) {
                    record(
                        diagnostics,
                        plugin,
                        Some(&id),
                        Severity::Error,
                        format!(
                            "view {index}: duplicate view id {id:?}; view {first} with this id is kept"
                        ),
                    );
                    continue;
                }
                seen.insert(id, index);
                if slot.update.is_some() {
                    updatable.push(slot.info.address.clone());
                }
                if let Some(spec) = slot.scraper.clone() {
                    scrapers.push((slot.info.address.clone(), spec));
                }
                infos.push(slot.info.clone());
                slots.push(slot);
            }
            Ok(None) => {}
            Err(reason) => {
                record(diagnostics, plugin, None, Severity::Error, reason);
            }
        }
    }

    Ok(ValidatedViews {
        slots,
        infos,
        updatable,
        scrapers,
    })
}

fn sequence_length(views: &Table) -> Result<usize, String> {
    let length = views.raw_len();
    let mut keys = 0_usize;
    let mut sequence = true;
    for pair in views.pairs::<Value, Value>() {
        let (key, _) = pair.map_err(|error| format!("cannot be read: {error}"))?;
        match key {
            Value::Integer(index) if index >= 1 && index <= length as i64 => {}
            _ => sequence = false,
        }
        keys += 1;
    }

    if keys == 0 {
        return Err("must not be empty".to_owned());
    }
    if !sequence || keys != length {
        return Err("must be a sequence with keys 1 to n".to_owned());
    }
    Ok(length)
}

/// Validates one view table. `Ok(None)` means a diagnostic was already recorded
/// and the view is skipped.
fn validate_view(
    lua: &Lua,
    plugin: &PluginId,
    index: usize,
    view: &Table,
    dir: &std::path::Path,
    diagnostics: &Arc<Mutex<DiagnosticStore>>,
) -> Result<Option<ViewSlot>, String> {
    let id = match view.raw_get::<Value>("id") {
        Ok(Value::String(text)) => match text.to_str() {
            Ok(text) => match ViewId::parse(&text) {
                Some(id) => id,
                None => {
                    return Err(format!(
                        "view {index}: key `id` must be 1 to 64 characters from [a-z0-9-], got {text:?}"
                    ));
                }
            },
            Err(_) => {
                return Err(format!("view {index}: key `id` must be a UTF-8 string"));
            }
        },
        Ok(other) => {
            return Err(format!(
                "view {index}: key `id` must be a string, got {}",
                other.type_name()
            ));
        }
        Err(error) => return Err(format!("view {index}: cannot read `id`: {error}")),
    };
    let address = ViewAddress::new(plugin.clone(), id);
    let view_name = address.view().as_str().to_owned();

    let failure = |reason: String| -> Result<Option<ViewSlot>, String> {
        record(
            diagnostics,
            plugin,
            Some(&view_name),
            Severity::Error,
            reason,
        );
        Ok(None)
    };

    let title = match read_string(view, "title") {
        Ok(Some(text)) => {
            let count = text.chars().count();
            if count == 0 || count > 128 {
                return failure(format!(
                    "view {index} ({address}): key `title` must be 1 to 128 characters"
                ));
            }
            text
        }
        Ok(None) => {
            return failure(format!(
                "view {index} ({address}): key `title` must be a non-empty string"
            ));
        }
        Err(reason) => return failure(format!("view {index} ({address}): {reason}")),
    };

    let icon = match view.raw_get::<Value>("icon") {
        Ok(Value::Nil) => view_model::icon::ViewIcon::default(),
        Ok(Value::String(text)) => match text.to_str() {
            Ok(text) => {
                let count = text.chars().count();
                if count == 0 || count > 256 {
                    return failure(format!(
                        "view {index} ({address}): key `icon` must be 1 to 256 characters"
                    ));
                }
                match view_model::icon::IconName::from_name(&text) {
                    Some(icon) => view_model::icon::ViewIcon::Host(icon),
                    None => match read_icon_asset(dir, &text) {
                        Ok(bytes) => view_model::icon::ViewIcon::Asset {
                            path: text.to_string(),
                            bytes,
                        },
                        Err(reason) => {
                            record(
                                diagnostics,
                                plugin,
                                Some(&view_name),
                                Severity::Warning,
                                format!(
                                    "view {index} ({address}): {reason}; using \"views\""
                                ),
                            );
                            view_model::icon::ViewIcon::default()
                        }
                    },
                }
            }
            Err(_) => {
                return failure(format!(
                    "view {index} ({address}): key `icon` must be a UTF-8 string"
                ));
            }
        },
        Ok(other) => {
            return failure(format!(
                "view {index} ({address}): key `icon` must be a string, got {}",
                other.type_name()
            ));
        }
        Err(error) => {
            return failure(format!(
                "view {index} ({address}): cannot read `icon`: {error}"
            ));
        }
    };

    let matches = match read_function(lua, view, "matches") {
        Ok(Some(function)) => function,
        Ok(None) => {
            return failure(format!(
                "view {index} ({address}): key `matches` must be a function"
            ));
        }
        Err(reason) => return failure(format!("view {index} ({address}): {reason}")),
    };
    let init = match read_function(lua, view, "init") {
        Ok(Some(function)) => function,
        Ok(None) => {
            return failure(format!(
                "view {index} ({address}): key `init` must be a function"
            ));
        }
        Err(reason) => return failure(format!("view {index} ({address}): {reason}")),
    };
    let render = match read_function(lua, view, "render") {
        Ok(Some(function)) => function,
        Ok(None) => {
            return failure(format!(
                "view {index} ({address}): key `render` must be a function"
            ));
        }
        Err(reason) => return failure(format!("view {index} ({address}): {reason}")),
    };
    let update = match read_function(lua, view, "update") {
        Ok(update) => update,
        Err(reason) => return failure(format!("view {index} ({address}): {reason}")),
    };
    let mut wants = None;
    let mut run = None;
    let mut scraper = None;
    match view.raw_get::<Value>("scrape") {
        Ok(Value::Nil) => {}
        Ok(Value::Table(table)) => {
            let declaration = match crate::scrape::spec::validate(&table) {
                Ok(declaration) => declaration,
                Err(reason) => {
                    return failure(format!("view {index} ({address}): {reason}"));
                }
            };
            for key in table.pairs::<Value, Value>().flatten() {
                let (key, _) = key;
                match key {
                    Value::String(text) => {
                        let name = text.to_string_lossy();
                        if !crate::scrape::spec::KEYS.contains(&name.as_ref()) {
                            record(
                                diagnostics,
                                plugin,
                                Some(&view_name),
                                Severity::Warning,
                                format!("view {index} ({address}): unknown `scrape` key {name:?}"),
                            );
                        }
                    }
                    other => record(
                        diagnostics,
                        plugin,
                        Some(&view_name),
                        Severity::Warning,
                        format!(
                            "view {index} ({address}): unknown `scrape` key of type {}",
                            other.type_name()
                        ),
                    ),
                }
            }
            let Value::Function(wants_function) = declaration.wants else {
                return failure(format!(
                    "view {index} ({address}): key `scrape.wants` must be a function"
                ));
            };
            let Value::Function(run_function) = declaration.run else {
                return failure(format!(
                    "view {index} ({address}): key `scrape.run` must be a function"
                ));
            };
            wants = match lua.create_registry_value(wants_function) {
                Ok(key) => Some(key),
                Err(error) => {
                    return failure(format!(
                        "view {index} ({address}): cannot keep `scrape.wants`: {error}"
                    ));
                }
            };
            run = match lua.create_registry_value(run_function) {
                Ok(key) => Some(key),
                Err(error) => {
                    return failure(format!(
                        "view {index} ({address}): cannot keep `scrape.run`: {error}"
                    ));
                }
            };
            scraper = Some(declaration.spec);
        }
        Ok(other) => {
            return failure(format!(
                "view {index} ({address}): key `scrape` must be a table, got {}",
                other.type_name()
            ));
        }
        Err(error) => {
            return failure(format!(
                "view {index} ({address}): cannot read `scrape`: {error}"
            ));
        }
    }

    warn_unknown_keys(view, plugin, index, &address, diagnostics);

    Ok(Some(ViewSlot {
        info: ViewInfo {
            address,
            title,
            icon,
            draft: false,
        },
        matches,
        init,
        render,
        update,
        wants,
        run,
        scraper,
    }))
}

/// Reads a view's `assets/*.svg` icon, bounded and kept inside the plugin.
///
/// The bytes travel with the view, so rendering never opens a file. A path
/// that leaves `assets/`, resolves outside the plugin, is not an SVG or is
/// over [`MAX_VIEW_ICON_BYTES`] is a warning, not a load failure.
pub(crate) fn read_icon_asset(
    dir: &std::path::Path,
    path: &str,
) -> Result<Arc<[u8]>, String> {
    if !is_asset_path(path) {
        return Err(format!("unknown icon {path:?}"));
    }
    let target = dir.join(path);
    let real = target
        .canonicalize()
        .map_err(|_| format!("icon asset {path:?} was not found"))?;
    let root = dir
        .canonicalize()
        .map_err(|_| "the plugin directory is unavailable".to_owned())?;
    if !real.starts_with(&root) {
        return Err(format!("icon asset {path:?} leaves the plugin"));
    }
    let size = std::fs::metadata(&real)
        .map_err(|_| format!("icon asset {path:?} cannot be read"))?
        .len();
    if size == 0 || size > MAX_VIEW_ICON_BYTES {
        return Err(format!(
            "icon asset {path:?} must be 1 byte to {} KiB",
            MAX_VIEW_ICON_BYTES / 1024
        ));
    }
    let bytes = std::fs::read(&real).map_err(|_| format!("icon asset {path:?} cannot be read"))?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| format!("icon asset {path:?} is not text SVG"))?;
    if !text.to_ascii_lowercase().contains("<svg") {
        return Err(format!("icon asset {path:?} is not an SVG"));
    }
    Ok(Arc::from(bytes))
}

/// Whether `path` is a safe `assets/*.svg` inside the plugin.
pub(crate) fn is_asset_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("assets/") else {
        return false;
    };
    if rest.is_empty() || path.len() > 256 || !path.to_ascii_lowercase().ends_with(".svg") {
        return false;
    }
    rest.split('/').all(|part| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
            })
    })
}

fn read_string(view: &Table, key: &str) -> Result<Option<String>, String> {
    match view.raw_get::<Value>(key) {
        Ok(Value::Nil) => Ok(None),
        Ok(Value::String(text)) => text
            .to_str()
            .map(|text| Some(text.to_string()))
            .map_err(|_| format!("key `{key}` must be a UTF-8 string")),
        Ok(other) => Err(format!(
            "key `{key}` must be a string, got {}",
            other.type_name()
        )),
        Err(error) => Err(format!("cannot read `{key}`: {error}")),
    }
}

fn read_function(lua: &Lua, view: &Table, key: &str) -> Result<Option<RegistryKey>, String> {
    match view.raw_get::<Value>(key) {
        Ok(Value::Nil) => Ok(None),
        Ok(Value::Function(function)) => lua
            .create_registry_value(function)
            .map(Some)
            .map_err(|error| format!("cannot keep `{key}`: {error}")),
        Ok(other) => Err(format!(
            "key `{key}` must be a function, got {}",
            other.type_name()
        )),
        Err(error) => Err(format!("cannot read `{key}`: {error}")),
    }
}

fn warn_unknown_keys(
    view: &Table,
    plugin: &PluginId,
    index: usize,
    address: &ViewAddress,
    diagnostics: &Arc<Mutex<DiagnosticStore>>,
) {
    for pair in view.pairs::<Value, Value>() {
        let Ok((key, _)) = pair else {
            continue;
        };
        let name = match &key {
            Value::String(text) => text.to_string_lossy(),
            other => {
                record(
                    diagnostics,
                    plugin,
                    Some(address.view().as_str()),
                    Severity::Warning,
                    format!(
                        "view {index} ({address}): unknown key of type {}",
                        other.type_name()
                    ),
                );
                continue;
            }
        };
        if !REQUIRED.contains(&name.as_str()) && !OPTIONAL.contains(&name.as_str()) {
            record(
                diagnostics,
                plugin,
                Some(address.view().as_str()),
                Severity::Warning,
                format!("view {index} ({address}): unknown key {name:?}"),
            );
        }
    }
}

fn record(
    diagnostics: &Arc<Mutex<DiagnosticStore>>,
    plugin: &PluginId,
    view: Option<&str>,
    severity: Severity,
    message: String,
) {
    let diagnostic = Diagnostic::for_plugin(plugin, Some(Phase::Load), severity, message);
    let diagnostic = match view {
        Some(view) => diagnostic.with_view(view),
        None => diagnostic,
    };
    diagnostics
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .record(plugin, diagnostic);
}

fn load_error(plugin: &PluginId, message: impl Into<String>) -> RuntimeError {
    RuntimeError::Load {
        plugin: plugin.clone(),
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn required_and_optional_keys_are_the_documented_sets() {
        assert_eq!(REQUIRED, ["id", "title", "matches", "init", "render"]);
        assert_eq!(OPTIONAL, ["icon", "update", "scrape"]);
    }
}
