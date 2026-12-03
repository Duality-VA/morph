//! The `ViewNode` schema of `view.md` §7.

use crate::action::{Action, SessionId};
use crate::field::{ElementId, Fraction};
use crate::icon::IconName;
use crate::layout::{CornerRadius, MaxWidth, Sizing};
use crate::template::{CardsSpec, GridSpec, TableSpec};
use crate::tokens::{Space, SurfaceTone, TextSize, Tone, Weight};

/// One node of a view definition. Non-exhaustive so Should primitives are additive.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ViewNode {
    /// A column container.
    Column(Layout),
    /// A row container.
    Row(Layout),
    /// A surface container.
    Container {
        /// Inner padding.
        padding: Option<Space>,
        /// The surface fill.
        tone: SurfaceTone,
        /// Whether to draw a border.
        border: bool,
        /// The container's child.
        child: Box<ViewNode>,
        /// The node's size.
        size: Sizing,
        /// An explicit cross-axis alignment.
        align_x: Option<Align>,
        /// An explicit main-axis alignment.
        align_y: Option<Align>,
        /// The largest width.
        max_width: Option<MaxWidth>,
        /// The corner radius, when one is set.
        radius: Option<CornerRadius>,
    },
    /// A scrollable viewport.
    Scrollable {
        /// An optional stable id.
        id: Option<ElementId>,
        /// The scroll direction.
        direction: ScrollDirection,
        /// The scrollable's child.
        child: Box<ViewNode>,
        /// The node's size.
        size: Sizing,
    },
    /// Flexible space.
    Spacer {
        /// Whether the spacer grows.
        grow: bool,
    },
    /// A divider.
    Divider,
    /// Text.
    Text {
        /// The text to display.
        value: String,
        /// The text size.
        size: TextSize,
        /// The text tone.
        tone: Tone,
        /// The font weight.
        weight: Weight,
        /// Whether to wrap long lines.
        wrap: bool,
        /// The node's layout size.
        sizing: Sizing,
    },
    /// An icon.
    Icon {
        /// The host icon name, used when `asset` is absent.
        name: IconName,
        /// A plugin asset icon, when the plugin supplied one.
        asset: Option<crate::icon::ViewIcon>,
        /// The icon tone.
        tone: Tone,
        /// The icon size.
        size: TextSize,
    },
    /// A badge.
    Badge {
        /// The badge label.
        label: String,
        /// The badge tone.
        tone: Tone,
    },
    /// A progress bar.
    Progress {
        /// The value in `0.0 ..= 1.0`.
        value: Fraction,
        /// The progress tone.
        tone: Tone,
    },
    /// A button.
    Button {
        /// An optional label.
        label: Option<String>,
        /// An optional icon.
        icon: Option<IconName>,
        /// The button style.
        style: ButtonStyle,
        /// The action to emit.
        on_press: Option<Action>,
        /// The node's size.
        size: Sizing,
    },
    /// A text input.
    Input {
        /// A stable id.
        id: ElementId,
        /// The current value.
        value: String,
        /// Optional placeholder text.
        placeholder: Option<String>,
        /// The action to emit when the value changes.
        on_change: Option<Action>,
        /// The action to emit on submit.
        on_submit: Option<Action>,
    },
    /// A toggle.
    Toggle {
        /// A stable id.
        id: ElementId,
        /// The toggle label.
        label: String,
        /// The current value.
        value: bool,
        /// The action to emit when toggled.
        on_toggle: Option<Action>,
    },
    /// A select control.
    Select {
        /// A stable id.
        id: ElementId,
        /// The available options.
        options: Vec<SelectOption>,
        /// The selected value.
        value: Option<String>,
        /// The action to emit when a value is chosen.
        on_select: Option<Action>,
    },
    /// A table template.
    Table(TableSpec),
    /// A tree template.
    Tree(TableSpec),
    /// A grid template.
    Grid(GridSpec),
    /// A cards template.
    Cards(CardsSpec),
    /// One image slot (`ui.image`).
    Image(ImageNode),
}

/// One image slot: the entry to draw, its size and layout props.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageNode {
    /// The entry to draw. `None` when the Definition gave no string.
    pub entry: Option<SessionId>,
    /// The longer side in logical pixels.
    pub size: ImageSize,
    /// The Layout_Props of Requirement 26.
    pub sizing: Sizing,
}

/// The `sm`, `md` and `lg` image sizes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ImageSize {
    /// 64 logical pixels.
    Sm,
    /// 128 logical pixels.
    #[default]
    Md,
    /// 256 logical pixels.
    Lg,
}

impl ImageSize {
    /// Every image size.
    pub const ALL: [Self; 3] = [Self::Sm, Self::Md, Self::Lg];

    /// The size's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sm => "sm",
            Self::Md => "md",
            Self::Lg => "lg",
        }
    }

    /// Parses the size's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "sm" => Some(Self::Sm),
            "md" => Some(Self::Md),
            "lg" => Some(Self::Lg),
            _ => None,
        }
    }

    /// The longer side in logical pixels.
    pub const fn px(self) -> u16 {
        match self {
            Self::Sm => 64,
            Self::Md => 128,
            Self::Lg => 256,
        }
    }
}

/// The layout of a row or column container.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// The gap between children.
    pub gap: Option<Space>,
    /// The cross-axis alignment.
    pub align: Align,
    /// Inner padding.
    pub padding: Option<Space>,
    /// The children.
    pub children: Vec<ViewNode>,
    /// The node's size.
    pub size: Sizing,
    /// An explicit horizontal alignment.
    pub align_x: Option<Align>,
    /// An explicit vertical alignment.
    pub align_y: Option<Align>,
    /// The largest width.
    pub max_width: Option<MaxWidth>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            gap: None,
            align: Align::Start,
            padding: None,
            children: Vec::new(),
            size: Sizing::default(),
            align_x: None,
            align_y: None,
            max_width: None,
        }
    }
}

/// Cross-axis alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Align {
    /// Align to the start.
    Start,
    /// Center.
    Center,
    /// Align to the end.
    End,
}

impl Align {
    /// Every alignment.
    pub const ALL: [Self; 3] = [Self::Start, Self::Center, Self::End];

    /// The alignment's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Center => "center",
            Self::End => "end",
        }
    }

    /// Parses the alignment's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "start" => Some(Self::Start),
            "center" => Some(Self::Center),
            "end" => Some(Self::End),
            _ => None,
        }
    }
}

/// The scroll direction of a scrollable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ScrollDirection {
    /// Vertical scrolling.
    Vertical,
    /// Horizontal scrolling.
    Horizontal,
}

impl ScrollDirection {
    /// Every direction.
    pub const ALL: [Self; 2] = [Self::Vertical, Self::Horizontal];

    /// The direction's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Vertical => "vertical",
            Self::Horizontal => "horizontal",
        }
    }

    /// Parses the direction's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "vertical" => Some(Self::Vertical),
            "horizontal" => Some(Self::Horizontal),
            _ => None,
        }
    }
}

/// A button style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ButtonStyle {
    /// The primary action.
    Primary,
    /// A secondary action.
    Secondary,
    /// A quiet action.
    Ghost,
}

impl ButtonStyle {
    /// Every button style.
    pub const ALL: [Self; 3] = [Self::Primary, Self::Secondary, Self::Ghost];

    /// The style's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Secondary => "secondary",
            Self::Ghost => "ghost",
        }
    }

    /// Parses the style's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "primary" => Some(Self::Primary),
            "secondary" => Some(Self::Secondary),
            "ghost" => Some(Self::Ghost),
            _ => None,
        }
    }
}

/// One option of a select control.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SelectOption {
    /// The value sent when chosen.
    pub value: String,
    /// The label shown to the user.
    pub label: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn node_enums_round_trip() {
        for value in Align::ALL {
            assert_eq!(Align::from_name(value.as_str()), Some(value));
        }
        for value in ScrollDirection::ALL {
            assert_eq!(ScrollDirection::from_name(value.as_str()), Some(value));
        }
        for value in ButtonStyle::ALL {
            assert_eq!(ButtonStyle::from_name(value.as_str()), Some(value));
        }
    }

    #[test]
    fn view_nodes_can_be_constructed() {
        let layout = Layout {
            gap: Some(Space::Sm),
            align: Align::Center,
            padding: Some(Space::Xs),
            children: vec![
                ViewNode::Text {
                    value: "hello".to_owned(),
                    size: TextSize::Md,
                    tone: Tone::Default,
                    weight: Weight::Regular,
                    wrap: false,
                    sizing: Default::default(),
                },
                ViewNode::Divider,
                ViewNode::Spacer { grow: true },
            ],
            ..Layout::default()
        };

        assert!(matches!(ViewNode::Column(layout), ViewNode::Column(_)));
    }

    // Feature: view-frame, Property 1: Named enums round-trip
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn node_enums_round_trip_through_names(
            index in 0usize..7,
        ) {
            match index {
                0..=2 => {
                    let value = Align::ALL[index % Align::ALL.len()];
                    prop_assert_eq!(Align::from_name(value.as_str()), Some(value));
                }
                3..=4 => {
                    let value = ScrollDirection::ALL[index % ScrollDirection::ALL.len()];
                    prop_assert_eq!(ScrollDirection::from_name(value.as_str()), Some(value));
                }
                _ => {
                    let value = ButtonStyle::ALL[index % ButtonStyle::ALL.len()];
                    prop_assert_eq!(ButtonStyle::from_name(value.as_str()), Some(value));
                }
            }
        }
    }
}
