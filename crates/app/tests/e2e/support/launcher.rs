//! A recording Launcher the e2e suite installs instead of the real one
//! (Requirement 49.6).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use morph::open_with::{LaunchError, Launcher};

/// Records every start, and can fail on demand.
#[derive(Debug, Default)]
pub struct RecordingLauncher {
    calls: Mutex<Vec<(PathBuf, OsString)>>,
    fail: Mutex<Option<LaunchError>>,
}

impl RecordingLauncher {
    /// The `(program, argument)` pairs started so far.
    #[must_use]
    pub fn calls(&self) -> Vec<(PathBuf, OsString)> {
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Makes every later start fail with `error`.
    #[allow(dead_code)]
    pub fn fail_with(&self, error: LaunchError) {
        *self
            .fail
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(error);
    }
}

/// A Role_Resolver environment for a test (Requirement 50.7).
pub struct FakeRoleEnv {
    pub setting: Option<String>,
    pub platform: morph::open_with::Platform,
    pub path: std::collections::HashMap<OsString, PathBuf>,
    pub files: Vec<PathBuf>,
}

impl FakeRoleEnv {
    /// A Linux environment with the setting and PATH entries a test names.
    #[must_use]
    pub fn linux(setting: Option<&str>) -> Self {
        Self {
            setting: setting.map(str::to_owned),
            platform: morph::open_with::Platform::Linux,
            path: std::collections::HashMap::new(),
            files: Vec::new(),
        }
    }

    /// Adds one program on PATH.
    #[must_use]
    #[allow(dead_code)]
    pub fn with_path(mut self, name: &str, path: &str) -> Self {
        self.path.insert(OsString::from(name), PathBuf::from(path));
        self
    }

    /// Marks one path as a regular file.
    #[must_use]
    #[allow(dead_code)]
    pub fn with_file(mut self, path: &str) -> Self {
        self.files.push(PathBuf::from(path));
        self
    }
}

impl morph::open_with::RoleEnv for FakeRoleEnv {
    fn setting(&self, _role: view_model::action::Role) -> Option<String> {
        self.setting.clone()
    }

    fn var(&self, _name: &str) -> Option<OsString> {
        None
    }

    fn platform(&self) -> morph::open_with::Platform {
        self.platform
    }

    fn find_on_path(&self, name: &OsStr) -> Option<PathBuf> {
        self.path.get(name).cloned()
    }

    fn is_file(&self, path: &Path) -> bool {
        self.files.iter().any(|file| file == path)
    }
}

impl Launcher for RecordingLauncher {
    fn start(&self, program: &Path, argument: &OsStr) -> Result<(), LaunchError> {
        if let Some(error) = self
            .fail
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        {
            return Err(error);
        }
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((program.to_path_buf(), argument.to_os_string()));
        Ok(())
    }
}
