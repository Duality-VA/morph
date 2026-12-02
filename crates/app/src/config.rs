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
    /// The per-user data directory; `None` means the platform default
    /// (Requirement 27.11).
    pub data_dir: Option<PathBuf>,
    /// Extra plugin roots, so tests can supply fixture plugins (Requirement 10.6).
    pub plugin_dirs: Vec<PathBuf>,
}

impl Startup {
    /// Reads `--config-dir <dir>` and `--data-dir <dir>` out of `args`,
    /// leaving everything else alone.
    #[must_use]
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Self {
        let mut startup = Self::default();
        let mut args = args.into_iter();
        while let Some(argument) = args.next() {
            if argument == "--config-dir"
                && let Some(value) = args.next()
            {
                startup.config_dir = Some(PathBuf::from(value));
            } else if argument == "--data-dir"
                && let Some(value) = args.next()
            {
                startup.data_dir = Some(PathBuf::from(value));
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
    /// The per-user data directory for chats and the tool log
    /// (Requirement 27.11).
    pub data_dir: PathBuf,
    /// The settings file under `root`.
    pub settings_file: PathBuf,
    /// The user plugin directory under `root`.
    pub user_plugins: PathBuf,
}

impl ConfigDir {
    /// `<Data_Directory>/plugin-drafts`.
    #[must_use]
    pub fn plugin_drafts(&self) -> PathBuf {
        self.data_dir.join("plugin-drafts")
    }

    /// `<Data_Directory>/plugin-projects`.
    #[must_use]
    pub fn plugin_projects(&self) -> PathBuf {
        self.data_dir.join("plugin-projects")
    }

    /// `<Data_Directory>/plugin-grants.json` (Requirement 47.2).
    #[must_use]
    pub fn plugin_grants(&self) -> PathBuf {
        self.data_dir.join("plugin-grants.json")
    }

    /// Resolves the directories, using `startup.config_dir` and
    /// `startup.data_dir` when they are set.
    ///
    /// The data directory is resolved from environment variables only, with no
    /// filesystem call (Requirement 27.11).
    ///
    /// # Errors
    ///
    /// Fails when no configuration or data directory is given and the platform
    /// reports none.
    pub fn resolve(startup: &Startup) -> anyhow::Result<Self> {
        let root = match &startup.config_dir {
            Some(directory) => directory.clone(),
            None => dirs::config_dir()
                .ok_or_else(|| anyhow::anyhow!("the platform reports no per-user directory"))?
                .join("morph"),
        };
        let data_dir = match &startup.data_dir {
            Some(directory) => directory.clone(),
            None => default_data_dir()
                .ok_or_else(|| anyhow::anyhow!("the platform reports no data directory"))?
                .join("morph"),
        };
        Ok(Self {
            settings_file: root.join("settings.toml"),
            user_plugins: root.join("plugins"),
            root,
            data_dir,
        })
    }

    /// The settings file.
    #[must_use]
    pub fn settings_path(&self) -> &Path {
        &self.settings_file
    }
}

/// The platform's per-user data directory, from environment variables only.
///
/// Linux uses `$XDG_DATA_HOME`, falling back to `$HOME/.local/share`; Windows
/// uses `%APPDATA%`; macOS uses `$HOME/Library/Application Support`.
fn default_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(PathBuf::from)
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
        })
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(path) = std::env::var_os("XDG_DATA_HOME") {
            let path = PathBuf::from(path);
            if path.is_absolute() {
                return Some(path);
            }
        }
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local").join("share"))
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
    fn the_data_directory_comes_from_the_argument() {
        let startup = Startup::from_args([
            "--config-dir".to_owned(),
            "/tmp/config".to_owned(),
            "--data-dir".to_owned(),
            "/tmp/data".to_owned(),
        ]);
        assert_eq!(
            startup.config_dir.as_deref(),
            Some(Path::new("/tmp/config"))
        );
        assert_eq!(startup.data_dir.as_deref(), Some(Path::new("/tmp/data")));

        let resolved = ConfigDir::resolve(&startup).expect("both directories are given");
        assert_eq!(resolved.data_dir, PathBuf::from("/tmp/data"));
        assert_eq!(
            resolved.settings_file,
            PathBuf::from("/tmp/config/settings.toml")
        );
    }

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
