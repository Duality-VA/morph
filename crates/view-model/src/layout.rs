//! Layout props shared by the converter and the renderer (Requirement 26).

use std::num::NonZeroU8;

/// A length along one axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Length {
    /// Fill the available space.
    Fill,
    /// Take the content's size.
    #[default]
    Shrink,
    /// A share of the available space, 1 to 12.
    Portion(NonZeroU8),
}

/// The largest width a row, column or container may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaxWidth {
    /// 320 logical pixels.
    Sm,
    /// 480 logical pixels.
    Md,
    /// 640 logical pixels.
    Lg,
    /// 960 logical pixels.
    Xl,
}

impl MaxWidth {
    /// The width in logical pixels.
    pub const fn px(self) -> u32 {
        match self {
            Self::Sm => 320,
            Self::Md => 480,
            Self::Lg => 640,
            Self::Xl => 960,
        }
    }

    /// The token's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sm => "sm",
            Self::Md => "md",
            Self::Lg => "lg",
            Self::Xl => "xl",
        }
    }

    /// The token a spelling names.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "sm" => Some(Self::Sm),
            "md" => Some(Self::Md),
            "lg" => Some(Self::Lg),
            "xl" => Some(Self::Xl),
            _ => None,
        }
    }
}

/// A corner radius token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CornerRadius {
    /// No rounding.
    #[default]
    None,
    /// 4 logical pixels.
    Sm,
    /// 6 logical pixels.
    Md,
}

impl CornerRadius {
    /// The radius in logical pixels.
    pub const fn px(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Sm => 4,
            Self::Md => 6,
        }
    }

    /// The token's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Sm => "sm",
            Self::Md => "md",
        }
    }

    /// The token a spelling names.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "none" => Some(Self::None),
            "sm" => Some(Self::Sm),
            "md" => Some(Self::Md),
            _ => None,
        }
    }
}

/// The width and height of one node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Sizing {
    /// The width.
    pub width: Length,
    /// The height.
    pub height: Length,
}
