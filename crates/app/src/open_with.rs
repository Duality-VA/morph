//! Resolving the user's application for a Role (Requirements 50.1 to 50.5).
//!
//! The resolver is pure over [`RoleEnv`], so the order can be tested with a
//! fake environment. The real environment reads the Settings_File, the process
//! variables and PATH, and caches each PATH probe for the app session.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use view_model::action::Role;

/// The platform-specific parts of resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// Linux, or another Unix-like host.
    Linux,
    /// Windows.
    Windows,
}

/// The names `$VISUAL` and `$EDITOR` may hold to count as a GUI editor.
pub const KNOWN_GUI_EDITORS: &[&str] = &[
    "code",
    "code-insiders",
    "codium",
    "kiro",
    "zed",
    "zeditor",
    "subl",
    "gedit",
    "gnome-text-editor",
    "kate",
    "kwrite",
    "mousepad",
    "xed",
    "pluma",
];

/// Where the resolved program came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// The `[open_with] editor` setting.
    Setting,
    /// `$VISUAL` or `$EDITOR`.
    Visual,
    /// The PATH probe.
    Path,
}

/// One resolved application. At most one per Role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedApp {
    /// The file stem shown to the user, never a product name.
    pub display: String,
    /// The program to start.
    pub program: PathBuf,
    /// Where it came from.
    pub source: Resolution,
}

/// Why a launch failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchError {
    /// The standard library refused to quote the path for a `.cmd`.
    Unsafe,
    /// The process could not be started.
    Io {
        /// The standard library error kind.
        kind: std::io::ErrorKind,
    },
}

impl std::fmt::Display for LaunchError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsafe => {
                formatter.write_str("the path cannot be passed safely to a .cmd launcher")
            }
            Self::Io { kind } => {
                write!(formatter, "the application could not be started: {kind:?}")
            }
        }
    }
}

impl std::error::Error for LaunchError {}

/// The native path, with the Windows verbatim prefix removed for drive paths.
pub(crate) fn native_argument(path: &Path) -> OsString {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\")
            && rest.as_bytes().get(1) == Some(&b':')
        {
            return OsString::from(rest);
        }
    }
    path.as_os_str().to_owned()
}

/// Starts one process with exactly one argument and no shell.
pub trait Launcher: Send + Sync {
    /// Starts `program` with `argument`.
    ///
    /// # Errors
    ///
    /// Returns [`LaunchError`] when the start failed or the argument cannot be
    /// passed safely.
    fn start(&self, program: &Path, argument: &std::ffi::OsStr) -> Result<(), LaunchError>;
}

/// The real launcher over `tokio::process::Command`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemLauncher;

impl Launcher for SystemLauncher {
    fn start(&self, program: &Path, argument: &std::ffi::OsStr) -> Result<(), LaunchError> {
        #[cfg(windows)]
        {
            let is_batch = program
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
                });
            if is_batch
                && argument.to_string_lossy().chars().any(|character| {
                    matches!(
                        character,
                        '&' | '|' | '<' | '>' | '^' | '(' | ')' | '%' | '!' | '"' | '\r' | '\n'
                    )
                })
            {
                return Err(LaunchError::Unsafe);
            }
        }
        let mut command = tokio::process::Command::new(program);
        command
            .arg(argument)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        match command.spawn() {
            Ok(mut child) => {
                // Reap the child so Linux does not keep a zombie.
                tokio::spawn(async move {
                    let _ = child.wait().await;
                });
                Ok(())
            }
            Err(error) if error.kind() == std::io::ErrorKind::InvalidInput => {
                Err(LaunchError::Unsafe)
            }
            Err(error) => Err(LaunchError::Io { kind: error.kind() }),
        }
    }
}

/// What resolution reads; the real one reads the process, tests a fake.
pub trait RoleEnv: Send + Sync {
    /// The setting for this Role.
    fn setting(&self, role: Role) -> Option<String>;
    /// One environment variable.
    fn var(&self, name: &str) -> Option<OsString>;
    /// The host platform.
    fn platform(&self) -> Platform;
    /// Looks one name up on PATH.
    fn find_on_path(&self, name: &std::ffi::OsStr) -> Option<PathBuf>;
    /// Whether `path` is a regular file.
    fn is_file(&self, path: &Path) -> bool;
    /// Applies a new Settings value; the PATH cache is kept.
    fn update_setting(&self, _editor: Option<String>) {}
}

/// Resolves a Role by the fixed order of Requirement 50.1.
pub fn resolve(role: Role, env: &dyn RoleEnv) -> Option<ResolvedApp> {
    if let Some(setting) = env.setting(role) {
        let setting = setting.trim();
        if !setting.is_empty() {
            if let Some(program) = lookup(setting, env) {
                return Some(resolved(program, Resolution::Setting));
            }
            eprintln!("morph: open_with.editor {setting:?} does not resolve to a program");
        }
    }

    if env.platform() == Platform::Linux {
        for name in ["VISUAL", "EDITOR"] {
            let Some(value) = env.var(name) else {
                continue;
            };
            let value = value.to_string_lossy();
            let Some(first) = value.split_ascii_whitespace().next() else {
                continue;
            };
            if first.starts_with('"') || first.starts_with('\'') {
                continue;
            }
            let stem = Path::new(first)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if !KNOWN_GUI_EDITORS.contains(&stem.as_str()) {
                continue;
            }
            if let Some(program) = lookup(first, env) {
                return Some(resolved(program, Resolution::Visual));
            }
        }
    }

    let names: &[&str] = match env.platform() {
        Platform::Linux => &["code", "zed", "zeditor", "kiro", "subl"],
        Platform::Windows => &["code", "zed", "zeditor", "kiro"],
    };
    for name in names {
        if let Some(program) = lookup_windows(name, env) {
            return Some(resolved(program, Resolution::Path));
        }
    }
    None
}

fn resolved(program: PathBuf, source: Resolution) -> ResolvedApp {
    let display = program
        .file_stem()
        .and_then(|stem| stem.to_str())
        .map(str::to_owned)
        .unwrap_or_else(|| program.to_string_lossy().into_owned());
    ResolvedApp {
        display,
        program,
        source,
    }
}

/// Looks one setting value up: an absolute file, or a name on PATH.
fn lookup(value: &str, env: &dyn RoleEnv) -> Option<PathBuf> {
    let path = Path::new(value);
    let absolute = match env.platform() {
        Platform::Windows => {
            value.as_bytes().get(1) == Some(&b':')
                && value
                    .as_bytes()
                    .get(2)
                    .is_some_and(|byte| matches!(byte, b'\\' | b'/'))
                || value.starts_with(r"\\")
        }
        Platform::Linux => path.is_absolute(),
    };
    if absolute {
        return env.is_file(path).then(|| path.to_path_buf());
    }
    // Zed ships as `zeditor` on Linux and `zed` on Windows. Accept the other
    // spelling so one settings file works on both hosts.
    let value = if env.platform() == Platform::Windows && value.eq_ignore_ascii_case("zeditor") {
        "zed"
    } else {
        value
    };
    lookup_windows(value, env)
}

/// A bare name: as given, then `.exe`, then `.cmd` on Windows.
fn lookup_windows(value: &str, env: &dyn RoleEnv) -> Option<PathBuf> {
    if env.platform() == Platform::Linux {
        return env.find_on_path(std::ffi::OsStr::new(value));
    }
    let mut candidates = vec![OsString::from(value)];
    if Path::new(value).extension().is_none() {
        candidates.push(OsString::from(format!("{value}.exe")));
        candidates.push(OsString::from(format!("{value}.cmd")));
    }
    for candidate in candidates {
        if let Some(found) = env.find_on_path(&candidate) {
            return Some(map_code_cmd(found, env));
        }
    }
    None
}

/// `...\bin\code.cmd` maps to `...\Code.exe` when that file sits beside `bin`.
fn map_code_cmd(found: PathBuf, env: &dyn RoleEnv) -> PathBuf {
    let text = found.to_string_lossy();
    let normalized = text.replace('\\', "/");
    let lower = normalized.to_ascii_lowercase();
    if !lower.ends_with("/bin/code.cmd") {
        return found;
    }
    let marker = normalized.len() - "/bin/code.cmd".len();
    let separator = if text.contains('\\') { '\\' } else { '/' };
    let exe = PathBuf::from(format!("{}{separator}Code.exe", &text[..marker]));
    if env.is_file(&exe) { exe } else { found }
}

/// The real environment: the setting, the process variables and a cached PATH.
pub struct SystemRoleEnv {
    setting: Mutex<Option<String>>,
    cache: Mutex<HashMap<OsString, Option<PathBuf>>>,
}

impl SystemRoleEnv {
    /// Builds one from the current Settings value.
    #[must_use]
    pub fn new(editor: Option<String>) -> Self {
        Self {
            setting: Mutex::new(editor),
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// Replaces the setting; the PATH cache is kept (Requirement 50.5).
    pub fn set_setting(&self, editor: Option<String>) {
        *self
            .setting
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = editor;
    }
}

impl RoleEnv for SystemRoleEnv {
    fn setting(&self, role: Role) -> Option<String> {
        match role {
            Role::Editor => self
                .setting
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
        }
    }

    fn var(&self, name: &str) -> Option<OsString> {
        std::env::var_os(name)
    }

    fn platform(&self) -> Platform {
        if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Linux
        }
    }

    fn find_on_path(&self, name: &std::ffi::OsStr) -> Option<PathBuf> {
        if let Some(found) = self
            .cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(name)
        {
            return found.clone();
        }
        let found = std::env::var_os("PATH").and_then(|path| {
            std::env::split_paths(&path)
                .map(|directory| directory.join(name))
                .find(|candidate| candidate.is_file())
        });
        self.cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(name.to_os_string(), found.clone());
        found
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn update_setting(&self, editor: Option<String>) {
        self.set_setting(editor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    struct FakeEnv {
        setting: Option<String>,
        visual: Option<OsString>,
        editor: Option<OsString>,
        platform: Platform,
        path: HashMap<OsString, PathBuf>,
        files: Vec<PathBuf>,
    }

    impl FakeEnv {
        fn linux() -> Self {
            Self {
                setting: None,
                visual: None,
                editor: None,
                platform: Platform::Linux,
                path: HashMap::new(),
                files: Vec::new(),
            }
        }

        fn windows() -> Self {
            Self {
                platform: Platform::Windows,
                ..Self::linux()
            }
        }

        fn with_path(mut self, name: &str, path: &str) -> Self {
            self.path.insert(OsString::from(name), PathBuf::from(path));
            self
        }

        fn with_file(mut self, path: &str) -> Self {
            self.files.push(PathBuf::from(path));
            self
        }
    }

    impl RoleEnv for FakeEnv {
        fn setting(&self, _role: Role) -> Option<String> {
            self.setting.clone()
        }

        fn var(&self, name: &str) -> Option<OsString> {
            match name {
                "VISUAL" => self.visual.clone(),
                "EDITOR" => self.editor.clone(),
                _ => None,
            }
        }

        fn platform(&self) -> Platform {
            self.platform
        }

        fn find_on_path(&self, name: &std::ffi::OsStr) -> Option<PathBuf> {
            self.path.get(name).cloned()
        }

        fn is_file(&self, path: &Path) -> bool {
            self.files.iter().any(|file| file == path)
        }
    }

    struct OneArgument {
        calls: Mutex<Vec<(PathBuf, OsString)>>,
    }

    impl Launcher for OneArgument {
        fn start(&self, program: &Path, argument: &std::ffi::OsStr) -> Result<(), LaunchError> {
            self.calls
                .lock()
                .unwrap()
                .push((program.to_path_buf(), argument.to_os_string()));
            Ok(())
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(200))]

        /// Property 36: the launch path carries exactly one argument, which
        /// is the entry's path, whatever bytes it contains.
        #[test]
        fn the_launch_path_carries_one_exact_argument(
            suffix in "[a-zA-Z0-9 ._&|;$%^\"'\\\\/]{0,64}",
        ) {
            let path = PathBuf::from(format!("/tmp/{suffix}"));
            let argument = native_argument(&path);
            prop_assert_eq!(&argument, path.as_os_str());
            let launcher = OneArgument { calls: Mutex::new(Vec::new()) };
            launcher.start(Path::new("/usr/bin/editor"), &argument).unwrap();
            let calls = launcher.calls.lock().unwrap();
            prop_assert_eq!(calls.len(), 1);
            prop_assert_eq!(&calls[0].0, Path::new("/usr/bin/editor"));
            prop_assert_eq!(&calls[0].1, path.as_os_str());
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        /// Property 37: resolution is deterministic, returns at most one
        /// application, and a resolved setting is always source Setting.
        #[test]
        fn resolution_follows_the_fixed_order(
            setting in proptest::option::of("[a-z]{1,8}"),
            has_zed in any::<bool>(),
            has_subl in any::<bool>(),
        ) {
            let mut env = FakeEnv::linux();
            if has_zed { env = env.with_path("zed", "/usr/bin/zed"); }
            if has_subl { env = env.with_path("subl", "/usr/bin/subl"); }
            if let Some(setting) = &setting {
                env = env.with_path(setting, &format!("/usr/bin/{setting}"));
            }
            let env = FakeEnv { setting, ..env };
            let first = resolve(Role::Editor, &env);
            let second = resolve(Role::Editor, &env);
            prop_assert_eq!(&first, &second);
            if let Some(app) = &first
                && env.setting.is_some()
            {
                prop_assert_eq!(app.source, Resolution::Setting);
            }
        }
    }

    #[test]
    fn the_setting_wins_when_it_resolves() {
        let env = FakeEnv::linux()
            .with_path("zed", "/usr/bin/zed")
            .with_path("code", "/usr/bin/code");
        let env = FakeEnv {
            setting: Some("zed".to_owned()),
            ..env
        };
        let app = resolve(Role::Editor, &env).expect("an app");
        assert_eq!(app.program, PathBuf::from("/usr/bin/zed"));
        assert_eq!(app.source, Resolution::Setting);
        assert_eq!(app.display, "zed");
    }

    #[test]
    fn a_missing_setting_falls_through_to_visual_with_arguments() {
        let env = FakeEnv {
            visual: Some(OsString::from("zed --wait")),
            ..FakeEnv::linux().with_path("zed", "/usr/bin/zed")
        };
        let app = resolve(Role::Editor, &env).expect("an app");
        assert_eq!(app.source, Resolution::Visual);
    }

    #[test]
    fn a_terminal_visual_is_skipped_for_a_gui_editor() {
        let env = FakeEnv {
            visual: Some(OsString::from("vim")),
            editor: Some(OsString::from("gedit")),
            ..FakeEnv::linux().with_path("gedit", "/usr/bin/gedit")
        };
        let app = resolve(Role::Editor, &env).expect("an app");
        assert_eq!(app.program, PathBuf::from("/usr/bin/gedit"));
    }

    #[test]
    fn the_path_probe_prefers_zed_over_subl() {
        let env = FakeEnv::linux()
            .with_path("subl", "/usr/bin/subl")
            .with_path("zed", "/usr/bin/zed");
        let app = resolve(Role::Editor, &env).expect("an app");
        assert_eq!(app.program, PathBuf::from("/usr/bin/zed"));
        assert_eq!(app.source, Resolution::Path);
    }

    #[test]
    fn nothing_found_is_none() {
        assert_eq!(resolve(Role::Editor, &FakeEnv::linux()), None);
    }

    #[test]
    fn a_windows_code_cmd_maps_to_the_exe_beside_bin() {
        let env = FakeEnv::windows()
            .with_path("code.cmd", r"C:\Tools\VS Code\bin\code.cmd")
            .with_file(r"C:\Tools\VS Code\Code.exe");
        let app = resolve(Role::Editor, &env).expect("an app");
        assert_eq!(app.program, PathBuf::from(r"C:\Tools\VS Code\Code.exe"));
    }

    #[test]
    fn kiro_is_probed_on_both_hosts() {
        let env = FakeEnv::linux().with_path("kiro", "/usr/bin/kiro");
        let app = resolve(Role::Editor, &env).expect("a Linux app");
        assert_eq!(app.program, PathBuf::from("/usr/bin/kiro"));

        let env = FakeEnv::windows().with_path("kiro.exe", r"C:\Tools\Kiro\kiro.exe");
        let app = resolve(Role::Editor, &env).expect("a Windows app");
        assert_eq!(app.program, PathBuf::from(r"C:\Tools\Kiro\kiro.exe"));
    }

    #[test]
    fn zed_uses_its_windows_name_from_a_linux_setting() {
        let env = FakeEnv::windows().with_path("zed.exe", r"C:\Tools\Zed\zed.exe");
        let env = FakeEnv {
            setting: Some("zeditor".to_owned()),
            ..env
        };
        let app = resolve(Role::Editor, &env).expect("an app");
        assert_eq!(app.program, PathBuf::from(r"C:\Tools\Zed\zed.exe"));
        assert_eq!(app.source, Resolution::Setting);
    }

    #[test]
    fn an_absolute_setting_needs_to_be_a_file() {
        let env = FakeEnv {
            setting: Some(r"C:\Program Files\Zed\zed.exe".to_owned()),
            ..FakeEnv::windows()
        };
        assert_eq!(resolve(Role::Editor, &env), None);
        let env = FakeEnv {
            setting: Some(r"C:\Program Files\Zed\zed.exe".to_owned()),
            ..FakeEnv::windows().with_file(r"C:\Program Files\Zed\zed.exe")
        };
        let app = resolve(Role::Editor, &env).expect("an app");
        assert_eq!(app.source, Resolution::Setting);
    }
}
