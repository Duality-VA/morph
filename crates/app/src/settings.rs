//! The shell's display settings, stored per user (Requirement 23).
//!
//! `view-model` derives no serde traits and must stay dependency-free, so the
//! shell keeps mirror enums and converts at this boundary
//! (Requirement 23.8).

use serde::{Deserialize, Serialize};
use view_host::{DisplaySettings, SidebarWidth};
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
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeSetting::default(),
            font_scale: FontScale::DEFAULT.percent(),
            density: DensitySetting::default(),
            sidebar_width: SidebarWidth::DEFAULT,
            show_hidden: false,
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
        }
    }

    /// Returns the Settings that describe `display`, keeping `show_hidden` as
    /// the caller stores it.
    #[must_use]
    pub fn from_display(display: &DisplaySettings, show_hidden: bool) -> Self {
        Self {
            theme: ThemeSetting::from(display.theme),
            font_scale: display.font_scale.percent(),
            density: DensitySetting::from(display.density),
            sidebar_width: display.sidebar_width.px(),
            show_hidden,
        }
    }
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

    fn any_settings() -> impl Strategy<Value = Settings> {
        (theme(), 0u8..=255, density(), 0u16..=1000, any::<bool>()).prop_map(
            |(theme, font_scale, density, sidebar_width, show_hidden)| Settings {
                theme,
                font_scale,
                density,
                sidebar_width,
                show_hidden,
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
            let extended = format!("{clean}{key} = {value}\n");
            prop_assert_eq!(parse(&extended).expect("still parses"), parse(&clean).expect("parses"));
        }

        #[test]
        fn every_read_value_is_one_the_types_accept(settings in any_settings()) {
            let parsed = parse(&print(&settings)).expect("parses");
            prop_assert!(FontScale::new(parsed.font_scale).is_some());
            prop_assert!((SidebarWidth::MIN..=SidebarWidth::MAX).contains(&parsed.sidebar_width));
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
