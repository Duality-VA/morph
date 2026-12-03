//! Design tokens and scales from `view.md` §3.1.

/// The thirteen semantic colours of `view.md` §3.1, in that order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ColorToken {
    /// The window background.
    Background,
    /// The frame's raised surfaces.
    Surface,
    /// A second surface tone, used for hover and alternate fills.
    SurfaceAlt,
    /// Borders and dividers.
    Border,
    /// Primary text and icons.
    Text,
    /// Secondary text and icons.
    TextMuted,
    /// The single interactive accent.
    Accent,
    /// Content drawn on top of `accent`.
    OnAccent,
    /// The fill of a selected row or control.
    Selection,
    /// Content drawn on top of `selection`.
    OnSelection,
    /// Destructive and error content.
    Danger,
    /// Warning content.
    Warning,
    /// Success content.
    Success,
}

impl ColorToken {
    /// Every token, in the order theme files use.
    pub const ALL: [Self; 13] = [
        Self::Background,
        Self::Surface,
        Self::SurfaceAlt,
        Self::Border,
        Self::Text,
        Self::TextMuted,
        Self::Accent,
        Self::OnAccent,
        Self::Selection,
        Self::OnSelection,
        Self::Danger,
        Self::Warning,
        Self::Success,
    ];

    /// The token's Lua spelling, for example `text_muted`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Background => "background",
            Self::Surface => "surface",
            Self::SurfaceAlt => "surface_alt",
            Self::Border => "border",
            Self::Text => "text",
            Self::TextMuted => "text_muted",
            Self::Accent => "accent",
            Self::OnAccent => "on_accent",
            Self::Selection => "selection",
            Self::OnSelection => "on_selection",
            Self::Danger => "danger",
            Self::Warning => "warning",
            Self::Success => "success",
        }
    }

    /// Parses the token's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "background" => Some(Self::Background),
            "surface" => Some(Self::Surface),
            "surface_alt" => Some(Self::SurfaceAlt),
            "border" => Some(Self::Border),
            "text" => Some(Self::Text),
            "text_muted" => Some(Self::TextMuted),
            "accent" => Some(Self::Accent),
            "on_accent" => Some(Self::OnAccent),
            "selection" => Some(Self::Selection),
            "on_selection" => Some(Self::OnSelection),
            "danger" => Some(Self::Danger),
            "warning" => Some(Self::Warning),
            "success" => Some(Self::Success),
            _ => None,
        }
    }
}

/// Plugin-facing text and icon tones; each maps to one [`ColorToken`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Tone {
    /// Primary content.
    Default,
    /// Secondary content.
    Muted,
    /// Interactive content.
    Accent,
    /// Destructive or error content.
    Danger,
    /// Warning content.
    Warning,
    /// Success content.
    Success,
}

impl Tone {
    /// Every tone.
    pub const ALL: [Self; 6] = [
        Self::Default,
        Self::Muted,
        Self::Accent,
        Self::Danger,
        Self::Warning,
        Self::Success,
    ];

    /// The tone's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Muted => "muted",
            Self::Accent => "accent",
            Self::Danger => "danger",
            Self::Warning => "warning",
            Self::Success => "success",
        }
    }

    /// Parses the tone's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "default" => Some(Self::Default),
            "muted" => Some(Self::Muted),
            "accent" => Some(Self::Accent),
            "danger" => Some(Self::Danger),
            "warning" => Some(Self::Warning),
            "success" => Some(Self::Success),
            _ => None,
        }
    }

    /// The colour token this tone draws with.
    pub const fn color(self) -> ColorToken {
        match self {
            Self::Default => ColorToken::Text,
            Self::Muted => ColorToken::TextMuted,
            Self::Accent => ColorToken::Accent,
            Self::Danger => ColorToken::Danger,
            Self::Warning => ColorToken::Warning,
            Self::Success => ColorToken::Success,
        }
    }
}

/// The fill of a `container` primitive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SurfaceTone {
    /// The normal surface.
    Surface,
    /// A raised surface.
    Raised,
    /// No fill.
    None,
    /// A card: the surface fill, a hairline border, the `md` radius and a
    /// soft shadow, so a panel reads as lifted off the view area.
    Card,
    /// A wash of the accent colour with an accent hairline.
    Accent,
    /// A wash of the success colour with a success hairline.
    Success,
    /// A wash of the warning colour with a warning hairline.
    Warning,
    /// A wash of the danger colour with a danger hairline.
    Danger,
}

impl SurfaceTone {
    /// Every surface tone.
    pub const ALL: [Self; 8] = [
        Self::Surface,
        Self::Raised,
        Self::None,
        Self::Card,
        Self::Accent,
        Self::Success,
        Self::Warning,
        Self::Danger,
    ];

    /// The tone's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Surface => "surface",
            Self::Raised => "raised",
            Self::None => "none",
            Self::Card => "card",
            Self::Accent => "accent",
            Self::Success => "success",
            Self::Warning => "warning",
            Self::Danger => "danger",
        }
    }

    /// Parses the tone's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "surface" => Some(Self::Surface),
            "raised" => Some(Self::Raised),
            "none" => Some(Self::None),
            "card" => Some(Self::Card),
            "accent" => Some(Self::Accent),
            "success" => Some(Self::Success),
            "warning" => Some(Self::Warning),
            "danger" => Some(Self::Danger),
            _ => None,
        }
    }

    /// The colour a tinted surface washes with, or `None` for a neutral one.
    pub const fn wash(self) -> Option<ColorToken> {
        match self {
            Self::Accent => Some(ColorToken::Accent),
            Self::Success => Some(ColorToken::Success),
            Self::Warning => Some(ColorToken::Warning),
            Self::Danger => Some(ColorToken::Danger),
            Self::Surface | Self::Raised | Self::None | Self::Card => None,
        }
    }
}

/// A text size token. Base sizes are logical pixels at 100 % font scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TextSize {
    /// 11 px at 100 %.
    Xs,
    /// 12 px at 100 %.
    Sm,
    /// 13 px at 100 %.
    Md,
    /// 15 px at 100 %.
    Lg,
    /// 18 px at 100 %.
    Xl,
    /// 22 px at 100 %: a view's title.
    Xxl,
}

impl TextSize {
    /// Every text size.
    pub const ALL: [Self; 6] = [Self::Xs, Self::Sm, Self::Md, Self::Lg, Self::Xl, Self::Xxl];

    /// The size's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Xs => "xs",
            Self::Sm => "sm",
            Self::Md => "md",
            Self::Lg => "lg",
            Self::Xl => "xl",
            Self::Xxl => "xxl",
        }
    }

    /// Parses the size's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "xs" => Some(Self::Xs),
            "sm" => Some(Self::Sm),
            "md" => Some(Self::Md),
            "lg" => Some(Self::Lg),
            "xl" => Some(Self::Xl),
            "xxl" => Some(Self::Xxl),
            _ => None,
        }
    }

    /// The base size in logical pixels at 100 %.
    pub const fn base_px(self) -> u16 {
        match self {
            Self::Xs => 11,
            Self::Sm => 12,
            Self::Md => 13,
            Self::Lg => 15,
            Self::Xl => 18,
            Self::Xxl => 22,
        }
    }
}

/// A font weight token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Weight {
    /// Regular weight.
    Regular,
    /// Bold weight.
    Bold,
}

impl Weight {
    /// Every weight.
    pub const ALL: [Self; 2] = [Self::Regular, Self::Bold];

    /// The weight's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Regular => "regular",
            Self::Bold => "bold",
        }
    }

    /// Parses the weight's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "regular" => Some(Self::Regular),
            "bold" => Some(Self::Bold),
            _ => None,
        }
    }
}

/// A spacing token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Space {
    /// 4 px.
    Xs,
    /// 8 px.
    Sm,
    /// 12 px.
    Md,
    /// 16 px.
    Lg,
    /// 24 px.
    Xl,
}

impl Space {
    /// Every spacing token.
    pub const ALL: [Self; 5] = [Self::Xs, Self::Sm, Self::Md, Self::Lg, Self::Xl];

    /// The token's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Xs => "xs",
            Self::Sm => "sm",
            Self::Md => "md",
            Self::Lg => "lg",
            Self::Xl => "xl",
        }
    }

    /// Parses the token's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "xs" => Some(Self::Xs),
            "sm" => Some(Self::Sm),
            "md" => Some(Self::Md),
            "lg" => Some(Self::Lg),
            "xl" => Some(Self::Xl),
            _ => None,
        }
    }
}

/// A corner radius token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Radius {
    /// 4 px.
    Sm,
    /// 6 px.
    Md,
}

impl Radius {
    /// Every radius token.
    pub const ALL: [Self; 2] = [Self::Sm, Self::Md];

    /// The token's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sm => "sm",
            Self::Md => "md",
        }
    }

    /// Parses the token's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "sm" => Some(Self::Sm),
            "md" => Some(Self::Md),
            _ => None,
        }
    }
}

/// A row-density token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Density {
    /// 24 px rows.
    Compact,
    /// 32 px rows.
    Comfortable,
}

impl Density {
    /// Every density token.
    pub const ALL: [Self; 2] = [Self::Compact, Self::Comfortable];

    /// The token's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Comfortable => "comfortable",
        }
    }

    /// Parses the token's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "compact" => Some(Self::Compact),
            "comfortable" => Some(Self::Comfortable),
            _ => None,
        }
    }
}

/// A font-scale percentage, one of 90, 100, 110, 120 or 130.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontScale(u8);

impl FontScale {
    /// The five accepted percentages.
    pub const STEPS: [u8; 5] = [90, 100, 110, 120, 130];

    /// The default of 100 %.
    pub const DEFAULT: FontScale = FontScale(100);

    /// Returns `Some` exactly when `percent` is one of [`Self::STEPS`].
    pub const fn new(percent: u8) -> Option<Self> {
        match percent {
            90 | 100 | 110 | 120 | 130 => Some(Self(percent)),
            _ => None,
        }
    }

    /// The stored percentage.
    pub const fn percent(self) -> u8 {
        self.0
    }

    /// The next larger step, saturating at 130 %.
    pub const fn step_up(self) -> Self {
        match self.0 {
            90 => Self(100),
            100 => Self(110),
            110 => Self(120),
            120 | 130 => Self(130),
            _ => self,
        }
    }

    /// The next smaller step, saturating at 90 %.
    pub const fn step_down(self) -> Self {
        match self.0 {
            130 => Self(120),
            120 => Self(110),
            110 => Self(100),
            90 | 100 => Self(90),
            _ => self,
        }
    }
}

impl Default for FontScale {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Text height in logical pixels: round-half-up(base × percent / 100).
pub const fn text_px(size: TextSize, scale: FontScale) -> u16 {
    (size.base_px() * scale.percent() as u16 + 50) / 100
}

/// A spacing token's size in logical pixels.
pub const fn space_px(space: Space) -> u16 {
    match space {
        Space::Xs => 4,
        Space::Sm => 8,
        Space::Md => 12,
        Space::Lg => 16,
        Space::Xl => 24,
    }
}

/// A radius token's size in logical pixels.
pub const fn radius_px(radius: Radius) -> u16 {
    match radius {
        Radius::Sm => 4,
        Radius::Md => 6,
    }
}

/// A density token's row height in logical pixels.
pub const fn row_height_px(density: Density) -> u16 {
    match density {
        Density::Compact => 24,
        Density::Comfortable => 32,
    }
}

/// Line height as a multiple of the text size, for every text token.
pub const LINE_HEIGHT: f32 = 1.3;

/// An 8-bit sRGB colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb {
    /// The red channel.
    pub r: u8,
    /// The green channel.
    pub g: u8,
    /// The blue channel.
    pub b: u8,
}

impl Rgb {
    /// Accepts exactly `#RRGGBB`, in either letter case.
    pub fn from_hex(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        if bytes.len() != 7 || bytes[0] != b'#' {
            return None;
        }

        Some(Self {
            r: hex_byte(bytes[1])? * 16 + hex_byte(bytes[2])?,
            g: hex_byte(bytes[3])? * 16 + hex_byte(bytes[4])?,
            b: hex_byte(bytes[5])? * 16 + hex_byte(bytes[6])?,
        })
    }

    /// Formats the colour as uppercase `#RRGGBB`.
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    fn luminance(self) -> f64 {
        const RED: f64 = 0.2126;
        const GREEN: f64 = 0.7152;
        const BLUE: f64 = 0.0722;

        RED * linear(self.r) + GREEN * linear(self.g) + BLUE * linear(self.b)
    }
}

fn hex_byte(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn linear(channel: u8) -> f64 {
    let channel = f64::from(channel) / 255.0;

    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG 2.x contrast ratio, in `1.0 ..= 21.0`.
pub fn contrast_ratio(a: Rgb, b: Rgb) -> f64 {
    let a = a.luminance();
    let b = b.luminance();
    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);

    ratio.clamp(1.0, 21.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn text_size_strategy() -> impl Strategy<Value = TextSize> {
        prop_oneof![
            Just(TextSize::Xs),
            Just(TextSize::Sm),
            Just(TextSize::Md),
            Just(TextSize::Lg),
            Just(TextSize::Xl),
            Just(TextSize::Xxl),
        ]
    }

    fn font_scale_strategy() -> impl Strategy<Value = FontScale> {
        prop_oneof![
            Just(FontScale::new(90).expect("90 is a step")),
            Just(FontScale::new(100).expect("100 is a step")),
            Just(FontScale::new(110).expect("110 is a step")),
            Just(FontScale::new(120).expect("120 is a step")),
            Just(FontScale::new(130).expect("130 is a step")),
        ]
    }

    fn rgb_strategy() -> impl Strategy<Value = Rgb> {
        (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(r, g, b)| Rgb { r, g, b })
    }

    #[test]
    fn text_px_matches_the_g7_table() {
        let expected = [
            [10, 11, 12, 13, 14],
            [11, 12, 13, 14, 16],
            [12, 13, 14, 16, 17],
            [14, 15, 17, 18, 20],
            [16, 18, 20, 22, 23],
        ];

        for (size_index, size) in TextSize::ALL.into_iter().enumerate() {
            for (scale_index, percent) in FontScale::STEPS.into_iter().enumerate() {
                let scale = FontScale::new(percent).expect("step is valid");
                assert_eq!(
                    text_px(size, scale),
                    expected[size_index][scale_index],
                    "{size:?} at {percent} %"
                );
            }
        }
    }

    #[test]
    fn tone_maps_to_its_color_token() {
        let expected = [
            (Tone::Default, ColorToken::Text),
            (Tone::Muted, ColorToken::TextMuted),
            (Tone::Accent, ColorToken::Accent),
            (Tone::Danger, ColorToken::Danger),
            (Tone::Warning, ColorToken::Warning),
            (Tone::Success, ColorToken::Success),
        ];

        for (tone, token) in expected {
            assert_eq!(tone.color(), token, "{tone:?}");
        }
    }

    #[test]
    fn font_scale_steps_saturate() {
        let mut scale = FontScale::new(90).expect("90 is a step");
        assert_eq!(scale.step_down(), scale);
        assert_eq!(scale.step_up().percent(), 100);

        scale = FontScale::new(130).expect("130 is a step");
        assert_eq!(scale.step_up(), scale);
        assert_eq!(scale.step_down().percent(), 120);

        scale = FontScale::new(110).expect("110 is a step");
        assert_eq!(scale.step_up().percent(), 120);
        assert_eq!(scale.step_down().percent(), 100);
    }

    #[test]
    fn hex_parser_accepts_only_rrggbb() {
        let color = Rgb {
            r: 0x1F,
            g: 0x5F,
            b: 0xBF,
        };

        assert_eq!(Rgb::from_hex("#1F5FBF"), Some(color));
        assert_eq!(Rgb::from_hex("#1f5fbf"), Some(color));
        assert_eq!(color.to_hex(), "#1F5FBF");

        for invalid in [
            "1F5FBF", "#12345", "#1234567", "#GGGGGG", "#12 456", "", "#",
        ] {
            assert_eq!(Rgb::from_hex(invalid), None, "{invalid:?}");
        }
    }

    #[test]
    fn contrast_ratio_extremes() {
        let black = Rgb { r: 0, g: 0, b: 0 };
        let white = Rgb {
            r: 255,
            g: 255,
            b: 255,
        };

        assert!((contrast_ratio(black, white) - 21.0).abs() < 1e-12);
        assert!((contrast_ratio(white, black) - 21.0).abs() < 1e-12);
        assert!((contrast_ratio(black, black) - 1.0).abs() < 1e-12);
        assert!((contrast_ratio(white, white) - 1.0).abs() < 1e-12);
    }

    // Feature: view-frame, Property 2: Font-scale domain
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn font_scale_accepts_exactly_the_steps(percent in any::<u8>()) {
            prop_assert_eq!(
                FontScale::new(percent).is_some(),
                FontScale::STEPS.contains(&percent)
            );
        }

        #[test]
        fn text_px_is_round_half_up(
            size in text_size_strategy(),
            scale in font_scale_strategy(),
        ) {
            let expected =
                (size.base_px() * u16::from(scale.percent()) + 50) / 100;
            prop_assert_eq!(text_px(size, scale), expected);
        }

        #[test]
        fn text_px_is_unchanged_at_100_percent(size in text_size_strategy()) {
            prop_assert_eq!(text_px(size, FontScale::DEFAULT), size.base_px());
        }

        #[test]
        fn text_px_is_non_decreasing_in_scale(
            size in text_size_strategy(),
            a in font_scale_strategy(),
            b in font_scale_strategy(),
        ) {
            let (low, high) = if a.percent() <= b.percent() {
                (a, b)
            } else {
                (b, a)
            };
            prop_assert!(text_px(size, low) <= text_px(size, high));
        }

        #[test]
        fn text_px_is_non_decreasing_in_size(
            a in text_size_strategy(),
            b in text_size_strategy(),
            scale in font_scale_strategy(),
        ) {
            let (low, high) = if a <= b { (a, b) } else { (b, a) };
            prop_assert!(text_px(low, scale) <= text_px(high, scale));
        }
    }

    // Feature: view-frame, Property 5: Contrast ratio is a well-formed metric
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn contrast_ratio_is_symmetric_and_bounded(a in rgb_strategy(), b in rgb_strategy()) {
            let forward = contrast_ratio(a, b);
            let reverse = contrast_ratio(b, a);

            prop_assert!((forward - reverse).abs() < 1e-12);
            prop_assert!((1.0..=21.0).contains(&forward));
        }
    }

    #[test]
    fn token_lists_and_names_round_trip() {
        for token in ColorToken::ALL {
            assert_eq!(ColorToken::from_name(token.as_str()), Some(token));
        }
        for tone in Tone::ALL {
            assert_eq!(Tone::from_name(tone.as_str()), Some(tone));
        }
        for tone in SurfaceTone::ALL {
            assert_eq!(SurfaceTone::from_name(tone.as_str()), Some(tone));
        }
        for size in TextSize::ALL {
            assert_eq!(TextSize::from_name(size.as_str()), Some(size));
        }
        for weight in Weight::ALL {
            assert_eq!(Weight::from_name(weight.as_str()), Some(weight));
        }
        for space in Space::ALL {
            assert_eq!(Space::from_name(space.as_str()), Some(space));
        }
        for radius in Radius::ALL {
            assert_eq!(Radius::from_name(radius.as_str()), Some(radius));
        }
        for density in Density::ALL {
            assert_eq!(Density::from_name(density.as_str()), Some(density));
        }
    }

    #[test]
    fn scale_values_match_the_design() {
        assert_eq!(space_px(Space::Xs), 4);
        assert_eq!(space_px(Space::Xl), 24);
        assert_eq!(radius_px(Radius::Sm), 4);
        assert_eq!(radius_px(Radius::Md), 6);
        assert_eq!(row_height_px(Density::Compact), 24);
        assert_eq!(row_height_px(Density::Comfortable), 32);
        assert!((LINE_HEIGHT - 1.3).abs() < f32::EPSILON);
    }
}
