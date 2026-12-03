//! The validated plugin id and plugin-relative path.
//!
//! Both types make a bad value unrepresentable past decoding: a model cannot
//! smuggle an absolute path, a `..` component or an id outside plugin.md §5.2
//! into a Tool call, because `serde`'s `try_from` refuses it first. The same
//! validation is the one the Shell relies on when it joins a Draft path.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The allowed fixed files of a plugin package.
const FIXED_PATHS: [&str; 3] = ["plugin.toml", "init.lua", "README.md"];

/// A plugin id that satisfies plugin.md §5.2: `[a-z0-9-]`, 1–64 characters,
/// not starting or ending with `-`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(try_from = "String", into = "String")]
pub struct PluginIdArg(String);

impl PluginIdArg {
    /// Validates `text` as a plugin id.
    pub fn new(text: &str) -> Result<Self, String> {
        let count = text.chars().count();
        let valid = (1..=64).contains(&count)
            && !text.starts_with('-')
            && !text.ends_with('-')
            && text.chars().all(|character| {
                character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
            });
        if valid {
            Ok(Self(text.to_owned()))
        } else {
            Err(format!("invalid plugin id: {text}"))
        }
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for PluginIdArg {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(&value)
    }
}

impl From<PluginIdArg> for String {
    fn from(value: PluginIdArg) -> Self {
        value.0
    }
}

impl fmt::Display for PluginIdArg {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A plugin-relative path of the package shape (Requirement 3.1):
/// `plugin.toml`, `init.lua`, `README.md`, `views/<name>.lua` or
/// `assets/<name>.svg` with `<name>` in `[a-z0-9-]` of 1–64 characters.
/// Absolute paths, `..`, `\` and every other form fail to decode with
/// `Path not allowed in a plugin: <path>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(try_from = "String", into = "String")]
pub struct PluginPath(String);

impl PluginPath {
    /// Validates `text` as a plugin-relative path.
    pub fn new(text: &str) -> Result<Self, String> {
        if allowed_path(text) {
            Ok(Self(text.to_owned()))
        } else {
            Err(format!("Path not allowed in a plugin: {text}"))
        }
    }

    /// The path as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this path is the manifest.
    pub fn is_manifest(&self) -> bool {
        self.0 == "plugin.toml"
    }

    /// The view file's stem, when this is `views/<name>.lua`.
    pub fn view_name(&self) -> Option<&str> {
        self.0
            .strip_prefix("views/")
            .and_then(|name| name.strip_suffix(".lua"))
    }
}

impl TryFrom<String> for PluginPath {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(&value)
    }
}

impl From<PluginPath> for String {
    fn from(value: PluginPath) -> Self {
        value.0
    }
}

impl fmt::Display for PluginPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// The package shape of a plugin-relative path.
fn allowed_path(path: &str) -> bool {
    if FIXED_PATHS.contains(&path) {
        return true;
    }
    if let Some(name) = path.strip_prefix("views/") {
        return one_level_stem(name, ".lua");
    }
    if let Some(name) = path.strip_prefix("assets/") {
        return one_level_asset(name);
    }
    false
}

/// A single SVG name; icon packs often use `_` and extra dots.
fn one_level_asset(name: &str) -> bool {
    if name.contains('/') || name.contains('\\') || !name.ends_with(".svg") {
        return false;
    }
    let stem = &name[..name.len() - 4];
    let count = stem.chars().count();
    (1..=64).contains(&count)
        && !stem.starts_with('.')
        && !stem.contains("..")
        && stem.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        })
}

/// A single file name with `suffix` and a `[a-z0-9-]` stem of 1–64 characters.
fn one_level_stem(name: &str, suffix: &str) -> bool {
    if name.contains('/') || name.contains('\\') || !name.ends_with(suffix) {
        return false;
    }
    let stem = &name[..name.len() - suffix.len()];
    let count = stem.chars().count();
    (1..=64).contains(&count)
        && stem.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_accept_the_lowercase_digit_dash_shape() {
        for id in ["a", "notes", "bills-view", "a1-b2", &"x".repeat(64)] {
            assert_eq!(
                PluginIdArg::new(id).expect("a valid id").as_str(),
                id,
                "{id}"
            );
        }
    }

    #[test]
    fn ids_refuse_every_other_shape_with_the_reason() {
        for id in [
            "",
            "-lead",
            "trail-",
            "Upper",
            "under_score",
            "space id",
            "dot.id",
            "slash/id",
            "back\\slash",
            &"x".repeat(65),
        ] {
            let error = PluginIdArg::new(id).expect_err("an invalid id");
            assert_eq!(error, format!("invalid plugin id: {id}"), "{id:?}");
        }
    }

    #[test]
    fn paths_accept_the_package_shape() {
        for path in [
            "plugin.toml",
            "init.lua",
            "README.md",
            "views/table.lua",
            "views/a1-b2.lua",
        ] {
            assert_eq!(
                PluginPath::new(path).expect("a valid path").as_str(),
                path,
                "{path}"
            );
        }
        assert_eq!(
            PluginPath::new("views/table.lua")
                .expect("a view")
                .view_name(),
            Some("table")
        );
        assert!(
            PluginPath::new("plugin.toml")
                .expect("manifest")
                .is_manifest()
        );
    }

    #[test]
    fn paths_refuse_every_other_shape_with_the_reason() {
        for path in [
            "",
            "/etc/passwd",
            "/tmp/plugin.toml",
            "../escape.lua",
            "views/../escape.lua",
            "views\\table.lua",
            "views/Table.lua",
            "views/.lua",
            "views/nested/table.lua",
            "views/table.txt",
            "view/table.lua",
            "plugin.lua",
            "README",
            "C:\\plugin.toml",
            "views/with space.lua",
            "views/under_score.lua",
        ] {
            let error = PluginPath::new(path).expect_err("an invalid path");
            assert_eq!(
                error,
                format!("Path not allowed in a plugin: {path}"),
                "{path:?}"
            );
        }
    }
}
