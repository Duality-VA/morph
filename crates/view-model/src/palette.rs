//! Light and dark palettes, theme files and theme resolution.

use crate::tokens::{ColorToken, Rgb};

/// One complete set of the thirteen colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    colors: [Rgb; 13],
}

impl Palette {
    /// Returns the colour assigned to `token`.
    pub const fn get(&self, token: ColorToken) -> Rgb {
        self.colors[token as usize]
    }

    /// Parses the theme file format. Every colour must be present, no unknown key
    /// is allowed, `schema` must be `1`, and colours must be `#RRGGBB`.
    pub fn from_toml(text: &str) -> Result<Self, ThemeError> {
        let table: toml::Table = toml::from_str(text).map_err(|error| ThemeError::Syntax {
            message: error.to_string(),
        })?;

        for key in table.keys() {
            if !matches!(key.as_str(), "schema" | "mode" | "colors") {
                return Err(ThemeError::UnknownKey { key: key.clone() });
            }
        }

        let schema = table.get("schema");
        if schema.and_then(toml::Value::as_integer) != Some(1) {
            return Err(ThemeError::Schema {
                found: schema.map_or_else(|| "missing".to_owned(), value_text),
            });
        }

        match table.get("mode").and_then(toml::Value::as_str) {
            Some("light") | Some("dark") => {}
            Some(other) => {
                return Err(ThemeError::Mode {
                    found: other.to_owned(),
                });
            }
            None => {
                return Err(ThemeError::Mode {
                    found: "missing".to_owned(),
                });
            }
        }

        let colors = table.get("colors").and_then(toml::Value::as_table).ok_or(
            ThemeError::MissingColor {
                key: ColorToken::Background.as_str(),
            },
        )?;

        for key in colors.keys() {
            if !ColorToken::ALL
                .iter()
                .any(|token| token.as_str() == key.as_str())
            {
                return Err(ThemeError::UnknownKey { key: key.clone() });
            }
        }

        let mut parsed = [Rgb { r: 0, g: 0, b: 0 }; 13];
        for token in ColorToken::ALL {
            let key = token.as_str();
            let value = colors.get(key).ok_or(ThemeError::MissingColor { key })?;
            let text = value.as_str().ok_or_else(|| ThemeError::InvalidColor {
                key: key.to_owned(),
                found: value_text(value),
            })?;
            parsed[token as usize] =
                Rgb::from_hex(text).ok_or_else(|| ThemeError::InvalidColor {
                    key: key.to_owned(),
                    found: text.to_owned(),
                })?;
        }

        Ok(Self { colors: parsed })
    }

    /// Prints the theme file format, with keys in [`ColorToken::ALL`] order.
    pub fn to_toml(&self, mode: ThemeMode) -> String {
        let mut text = format!(
            "# Morph {} palette. Every key is required; values are #RRGGBB.\n\
             schema = 1\n\
             mode = \"{}\"\n\n\
             [colors]\n",
            mode.as_str(),
            mode.as_str()
        );

        for token in ColorToken::ALL {
            text.push_str(&format!(
                "{} = \"{}\"\n",
                token.as_str(),
                self.get(token).to_hex()
            ));
        }

        text
    }
}

fn value_text(value: &toml::Value) -> String {
    match value {
        toml::Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// The resolved light or dark mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeMode {
    /// The light palette.
    Light,
    /// The dark palette.
    Dark,
}

impl ThemeMode {
    /// The mode's theme-file spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

/// The user's theme setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeChoice {
    /// Follow the operating system.
    System,
    /// Always use the light palette.
    Light,
    /// Always use the dark palette.
    Dark,
}

impl ThemeChoice {
    /// Resolves the setting against the platform's reported mode.
    pub const fn resolve(self, system: SystemMode) -> ThemeMode {
        match (self, system) {
            (Self::Light, _) => ThemeMode::Light,
            (Self::Dark, _) => ThemeMode::Dark,
            (Self::System, SystemMode::Dark) => ThemeMode::Dark,
            (Self::System, SystemMode::Light | SystemMode::Unknown) => ThemeMode::Light,
        }
    }
}

/// What the platform reported about its theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemMode {
    /// The platform prefers a light theme.
    Light,
    /// The platform prefers a dark theme.
    Dark,
    /// The platform has no preference, or detection is unavailable.
    Unknown,
}

/// A theme file that could not be parsed.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ThemeError {
    /// The file is not valid TOML.
    #[error("theme file is not valid TOML: {message}")]
    Syntax {
        /// The parser's message.
        message: String,
    },
    /// The file declares a schema other than `1`.
    #[error("theme file has schema {found}, expected 1")]
    Schema {
        /// The value that was found.
        found: String,
    },
    /// The file declares a mode other than `light` or `dark`.
    #[error("theme file declares mode {found:?}, expected \"light\" or \"dark\"")]
    Mode {
        /// The value that was found.
        found: String,
    },
    /// A required colour is absent.
    #[error("theme file is missing colour `{key}`")]
    MissingColor {
        /// The missing colour's theme-file key.
        key: &'static str,
    },
    /// The file contains a key that the format does not define.
    #[error("theme file has unknown key `{key}`")]
    UnknownKey {
        /// The unknown key.
        key: String,
    },
    /// A colour value is not `#RRGGBB`.
    #[error("colour `{key}` must be \"#RRGGBB\", found {found:?}")]
    InvalidColor {
        /// The colour's theme-file key.
        key: String,
        /// The value that was found.
        found: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::contrast_ratio;
    use proptest::prelude::*;

    const LIGHT: &str = include_str!("../../../assets/themes/light.toml");
    const DARK: &str = include_str!("../../../assets/themes/dark.toml");

    fn rgb_strategy() -> impl Strategy<Value = Rgb> {
        (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(r, g, b)| Rgb { r, g, b })
    }

    fn palette_strategy() -> impl Strategy<Value = Palette> {
        proptest::collection::vec(rgb_strategy(), 13..=13).prop_map(|colors| {
            let mut parsed = [Rgb { r: 0, g: 0, b: 0 }; 13];
            parsed.copy_from_slice(&colors);
            Palette { colors: parsed }
        })
    }

    fn mode_strategy() -> impl Strategy<Value = ThemeMode> {
        prop_oneof![Just(ThemeMode::Light), Just(ThemeMode::Dark)]
    }

    fn token_strategy() -> impl Strategy<Value = ColorToken> {
        prop::sample::select(ColorToken::ALL.to_vec())
    }

    #[test]
    fn bundled_files_parse_to_the_design_palettes() {
        let light = Palette::from_toml(LIGHT).expect("light theme parses");
        let dark = Palette::from_toml(DARK).expect("dark theme parses");

        let expected = [
            (ColorToken::Background, "#FFFFFF", "#17191C"),
            (ColorToken::Surface, "#F5F6F8", "#1F2226"),
            (ColorToken::SurfaceAlt, "#E8EBEF", "#2B2F35"),
            (ColorToken::Border, "#D0D4DB", "#3A3F46"),
            (ColorToken::Text, "#1B1F24", "#E6E8EB"),
            (ColorToken::TextMuted, "#596170", "#A3AAB5"),
            (ColorToken::Accent, "#1F5FBF", "#6EA8FE"),
            (ColorToken::OnAccent, "#FFFFFF", "#0B1220"),
            (ColorToken::Selection, "#D3E3FA", "#1E3A5F"),
            (ColorToken::OnSelection, "#0B1F3F", "#E6EEF9"),
            (ColorToken::Danger, "#B42318", "#F97066"),
            (ColorToken::Warning, "#8A5300", "#F5B83D"),
            (ColorToken::Success, "#1A7431", "#47CD89"),
        ];

        for (token, light_hex, dark_hex) in expected {
            assert_eq!(light.get(token).to_hex(), light_hex, "{token:?} light");
            assert_eq!(dark.get(token).to_hex(), dark_hex, "{token:?} dark");
        }
    }

    #[test]
    fn theme_choice_resolves_all_nine_combinations() {
        let cases = [
            (ThemeChoice::Light, SystemMode::Light, ThemeMode::Light),
            (ThemeChoice::Light, SystemMode::Dark, ThemeMode::Light),
            (ThemeChoice::Light, SystemMode::Unknown, ThemeMode::Light),
            (ThemeChoice::Dark, SystemMode::Light, ThemeMode::Dark),
            (ThemeChoice::Dark, SystemMode::Dark, ThemeMode::Dark),
            (ThemeChoice::Dark, SystemMode::Unknown, ThemeMode::Dark),
            (ThemeChoice::System, SystemMode::Light, ThemeMode::Light),
            (ThemeChoice::System, SystemMode::Dark, ThemeMode::Dark),
            (ThemeChoice::System, SystemMode::Unknown, ThemeMode::Light),
        ];

        for (choice, system, expected) in cases {
            assert_eq!(choice.resolve(system), expected, "{choice:?} {system:?}");
        }
    }

    #[test]
    fn every_error_variant_is_reported() {
        let valid = Palette::from_toml(LIGHT).expect("light theme parses");
        let text = valid.to_toml(ThemeMode::Light);

        assert!(matches!(
            Palette::from_toml("schema = "),
            Err(ThemeError::Syntax { .. })
        ));
        assert_eq!(
            Palette::from_toml(&text.replace("schema = 1", "schema = 2")),
            Err(ThemeError::Schema {
                found: "2".to_owned()
            })
        );
        assert_eq!(
            Palette::from_toml(&text.replace("mode = \"light\"", "mode = \"sepia\"")),
            Err(ThemeError::Mode {
                found: "sepia".to_owned()
            })
        );
        assert_eq!(
            Palette::from_toml(&text.replace("background = \"#FFFFFF\"\n", "")),
            Err(ThemeError::MissingColor { key: "background" })
        );
        assert_eq!(
            Palette::from_toml(&text.replace("[colors]\n", "[colors]\nmystery = \"#000000\"\n")),
            Err(ThemeError::UnknownKey {
                key: "mystery".to_owned()
            })
        );
        assert_eq!(
            Palette::from_toml(&text.replace("background = \"#FFFFFF\"", "background = \"white\"")),
            Err(ThemeError::InvalidColor {
                key: "background".to_owned(),
                found: "white".to_owned()
            })
        );
    }

    #[test]
    fn bundled_palettes_meet_the_contrast_targets() {
        for (name, text) in [("light", LIGHT), ("dark", DARK)] {
            let palette = Palette::from_toml(text).expect("bundled theme parses");
            let text_tokens = [
                ColorToken::Text,
                ColorToken::TextMuted,
                ColorToken::Accent,
                ColorToken::Danger,
                ColorToken::Warning,
                ColorToken::Success,
            ];
            let fills = [
                ColorToken::Background,
                ColorToken::Surface,
                ColorToken::SurfaceAlt,
            ];

            for token in text_tokens {
                for fill in fills {
                    let ratio = contrast_ratio(palette.get(token), palette.get(fill));
                    assert!(
                        ratio >= 4.5,
                        "{name}: {token:?} on {fill:?} is {ratio:.2}:1"
                    );
                }
            }

            for (foreground, background, target) in [
                (ColorToken::OnAccent, ColorToken::Accent, 4.5),
                (ColorToken::OnSelection, ColorToken::Selection, 4.5),
                (ColorToken::Accent, ColorToken::Surface, 3.0),
                (ColorToken::Accent, ColorToken::Selection, 3.0),
                (ColorToken::TextMuted, ColorToken::Background, 3.0),
            ] {
                let ratio = contrast_ratio(palette.get(foreground), palette.get(background));
                assert!(
                    ratio >= target,
                    "{name}: {foreground:?} on {background:?} is {ratio:.2}:1"
                );
            }
        }
    }

    #[test]
    fn printed_mode_is_read_back() {
        let palette = Palette::from_toml(LIGHT).expect("light theme parses");
        let text = palette.to_toml(ThemeMode::Dark);

        assert!(text.contains("mode = \"dark\""));
        assert_eq!(Palette::from_toml(&text), Ok(palette));
    }

    // Feature: view-frame, Property 3: Palette round-trip
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn palette_round_trips_through_toml(
            palette in palette_strategy(),
            mode in mode_strategy(),
        ) {
            prop_assert_eq!(Palette::from_toml(&palette.to_toml(mode)), Ok(palette));
        }
    }

    // Feature: view-frame, Property 4: Palette error reporting
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn a_missing_colour_is_named(
            palette in palette_strategy(),
            mode in mode_strategy(),
            token in token_strategy(),
        ) {
            let text = palette.to_toml(mode);
            let prefix = format!("{} = ", token.as_str());
            let mutated = text
                .lines()
                .filter(|line| !line.starts_with(&prefix))
                .collect::<Vec<_>>()
                .join("\n");

            prop_assert_eq!(
                Palette::from_toml(&mutated),
                Err(ThemeError::MissingColor { key: token.as_str() })
            );
        }

        #[test]
        fn an_unknown_colour_is_named(
            palette in palette_strategy(),
            mode in mode_strategy(),
        ) {
            let text = palette.to_toml(mode).replace(
                "[colors]\n",
                "[colors]\nmystery = \"#000000\"\n",
            );

            prop_assert_eq!(
                Palette::from_toml(&text),
                Err(ThemeError::UnknownKey { key: "mystery".to_owned() })
            );
        }

        #[test]
        fn an_invalid_colour_is_named(
            palette in palette_strategy(),
            mode in mode_strategy(),
            token in token_strategy(),
        ) {
            let old = format!(
                "{} = \"{}\"",
                token.as_str(),
                palette.get(token).to_hex()
            );
            let text = palette
                .to_toml(mode)
                .replace(&old, &format!("{} = \"not-a-colour\"", token.as_str()));

            prop_assert_eq!(
                Palette::from_toml(&text),
                Err(ThemeError::InvalidColor {
                    key: token.as_str().to_owned(),
                    found: "not-a-colour".to_owned(),
                })
            );
        }
    }
}
