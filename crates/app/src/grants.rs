//! The Grant_Store and the landing Permission rows (Requirement 47).
//!
//! The file lives in the Data_Directory beside the Project_Store. It is read
//! and written on the Async_Runtime; nothing here runs on the UI_Thread.

use std::path::{Path, PathBuf};

use plugin_host::{
    Grant, GrantSet, GrantSource, Permission, decode_grants, effective, encode_grants,
};

use crate::command::Command;
use crate::state::AppState;

/// How reading the Grant_Store ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GrantsLoad {
    /// No file yet.
    Missing,
    /// The decoded grants.
    Loaded(GrantSet),
    /// The file was damaged, kept as `.bad`, and read as no grants.
    Damaged {
        /// The decode error.
        message: String,
    },
    /// The file exists but could not be read.
    Error {
        /// The platform message.
        message: String,
    },
}

/// Reads the Grant_Store; a damaged file becomes `plugin-grants.json.bad`.
pub fn load(path: &Path) -> GrantsLoad {
    match std::fs::read_to_string(path) {
        Ok(text) => match decode_grants(&text) {
            Ok(grants) => GrantsLoad::Loaded(grants),
            Err(error) => {
                let _ = std::fs::rename(path, damaged(path));
                GrantsLoad::Damaged {
                    message: error.to_string(),
                }
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => GrantsLoad::Missing,
        Err(error) => GrantsLoad::Error {
            message: error.to_string(),
        },
    }
}

/// Writes the Grant_Store through a temporary file and a rename.
pub fn store(path: &Path, grants: &GrantSet) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = temporary(path);
    std::fs::write(&temporary, encode_grants(grants))?;
    match std::fs::rename(&temporary, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            Err(error)
        }
    }
}

fn temporary(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".tmp");
    PathBuf::from(name)
}

fn damaged(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".bad");
    PathBuf::from(name)
}

/// Answers one `GrantsLoaded` reply.
pub fn loaded(state: &mut AppState, outcome: GrantsLoad) -> Vec<Command> {
    let grants = match outcome {
        GrantsLoad::Missing => GrantSet::new(),
        GrantsLoad::Loaded(grants) => grants,
        GrantsLoad::Damaged { message } => {
            if let Some(runtime) = state.plugin.as_mut() {
                runtime.set_grants(GrantSet::new());
            }
            return warn(
                state,
                format!(
                    "The plugin grants could not be read and were kept as a .bad copy: {message}"
                ),
            );
        }
        GrantsLoad::Error { message } => {
            if let Some(runtime) = state.plugin.as_mut() {
                runtime.set_grants(GrantSet::new());
            }
            return warn(
                state,
                format!("The plugin grants could not be read: {message}"),
            );
        }
    };
    state.grants = grants.clone();
    if let Some(runtime) = state.plugin.as_mut() {
        runtime.set_grants(grants);
    }
    Vec::new()
}

/// Records a `User` grant and writes the store (Requirement 47.6).
pub fn grant(state: &mut AppState, plugin: &str, permission: Permission) -> Vec<Command> {
    grant_many(state, plugin, &[permission])
}

/// Records several `User` grants for one plugin with one store write.
pub fn grant_many(state: &mut AppState, plugin: &str, permissions: &[Permission]) -> Vec<Command> {
    let Some(id) = plugin_host::manifest::PluginId::parse(plugin) else {
        return Vec::new();
    };
    for permission in permissions {
        state.grants.insert(
            id.clone(),
            *permission,
            Grant {
                source: GrantSource::User,
                granted_at_ms: crate::command::now_millis(),
            },
        );
    }
    let mut commands = apply(state);
    rescrape_after_permission_change(state, &id);
    commands.extend(crate::update::folder::refresh_current(state));
    commands
}

/// Removes a grant, discards the plugin's cached hidden results and rescrapes
/// (Requirement 47.7).
pub fn revoke(state: &mut AppState, plugin: &str, permission: Permission) -> Vec<Command> {
    let Some(id) = plugin_host::manifest::PluginId::parse(plugin) else {
        return Vec::new();
    };
    state.grants.remove(&id, permission);
    let mut commands = apply(state);
    rescrape_after_permission_change(state, &id);
    commands.extend(crate::update::folder::refresh_current(state));
    commands
}

/// Drops the cached results that depended on the Permission and asks the host
/// to scrape the open Location again (Requirement 47.7).
fn rescrape_after_permission_change(state: &mut AppState, id: &plugin_host::PluginId) {
    if let Some(runtime) = state.plugin.as_mut() {
        runtime.discard_scrape_cache(id);
        runtime.forget_hidden();
        runtime.rescrape();
    }
    state.fields.clear();
}

/// The landing's Grant control (Requirement 47.6).
pub fn grant_from_panel(
    state: &mut AppState,
    plugin: &str,
    permission: Permission,
) -> Vec<Command> {
    grant(state, plugin, permission)
}

/// The landing's Revoke control (Requirement 47.7).
pub fn revoke_from_panel(
    state: &mut AppState,
    plugin: &str,
    permission: Permission,
) -> Vec<Command> {
    revoke(state, plugin, permission)
}

/// Grants a bundled plugin's declared Permissions on discovery (Requirement 47.5).
pub fn grant_bundled(
    state: &mut AppState,
    bundled: &[(plugin_host::PluginId, Permission)],
) -> Vec<Command> {
    let mut changed = false;
    for (id, permission) in bundled {
        if state.grants.get(id, *permission).is_none() {
            state.grants.insert(
                id.clone(),
                *permission,
                Grant {
                    source: GrantSource::Bundled,
                    granted_at_ms: crate::command::now_millis(),
                },
            );
            changed = true;
        }
    }
    if changed { apply(state) } else { Vec::new() }
}

/// The Permissions a plugin has in effect.
pub fn effective_for(
    state: &AppState,
    id: &plugin_host::PluginId,
    declared: &std::collections::BTreeSet<Permission>,
) -> std::collections::BTreeSet<Permission> {
    effective(declared, &state.grants, id)
}

fn apply(state: &mut AppState) -> Vec<Command> {
    if let Some(runtime) = state.plugin.as_mut() {
        runtime.set_grants(state.grants.clone());
    }
    vec![Command::StoreGrants {
        path: state.config_dir.plugin_grants(),
        grants: state.grants.clone(),
    }]
}

fn warn(state: &mut AppState, message: String) -> Vec<Command> {
    if let Some(plugin) = state.plugin.as_ref() {
        plugin.record_runtime_diagnostic(plugin_host::Severity::Warning, message);
    }
    crate::update::diagnostics::refresh(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_no_grants() {
        let directory = std::env::temp_dir().join("morph-grants-missing");
        let _ = std::fs::remove_dir_all(&directory);
        assert_eq!(
            load(&directory.join("plugin-grants.json")),
            GrantsLoad::Missing
        );
    }

    #[test]
    fn a_damaged_file_becomes_bad_and_reads_as_no_grants() {
        let directory = std::env::temp_dir().join("morph-grants-damaged");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("dir");
        let path = directory.join("plugin-grants.json");
        std::fs::write(&path, "not json").expect("write");
        assert!(matches!(load(&path), GrantsLoad::Damaged { .. }));
        assert!(!path.exists());
        assert!(directory.join("plugin-grants.json.bad").exists());
    }

    #[test]
    fn the_store_writes_atomically_and_round_trips() {
        let directory = std::env::temp_dir().join("morph-grants-store");
        let _ = std::fs::remove_dir_all(&directory);
        let path = directory.join("plugin-grants.json");
        let mut grants = GrantSet::new();
        let id = plugin_host::manifest::PluginId::parse("projects").expect("id");
        grants.insert(
            id,
            Permission::HiddenEntries,
            Grant {
                source: GrantSource::User,
                granted_at_ms: 5,
            },
        );
        store(&path, &grants).expect("store");
        assert_eq!(load(&path), GrantsLoad::Loaded(grants));
        assert!(!directory.join("plugin-grants.json.tmp").exists());
    }
}
