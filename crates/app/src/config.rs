//! Per-user directories and the startup configuration.

use std::path::{Path, PathBuf};

/// What the process was started with.
///
/// Every test passes a temporary `config_dir`, so no test writes to the
/// developer's real configuration directory (Requirement 23.2, 23.11).
#[derive(Clone, Debug, Default)]
pub struct Startup {
    /// The per-user configuration directory; `None` means the default of OD2.
    pub config_dir: Option<PathBuf>,
    /// Extra plugin roots, so tests can supply fixture plugins (Requirement 10.6).
    pub plugin_dirs: Vec<PathBuf>,
}

impl Startup {
    /// Reads `--config-dir <dir>` out of `args`, leaving everything else alone.
    #[must_use]
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Self {
        let mut startup = Self::default();
        let mut args = args.into_iter();
        while let Some(argument) = args.next() {
            if argument == "--config-dir"
                && let Some(value) = args.next()
            {
                startup.config_dir = Some(PathBuf::from(value));
            }
        }
        startup
    }
}

/// The resolved per-user directories (OD2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigDir {
    /// The directory that holds the settings file and the user plugin directory.
    pub root: PathBuf,
    /// The settings file under `root`.
    pub settings_file: PathBuf,
    /// The user plugin directory under `root`.
    pub user_plugins: PathBuf,
}

impl ConfigDir {
    /// Resolves the directories, using `startup.config_dir` when it is set.
    ///
    /// # Errors
    ///
    /// Fails when no configuration directory is given and the platform reports
    /// no per-user directory.
    pub fn resolve(startup: &Startup) -> anyhow::Result<Self> {
        let root = match &startup.config_dir {
            Some(directory) => directory.clone(),
            None => dirs::config_dir()
                .ok_or_else(|| anyhow::anyhow!("the platform reports no per-user directory"))?
                .join("morph"),
        };
        Ok(Self {
            settings_file: root.join("settings.toml"),
            user_plugins: root.join("plugins"),
            root,
        })
    }

    /// The settings file.
    #[must_use]
    pub fn settings_path(&self) -> &Path {
        &self.settings_file
    }
}

/// The Plugin_Directories, in the order Requirement 10.1 names (OD3).
///
/// The order is: `plugins/` next to the executable, then (in a development
/// build only) the repository's `plugins/` directory, then the user plugin
/// directory under the Config_Directory. A non-empty `override_roots` replaces
/// the whole list, so tests pass Fixture_Plugin directories through
/// configuration alone (Requirement 10.6).
///
/// This reads `current_exe()` and therefore runs on the plugin start thread,
/// never on the UI thread (Requirement 2.7).
#[must_use]
pub fn plugin_directories(override_roots: &[PathBuf], user_plugins: &Path) -> Vec<PathBuf> {
    if !override_roots.is_empty() {
        return override_roots.to_vec();
    }

    let mut roots = Vec::new();
    if let Ok(executable) = std::env::current_exe()
        && let Some(parent) = executable.parent()
    {
        roots.push(parent.join("plugins"));
    }
    #[cfg(debug_assertions)]
    roots.push(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("plugins"),
    );
    roots.push(user_plugins.to_path_buf());
    roots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_override_list_replaces_the_resolved_directories() {
        let override_roots = vec![PathBuf::from("fixtures/one"), PathBuf::from("fixtures/two")];

        assert_eq!(
            plugin_directories(&override_roots, Path::new("unused")),
            override_roots
        );
    }

    #[test]
    fn the_user_plugin_directory_is_last_when_nothing_is_overridden() {
        let roots = plugin_directories(&[], Path::new("home/plugins"));

        assert_eq!(
            roots.last().map(PathBuf::as_path),
            Some(Path::new("home/plugins"))
        );
        assert!(
            !roots.is_empty(),
            "the resolved list always names the user plugin directory"
        );
    }
}
