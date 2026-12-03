//! The shell's display settings, stored per user (Requirement 23).
//!
//! `view-model` derives no serde traits and must stay dependency-free, so the
//! shell keeps mirror enums and converts at this boundary
//! (Requirement 23.8).

use serde::{Deserialize, Serialize};
use view_host::{DisplaySettings, SidebarWidth};

use crate::assistant::settings::AssistantSettings;
use view_model::palette::ThemeChoice;
use view_model::tokens::{Density, FontScale};

/// The display settings the Settings_File carries.
///
/// `#[serde(default)]` fills every missing field from [`Settings::default`]
/// and no `deny_unknown_fields` is set, so an unknown key is dropped and the
/// known keys are kept (Requirements 23.8, 23.10).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    /// The colour theme.
    pub theme: ThemeSetting,
    /// The font scale step: one of 90, 100, 110, 120, 130.
    pub font_scale: u8,
    /// The row density.
    pub density: DensitySetting,
    /// The sidebar width in pixels, clamped to 160..=360.
    pub sidebar_width: u16,
    /// Whether hidden entries are shown.
    pub show_hidden: bool,
    /// The assistant panel's open state and width.
    pub assistant: AssistantSettings,
    /// The application used for an Open_With_Action (Requirement 50.3).
    pub open_with: OpenWithSettings,
    /// Whether the last session's tabs reopen on the next start.
    pub reopen_tabs: bool,
    /// Whether the interface and the window use square corners.
    pub square_corners: bool,
    /// The open tabs' folders, kept only while `reopen_tabs` is on.
    pub tabs: Vec<String>,
    /// The index of the open tab among `tabs`.
    pub active_tab: usize,
    /// Table column widths the person dragged, keyed by field.
    pub column_widths: std::collections::BTreeMap<String, u16>,
    /// The view chosen for a folder, keyed by its display path.
    pub folder_views: std::collections::BTreeMap<String, String>,
    /// The interface's font family.
    pub font_family: String,
}

/// The `[open_with]` table. The Settings screen field belongs to the settings
/// story; until it ships the key is edited by hand.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct OpenWithSettings {
    /// The editor's program name or absolute path.
    pub editor: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeSetting::default(),
            font_scale: FontScale::DEFAULT.percent(),
            density: DensitySetting::default(),
            sidebar_width: SidebarWidth::DEFAULT,
            show_hidden: false,
            assistant: AssistantSettings::default(),
            open_with: OpenWithSettings::default(),
            reopen_tabs: false,
            square_corners: false,
            tabs: Vec::new(),
            active_tab: 0,
            column_widths: std::collections::BTreeMap::new(),
            folder_views: std::collections::BTreeMap::new(),
            font_family: crate::fonts::DEFAULT.to_owned(),
        }
    }
}

impl Settings {
    /// The Settings with every value one the settings types accept
    /// (Requirement 23.8).
    #[must_use]
    pub fn sanitised(mut self) -> Self {
        self.font_scale = nearest_step(self.font_scale);
        self.sidebar_width = SidebarWidth::clamped(self.sidebar_width).px();
        for width in self.column_widths.values_mut() {
            *width = (*width).clamp(60, 2_000);
        }
        self.font_family = self.font_family.trim().to_owned();
        if self.font_family.is_empty()
            || self.font_family.len() > 128
            || self.font_family.chars().any(char::is_control)
        {
            self.font_family = crate::fonts::DEFAULT.to_owned();
        }
        self.folder_views.retain(|path, view| {
            !path.is_empty()
                && path.len() <= 4_096
                && !view.is_empty()
                && view.len() <= 256
                && !path.chars().any(char::is_control)
                && !view.chars().any(char::is_control)
        });
        self.assistant = self.assistant.sanitised();
        self.open_with.editor = self.open_with.editor.and_then(|editor| {
            let editor = editor.trim();
            if editor.is_empty() || editor.len() > 1_024 || editor.chars().any(char::is_control) {
                eprintln!("morph: open_with.editor was cleared; it is 1 to 1,024 printable bytes");
                None
            } else {
                Some(editor.to_owned())
            }
        });
        self
    }

    /// The frame's display settings.
    #[must_use]
    pub fn display(&self) -> DisplaySettings {
        DisplaySettings {
            theme: ThemeChoice::from(self.theme),
            font_scale: FontScale::new(self.font_scale).unwrap_or(FontScale::DEFAULT),
            density: Density::from(self.density),
            sidebar_width: SidebarWidth::clamped(self.sidebar_width),
            show_hidden: self.show_hidden,
            reopen_tabs: self.reopen_tabs,
            square_corners: self.square_corners,
            font_family: intern_font(&self.font_family),
            editor: intern_font(self.open_with.editor.as_deref().unwrap_or("")),
        }
    }

    /// Returns the Settings that describe `display`, keeping `show_hidden` as
    /// the caller stores it.
    ///
    /// The assistant table is not part of [`DisplaySettings`], so it takes its
    /// default and the caller carries the stored table across.
    #[must_use]
    pub fn from_display(display: &DisplaySettings, show_hidden: bool) -> Self {
        Self {
            theme: ThemeSetting::from(display.theme),
            font_scale: display.font_scale.percent(),
            density: DensitySetting::from(display.density),
            sidebar_width: display.sidebar_width.px(),
            show_hidden,
            assistant: AssistantSettings::default(),
            open_with: OpenWithSettings {
                editor: (!display.editor.is_empty()).then(|| display.editor.to_owned()),
            },
            reopen_tabs: display.reopen_tabs,
            square_corners: display.square_corners,
            tabs: Vec::new(),
            active_tab: 0,
            column_widths: std::collections::BTreeMap::new(),
            folder_views: std::collections::BTreeMap::new(),
            font_family: display.font_family.to_owned(),
        }
    }
}

/// Interns a font family name for the `&'static str` in `DisplaySettings`.
fn intern_font(name: &str) -> &'static str {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};

    static CACHE: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashSet::new()));
    let mut cache = cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(existing) = cache.get(name) {
        return existing;
    }
    let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
    cache.insert(leaked);
    leaked
}

/// The nearest of [`FontScale::STEPS`] to `percent`.
fn nearest_step(percent: u8) -> u8 {
    FontScale::STEPS
        .into_iter()
        .min_by_key(|step| step.abs_diff(percent))
        .unwrap_or(FontScale::DEFAULT.percent())
}

/// A serde mirror of [`ThemeChoice`].
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeSetting {
    /// Follow the operating system.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

impl From<ThemeSetting> for ThemeChoice {
    fn from(setting: ThemeSetting) -> Self {
        match setting {
            ThemeSetting::System => Self::System,
            ThemeSetting::Light => Self::Light,
            ThemeSetting::Dark => Self::Dark,
        }
    }
}

impl From<ThemeChoice> for ThemeSetting {
    fn from(choice: ThemeChoice) -> Self {
        match choice {
            ThemeChoice::System => Self::System,
            ThemeChoice::Light => Self::Light,
            ThemeChoice::Dark => Self::Dark,
        }
    }
}

/// A serde mirror of [`Density`].
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DensitySetting {
    /// 24 px rows.
    Compact,
    /// 32 px rows.
    #[default]
    Comfortable,
}

impl From<DensitySetting> for Density {
    fn from(setting: DensitySetting) -> Self {
        match setting {
            DensitySetting::Compact => Self::Compact,
            DensitySetting::Comfortable => Self::Comfortable,
        }
    }
}

impl From<Density> for DensitySetting {
    fn from(density: Density) -> Self {
        match density {
            Density::Compact => Self::Compact,
            Density::Comfortable => Self::Comfortable,
        }
    }
}

/// Parses one Settings_File (Requirement 23.9).
///
/// The result is already sanitised, so an out-of-range value never reaches the
/// frame or a later write.
///
/// # Errors
///
/// Returns the TOML error when the file does not parse.
pub fn parse(text: &str) -> Result<Settings, toml::de::Error> {
    toml::from_str::<Settings>(text).map(Settings::sanitised)
}

/// Prints one Settings_File (Requirement 23.9).
///
/// Only accepted values are emitted, because [`Settings::sanitised`] ran on
/// every value that reached this function.
#[must_use]
pub fn print(settings: &Settings) -> String {
    toml::to_string(&settings.clone().sanitised()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn theme() -> impl Strategy<Value = ThemeSetting> {
        prop_oneof![
            Just(ThemeSetting::System),
            Just(ThemeSetting::Light),
            Just(ThemeSetting::Dark),
        ]
    }

    fn density() -> impl Strategy<Value = DensitySetting> {
        prop_oneof![
            Just(DensitySetting::Compact),
            Just(DensitySetting::Comfortable)
        ]
    }

    fn connection() -> impl Strategy<Value = crate::assistant::settings::ConnectionSetting> {
        use crate::assistant::settings::{ConnectionSetting, id_text};
        (
            any::<[u8; 16]>(),
            "[A-Za-z ]{1,20}",
            prop::sample::select(view_model::assistant::Provider::ALL.to_vec()),
            prop_oneof![
                Just(String::new()),
                Just("https://api.example.test/v1".to_owned()),
                Just("not a url".to_owned()),
            ],
            "[a-z0-9.-]{1,20}",
        )
            .prop_map(
                |(id, label, provider, base_url, model_id)| ConnectionSetting {
                    id: id_text(view_model::assistant::ConnectionId::from_bytes(id)),
                    label,
                    provider: provider.id().to_owned(),
                    base_url,
                    model_id,
                    ..ConnectionSetting::default()
                },
            )
    }

    /// A byte that is legal inside one path component on both hosts.
    fn component() -> impl Strategy<Value = Vec<u8>> {
        prop::collection::vec(
            any::<u8>().prop_filter("a legal name byte", |byte| {
                *byte != 0 && *byte != b'/' && *byte != b'\\' && *byte != b':'
            }),
            1..6,
        )
    }

    /// The native OS string of a byte sequence, one unit per byte on Windows so
    /// the generator needs no second shape.
    fn os_string(bytes: &[u8]) -> std::ffi::OsString {
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            std::ffi::OsString::from_wide(
                &bytes
                    .iter()
                    .map(|byte| u16::from(*byte))
                    .collect::<Vec<_>>(),
            )
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::ffi::OsStringExt;
            std::ffi::OsString::from_vec(bytes.to_vec())
        }
    }

    /// The absolute root of this host.
    fn root() -> std::path::PathBuf {
        #[cfg(windows)]
        {
            std::path::PathBuf::from("C:\\")
        }
        #[cfg(not(windows))]
        {
            std::path::PathBuf::from("/")
        }
    }

    fn folder_grant() -> impl Strategy<Value = crate::assistant::settings::FolderGrantSetting> {
        prop::collection::vec(component(), 0..4).prop_map(|parts| {
            let mut path = root();
            for part in parts {
                path.push(os_string(&part));
            }
            let vpath = agent_path(&path);
            crate::assistant::settings::FolderGrantSetting::from_grant(
                view_model::assistant::Capability::ModifyFiles,
                &vpath,
            )
        })
    }

    fn agent_path(path: &std::path::Path) -> engine_core::VfsPath {
        engine_core::VfsPath::new(engine_core::ProviderId::new("local"), path)
            .expect("an absolute path")
    }

    fn assistant() -> impl Strategy<Value = AssistantSettings> {
        (
            any::<bool>(),
            any::<u16>(),
            prop::collection::vec(connection(), 0..6),
            any::<Option<[u8; 16]>>(),
            prop::collection::vec(folder_grant(), 0..4),
        )
            .prop_map(|(open, width, connections, active, folder_grants)| {
                AssistantSettings {
                    open,
                    width,
                    connections,
                    active_connection: active.map(|id| {
                        crate::assistant::settings::id_text(
                            view_model::assistant::ConnectionId::from_bytes(id),
                        )
                    }),
                    folder_grants,
                }
            })
    }

    fn any_settings() -> impl Strategy<Value = Settings> {
        (
            theme(),
            0u8..=255,
            density(),
            0u16..=1000,
            any::<bool>(),
            assistant(),
        )
            .prop_map(
                |(theme, font_scale, density, sidebar_width, show_hidden, assistant)| Settings {
                    theme,
                    font_scale,
                    density,
                    sidebar_width,
                    show_hidden,
                    assistant,
                    open_with: OpenWithSettings::default(),
                    ..Settings::default()
                },
            )
    }

    // Feature: app-shell, Property 12: Settings round trip and unknown-key tolerance
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn the_printed_file_reparses_to_an_equal_value(settings in any_settings()) {
            let accepted = settings.clone().sanitised();
            let text = print(&settings);
            let parsed = parse(&text).expect("the printed file parses");
            prop_assert_eq!(parsed.clone(), accepted.clone());
            prop_assert_eq!(print(&parsed), text);
        }

        #[test]
        fn unknown_keys_are_dropped_and_known_keys_kept(
            settings in any_settings(),
            key in "[a-z]{1,8}",
            value in 0u32..1000,
        ) {
            let clean = print(&settings);
            // The probe goes in the top-level region, before any table, and its
            // name is prefixed so it cannot collide with a known field or with
            // a key of the last `[[assistant.connections]]` row. Appending a
            // bare key would land inside that row and could duplicate its `id`.
            let probe = format!("unused_{key} = {value}\n");
            // The first table header is the first `[` that opens a line. A
            // top-level array value, such as the open tabs, also holds
            // brackets, so searching for `[` alone could split a value.
            let marker = clean.find("\n[").map_or(clean.len(), |index| index + 1);
            let extended = format!("{}{probe}{}", &clean[..marker], &clean[marker..]);
            prop_assert_eq!(parse(&extended).expect("still parses"), parse(&clean).expect("parses"));
        }

        #[test]
        fn every_read_value_is_one_the_types_accept(settings in any_settings()) {
            let parsed = parse(&print(&settings)).expect("parses");
            prop_assert!(FontScale::new(parsed.font_scale).is_some());
            prop_assert!((SidebarWidth::MIN..=SidebarWidth::MAX).contains(&parsed.sidebar_width));
            prop_assert!(
                (AssistantSettings::MIN..=AssistantSettings::MAX).contains(&parsed.assistant.width)
            );
        }
    }

    // Feature: ai-panel, Property 44: Assistant settings round trip with safe defaults
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn assistant_settings_round_trip_with_safe_defaults(
            open in any::<bool>(),
            width in any::<u16>(),
            connections in prop::collection::vec(connection(), 0..5),
            active in any::<Option<[u8; 16]>>(),
            grants in prop::collection::vec(folder_grant(), 0..4),
        ) {
            let settings = Settings {
                assistant: AssistantSettings {
                    open,
                    width,
                    connections,
                    active_connection: active.map(|id| {
                        crate::assistant::settings::id_text(
                            view_model::assistant::ConnectionId::from_bytes(id),
                        )
                    }),
                    folder_grants: grants.clone(),
                },
                ..Settings::default()
            };
            let accepted = settings.clone().sanitised();
            let parsed = parse(&print(&settings)).expect("the printed file parses");

            prop_assert_eq!(parsed.assistant.open, open);
            prop_assert_eq!(parsed.assistant.width, width.clamp(AssistantSettings::MIN, AssistantSettings::MAX));
            prop_assert_eq!(
                parsed.assistant.connections.len(),
                settings.assistant.connections.len()
            );
            if let Some(active) = &parsed.assistant.active_connection {
                prop_assert!(
                    parsed
                        .assistant
                        .connections
                        .iter()
                        .any(|row| &row.id == active)
                );
            }
            // A Folder_Grant keeps its exact native path through the file.
            prop_assert_eq!(&parsed.assistant.folder_grants, &grants);
            for grant in &parsed.assistant.folder_grants {
                prop_assert!(grant.usable(), "a grant this host wrote must be usable");
                let restored = grant.grant().expect("a usable grant");
                prop_assert_eq!(restored.capability, view_model::assistant::Capability::ModifyFiles);
            }
            prop_assert_eq!(parsed.clone(), accepted);
            prop_assert_eq!(print(&parsed), print(&settings));
        }
    }

    #[test]
    fn a_missing_assistant_table_takes_the_defaults() {
        let settings = parse("theme = \"dark\"\n").expect("parses");
        assert_eq!(settings.assistant, AssistantSettings::default());
        assert!(!settings.assistant.open);
        assert_eq!(
            settings.assistant.width,
            view_host::frame::assistant::PANEL_DEFAULT_WIDTH
        );
    }

    #[test]
    fn unknown_assistant_keys_are_ignored() {
        let text = "[assistant]\nopen = true\nwidth = 420\nfuture_key = \"x\"\n";
        let settings = parse(text).expect("parses");
        assert!(settings.assistant.open);
        assert_eq!(settings.assistant.width, 420);
    }

    #[test]
    fn the_open_with_editor_is_trimmed_and_control_characters_clear_it() {
        let settings = Settings {
            open_with: OpenWithSettings {
                editor: Some("  zed  ".to_owned()),
            },
            ..Settings::default()
        }
        .sanitised();
        assert_eq!(settings.open_with.editor.as_deref(), Some("zed"));

        for bad in ["", "   ", "ze\nd", "ze\u{0}d"] {
            let settings = Settings {
                open_with: OpenWithSettings {
                    editor: Some(bad.to_owned()),
                },
                ..Settings::default()
            }
            .sanitised();
            assert_eq!(settings.open_with.editor, None, "{bad:?}");
        }
    }

    #[test]
    fn an_out_of_range_font_scale_is_clamped_to_a_step() {
        let settings = Settings {
            font_scale: 123,
            ..Settings::default()
        }
        .sanitised();
        assert_eq!(settings.font_scale, 120);
    }
}
