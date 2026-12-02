//! The Permission model and the Grant_Store codec (Requirement 47).
//!
//! A plugin declares what it wants, the user grants it to that plugin id, and
//! the host enforces the pair. This module is pure: the Shell does the IO.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::manifest::PluginId;

/// The Permissions in effect for one worker.
pub type PermissionSet = BTreeSet<Permission>;

/// One capability a plugin may ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Permission {
    /// Read hidden files and folders inside the opened folder.
    HiddenEntries,
}

impl Permission {
    /// Every Permission of v1.
    pub const ALL: [Self; 1] = [Self::HiddenEntries];

    /// The Permission's manifest spelling.
    pub fn name(self) -> &'static str {
        match self {
            Self::HiddenEntries => "hidden_entries",
        }
    }

    /// Parses the manifest spelling, case-sensitively.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "hidden_entries" => Some(Self::HiddenEntries),
            _ => None,
        }
    }

    /// The text approval cards and the landing show (Requirement 47.3).
    pub fn description(self) -> &'static str {
        match self {
            Self::HiddenEntries => {
                "Read hidden files and folders, such as .git, inside the folders you open"
            }
        }
    }
}

/// Where a grant came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GrantSource {
    /// The user approved a card or pressed Grant.
    User,
    /// A bundled plugin's own declaration.
    Bundled,
}

impl GrantSource {
    /// The store's spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Bundled => "bundled",
        }
    }
}

/// One recorded grant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grant {
    /// Where it came from.
    pub source: GrantSource,
    /// When it was recorded, in epoch milliseconds.
    pub granted_at_ms: i64,
}

/// Every grant the user made, keyed by plugin id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GrantSet {
    grants: BTreeMap<PluginId, BTreeMap<Permission, Grant>>,
}

impl GrantSet {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records one grant, replacing an earlier one.
    pub fn insert(&mut self, plugin: PluginId, permission: Permission, grant: Grant) {
        self.grants
            .entry(plugin)
            .or_default()
            .insert(permission, grant);
    }

    /// Removes one grant. Returns whether it existed.
    pub fn remove(&mut self, plugin: &PluginId, permission: Permission) -> bool {
        let removed = self
            .grants
            .get_mut(plugin)
            .is_some_and(|permissions| permissions.remove(&permission).is_some());
        if self.grants.get(plugin).is_some_and(BTreeMap::is_empty) {
            self.grants.remove(plugin);
        }
        removed
    }

    /// The grant for one plugin and Permission, if any.
    pub fn get(&self, plugin: &PluginId, permission: Permission) -> Option<&Grant> {
        self.grants.get(plugin)?.get(&permission)
    }

    /// Every plugin with at least one grant, sorted.
    pub fn plugins(&self) -> impl Iterator<Item = &PluginId> {
        self.grants.keys()
    }

    /// One plugin's grants, sorted by Permission.
    pub fn for_plugin(&self, plugin: &PluginId) -> impl Iterator<Item = (Permission, &Grant)> {
        self.grants.get(plugin).into_iter().flat_map(|permissions| {
            permissions
                .iter()
                .map(|(permission, grant)| (*permission, grant))
        })
    }

    /// Whether the set holds no grants.
    pub fn is_empty(&self) -> bool {
        self.grants.is_empty()
    }
}

/// Whether `grant` names the same Permission for the same plugin.
pub fn effective(
    declared: &BTreeSet<Permission>,
    grants: &GrantSet,
    plugin: &PluginId,
) -> BTreeSet<Permission> {
    declared
        .iter()
        .copied()
        .filter(|permission| grants.get(plugin, *permission).is_some())
        .collect()
}

/// Why a Grant_Store file could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GrantFileError {
    /// The JSON does not parse.
    Malformed(String),
    /// The file names a version this build does not know.
    UnknownVersion(i64),
    /// An entry names an unknown Permission.
    UnknownPermission(String),
}

impl std::fmt::Display for GrantFileError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(reason) => write!(formatter, "the grant file is malformed: {reason}"),
            Self::UnknownVersion(version) => {
                write!(formatter, "the grant file has unknown version {version}")
            }
            Self::UnknownPermission(name) => {
                write!(
                    formatter,
                    "the grant file names unknown permission {name:?}"
                )
            }
        }
    }
}

impl std::error::Error for GrantFileError {}

#[derive(Serialize, Deserialize)]
struct StoreFile {
    version: i64,
    grants: Vec<StoreGrant>,
}

#[derive(Serialize, Deserialize)]
struct StoreGrant {
    plugin: String,
    permission: String,
    source: GrantSource,
    granted_at_ms: i64,
}

/// Reads the Grant_Store JSON (`{ "version": 1, "grants": [...] }`).
pub fn decode_grants(json: &str) -> Result<GrantSet, GrantFileError> {
    let file: StoreFile =
        serde_json::from_str(json).map_err(|error| GrantFileError::Malformed(error.to_string()))?;
    if file.version != 1 {
        return Err(GrantFileError::UnknownVersion(file.version));
    }
    let mut grants = GrantSet::new();
    for entry in file.grants {
        let permission = Permission::parse(&entry.permission)
            .ok_or_else(|| GrantFileError::UnknownPermission(entry.permission.clone()))?;
        let id = PluginId::parse(&entry.plugin).ok_or_else(|| {
            GrantFileError::Malformed(format!("invalid plugin id {:?}", entry.plugin))
        })?;
        grants.insert(
            id,
            permission,
            Grant {
                source: entry.source,
                granted_at_ms: entry.granted_at_ms,
            },
        );
    }
    Ok(grants)
}

/// Writes the Grant_Store JSON, sorted by plugin id and Permission name.
pub fn encode_grants(grants: &GrantSet) -> String {
    let mut entries = Vec::new();
    for (plugin, perms) in &grants.grants {
        for (permission, grant) in perms {
            entries.push(StoreGrant {
                plugin: plugin.as_str().to_owned(),
                permission: permission.name().to_owned(),
                source: grant.source,
                granted_at_ms: grant.granted_at_ms,
            });
        }
    }
    let file = StoreFile {
        version: 1,
        grants: entries,
    };
    serde_json::to_string_pretty(&file)
        .unwrap_or_else(|_| "{\"version\":1,\"grants\":[]}".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> PluginId {
        PluginId::parse(name).expect("valid id")
    }

    fn grant() -> Grant {
        Grant {
            source: GrantSource::User,
            granted_at_ms: 1_796_083_200_000,
        }
    }

    #[test]
    fn the_codec_round_trips_and_sorts_entries() {
        let mut grants = GrantSet::new();
        grants.insert(id("zeta"), Permission::HiddenEntries, grant());
        grants.insert(id("alpha"), Permission::HiddenEntries, grant());
        let text = encode_grants(&grants);
        assert!(text.find("\"alpha\"").unwrap() < text.find("\"zeta\"").unwrap());
        let decoded = decode_grants(&text).expect("decode");
        assert_eq!(decoded, grants);
    }

    #[test]
    fn an_unknown_version_and_malformed_json_are_errors() {
        assert_eq!(
            decode_grants("{\"version\":2,\"grants\":[]}"),
            Err(GrantFileError::UnknownVersion(2))
        );
        assert!(matches!(
            decode_grants("not json"),
            Err(GrantFileError::Malformed(_))
        ));
    }

    #[test]
    fn effective_is_declared_intersected_with_granted_for_the_plugin() {
        let mut declared = BTreeSet::new();
        declared.insert(Permission::HiddenEntries);
        let mut grants = GrantSet::new();
        grants.insert(id("other"), Permission::HiddenEntries, grant());
        assert!(effective(&declared, &grants, &id("projects")).is_empty());
        grants.insert(id("projects"), Permission::HiddenEntries, grant());
        assert_eq!(effective(&declared, &grants, &id("projects")), declared);
    }

    #[test]
    fn removing_the_last_grant_drops_the_plugin_entry() {
        let mut grants = GrantSet::new();
        grants.insert(id("projects"), Permission::HiddenEntries, grant());
        assert!(grants.remove(&id("projects"), Permission::HiddenEntries));
        assert!(grants.is_empty());
        assert!(!grants.remove(&id("projects"), Permission::HiddenEntries));
    }

    #[test]
    fn nothing_in_this_file_names_a_dot_git_folder_except_the_description() {
        let source = include_str!("permissions.rs");
        let description = Permission::HiddenEntries.description();
        let outside = source.replace(description, "");
        let needle = concat!(".", "git");
        assert!(!outside.contains(needle), "the domain rule holds");
    }
}
