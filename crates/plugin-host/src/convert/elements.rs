//! The Converter: Definition → [`ViewNode`], with Element_Paths, warnings and budgets.

use std::collections::{HashMap, HashSet};
use std::num::NonZeroU16;
use std::str::FromStr;

use view_model::action::{Action, SessionId};
use view_model::field::{ElementId, FieldRef, Fraction};
use view_model::icon::IconName;
use view_model::node::{
    Align, ButtonStyle, ImageNode, ImageSize, Layout, ScrollDirection, SelectOption, ViewNode,
};
use view_model::template::{
    CardBadge, CardField, CardImage, CardSurface, CardsSpec, ColumnAlign, ColumnSpec, FolderCell,
    GridSpec, Group, RowAction, RowButton, SortDir, SortSpec, TableSpec, TileSize, TitleAlign,
};
use view_model::tokens::{Space, SurfaceTone, TextSize, Tone, Weight};

use super::path::ElementPath;
use super::source::{KeyShape, Shape, Source};
use super::template_props;

/// The most Elements one Definition may hold (Requirement 13.1).
pub(crate) const ELEMENT_LIMIT: usize = crate::limits::DEFINITION_MAX_NODES;
/// The deepest level an Element may sit at; the root is level 1 (Requirement 13.2).
pub(crate) const DEPTH_LIMIT: usize = crate::limits::DEFINITION_MAX_DEPTH;
/// The largest string property, column label, option value, group id or member id.
pub(crate) const STRING_LIMIT: usize = crate::limits::DEFINITION_TEXT_BYTES;

/// Why a warning was recorded. The variants are stable identifiers: the
/// variable part of a warning (the value found, the size) travels in
/// [`Warning::detail`], so the C-10 deduplication key never changes between
/// renders of the same fault.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum WarningReason {
    /// A string key that is not a property of the Element_Type.
    UnknownKey,
    /// A key outside the sequence part, of the named Lua type.
    NonStringKey(String),
    /// A string that held invalid UTF-8 and was replaced with U+FFFD.
    InvalidUtf8,
    /// A `select` value matched no option and was cleared.
    ValueCleared,
    /// Values in the sequence part were ignored.
    SequenceIgnored,
    /// An action property was over the 4,096-byte limit and was dropped.
    ActionTooLarge,
    /// A Host_Action table did not come from the same render and was dropped.
    ActionUnissued,
    /// The `name` column was moved to index 0.
    NameColumnMoved,
    /// A `name` column was inserted at index 0.
    NameColumnInserted,
    /// A value outside its token set or range; `detail` holds the value found.
    InvalidToken,
    /// A Cell_Rule without exactly one condition or without an effect.
    RuleDropped,
    /// More items than the limit; `detail` holds the count found.
    TooMany,
    /// `groups` and `group_by` were both set; `groups` was used.
    GroupsWin,
    /// A `computed.<key>` reference that names no Computed_Column.
    UnknownComputed,
    /// A property the Element accepts, but not in this combination.
    Ignored,
}

/// One non-fatal conversion warning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Warning {
    /// Where the Element sits.
    pub(crate) path: ElementPath,
    /// The property or key at fault.
    pub(crate) key: String,
    /// Why it warned.
    pub(crate) reason: WarningReason,
    /// The variable part of the reason, if any: the found value, the size.
    /// Not part of the C-10 deduplication key.
    pub(crate) detail: Option<String>,
}

/// The converted tree and its warnings.
#[derive(Debug)]
pub(crate) struct Converted {
    pub(crate) node: ViewNode,
    pub(crate) warnings: Vec<Warning>,
}

/// Why a Definition was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rejection {
    /// Where the fault is; empty for a Definition that is not an Element.
    pub(crate) path: ElementPath,
    /// One sentence naming the rule and the path.
    pub(crate) message: String,
}

impl Rejection {
    pub(super) fn at(path: &ElementPath, message: impl Into<String>) -> Self {
        let message = message.into();
        Self {
            path: path.clone(),
            message: format!("{}: {message}", path.render()),
        }
    }

    fn bare(message: impl Into<String>) -> Self {
        Self {
            path: ElementPath::default(),
            message: message.into(),
        }
    }
}

/// The 17 Element_Types of `view.md` §6–§7.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ElementType {
    Column,
    Row,
    Container,
    Scrollable,
    Spacer,
    Divider,
    Text,
    Icon,
    Badge,
    Progress,
    Button,
    Input,
    Toggle,
    Select,
    Table,
    Tree,
    Grid,
    Cards,
    Image,
}

impl ElementType {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "column" => Self::Column,
            "row" => Self::Row,
            "container" => Self::Container,
            "scrollable" => Self::Scrollable,
            "spacer" => Self::Spacer,
            "divider" => Self::Divider,
            "text" => Self::Text,
            "icon" => Self::Icon,
            "badge" => Self::Badge,
            "progress" => Self::Progress,
            "button" => Self::Button,
            "input" => Self::Input,
            "toggle" => Self::Toggle,
            "select" => Self::Select,
            "table" => Self::Table,
            "tree" => Self::Tree,
            "grid" => Self::Grid,
            "cards" => Self::Cards,
            "image" => Self::Image,
            _ => return None,
        })
    }

    fn is_template(self) -> bool {
        matches!(self, Self::Table | Self::Tree | Self::Grid | Self::Cards)
    }

    fn takes_children(self) -> bool {
        matches!(
            self,
            Self::Column | Self::Row | Self::Container | Self::Scrollable
        )
    }

    /// The properties this type accepts, in Table 11.1 order.
    fn properties(self) -> &'static [&'static str] {
        match self {
            Self::Column | Self::Row => &[
                "type",
                "gap",
                "padding",
                "align",
                "width",
                "height",
                "align_x",
                "align_y",
                "max_width",
                "children",
            ],
            Self::Container => &[
                "type",
                "padding",
                "tone",
                "border",
                "width",
                "height",
                "align_x",
                "align_y",
                "max_width",
                "radius",
                "children",
            ],
            Self::Scrollable => &["type", "id", "direction", "width", "height", "children"],
            Self::Spacer => &["type", "grow"],
            Self::Divider => &["type"],
            Self::Text => &[
                "type", "value", "size", "tone", "weight", "wrap", "width", "height",
            ],
            Self::Icon => &["type", "name", "tone", "size"],
            Self::Badge => &["type", "label", "tone"],
            Self::Progress => &["type", "value", "tone"],
            Self::Button => &[
                "type", "label", "icon", "style", "on_press", "width", "height",
            ],
            Self::Input => &[
                "type",
                "id",
                "value",
                "placeholder",
                "on_change",
                "on_submit",
            ],
            Self::Toggle => &["type", "id", "label", "value", "on_toggle"],
            Self::Select => &["type", "id", "options", "value", "on_select"],
            Self::Table => &[
                "type",
                "columns",
                "sort",
                "groups",
                "group_by",
                "summary",
                "folders_first",
                "icon",
            ],
            Self::Tree => &[
                "type",
                "columns",
                "sort",
                "groups",
                "summary",
                "folders_first",
                "icon",
            ],
            Self::Grid => &[
                "type",
                "title",
                "subtitle",
                "badges",
                "tile",
                "sort",
                "groups",
                "group_by",
                "summary",
                "folders_first",
            ],
            Self::Cards => &[
                "type",
                "title",
                "subtitle",
                "fields",
                "badge",
                "image",
                "tile",
                "title_align",
                "surface",
                "gap",
                "sort",
                "group_by",
                "groups",
                "summary",
                "folders_first",
            ],
            Self::Image => &["type", "entry", "size", "width", "height"],
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Column => "column",
            Self::Row => "row",
            Self::Container => "container",
            Self::Scrollable => "scrollable",
            Self::Spacer => "spacer",
            Self::Divider => "divider",
            Self::Text => "text",
            Self::Icon => "icon",
            Self::Badge => "badge",
            Self::Progress => "progress",
            Self::Button => "button",
            Self::Input => "input",
            Self::Toggle => "toggle",
            Self::Select => "select",
            Self::Table => "table",
            Self::Tree => "tree",
            Self::Grid => "grid",
            Self::Cards => "cards",
            Self::Image => "image",
        }
    }
}

/// Converts one Definition.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn convert<S: Source>(root: &S) -> Result<Converted, Rejection> {
    convert_with_issued(root, None)
}

/// Converts one Definition, enforcing the same-render rule for Host_Actions.
pub(crate) fn convert_with_issued<S: Source>(
    root: &S,
    issued: Option<&HashSet<usize>>,
) -> Result<Converted, Rejection> {
    convert_with_dir(root, issued, None)
}

/// Converts one Definition, resolving `assets/*.svg` icons from `dir`.
pub(crate) fn convert_with_dir<S: Source>(
    root: &S,
    issued: Option<&HashSet<usize>>,
    dir: Option<&std::path::Path>,
) -> Result<Converted, Rejection> {
    let Shape::Table(_) = root.shape() else {
        return Err(Rejection::bare(format!(
            "render must return an element, found {}",
            type_name(root)
        )));
    };

    let mut walker = Walker {
        elements: 0,
        ids: HashMap::new(),
        template_seen: false,
        warnings: Vec::new(),
        issued: issued.cloned(),
        dir: dir.map(std::path::Path::to_path_buf),
    };
    let path = ElementPath::root(None);
    let type_name = checked_type_name(root, &path)?;
    if type_name.is_none() {
        return Err(Rejection::at(
            &path,
            format!(
                "render must return an element with a string `type`, found {}",
                value_type_name(root)
            ),
        ));
    }
    let path = ElementPath::root(type_name.as_deref());
    let node = walker.element(root, &path)?;
    Ok(Converted {
        node,
        warnings: walker.warnings,
    })
}

pub(super) fn type_name<S: Source>(source: &S) -> &'static str {
    match source.shape() {
        Shape::Nil => "nil",
        Shape::Bool(_) => "boolean",
        Shape::Integer(_) => "integer",
        Shape::Number(_) => "number",
        Shape::Str(_) => "string",
        Shape::Table(_) => "table",
        Shape::Other(name) => name,
    }
}

/// The `type` value as a string, checked against the string limit first.
///
/// A `type` longer than 4,096 bytes is a rejected string property
/// (Requirement 13.3) — and rejecting before the read keeps an oversized
/// `type` out of Element_Paths and rejection messages. `None` means the
/// value is not a string.
fn checked_type_name<S: Source>(
    source: &S,
    path: &ElementPath,
) -> Result<Option<String>, Rejection> {
    let value = source
        .get("type")
        .map_err(|error| Rejection::at(path, error.0))?;
    match value.shape() {
        Shape::Str(bytes) => {
            if bytes.len() > STRING_LIMIT {
                return Err(Rejection::at(
                    path,
                    format!("property `type` is longer than {STRING_LIMIT} bytes"),
                ));
            }
            Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
        }
        _ => Ok(None),
    }
}

/// The Lua type name of the `type` value.
fn value_type_name<S: Source>(source: &S) -> &'static str {
    match source.get("type") {
        Ok(value) => type_name(&value),
        Err(_) => "nil",
    }
}

pub(super) struct Walker {
    pub(super) elements: usize,
    ids: HashMap<String, ElementPath>,
    template_seen: bool,
    pub(super) warnings: Vec<Warning>,
    /// The Host_Action identities issued in the current render, when the
    /// caller enforces the same-render rule (Requirements 37.2, 49.2).
    issued: Option<HashSet<usize>>,
    /// The plugin directory, for `assets/*.svg` icons.
    dir: Option<std::path::PathBuf>,
}

impl Walker {
    /// Charges one node against the Definition budget (Requirement 27.3).
    pub(super) fn count(&mut self, path: &ElementPath) -> Result<(), Rejection> {
        self.elements += 1;
        if self.elements > ELEMENT_LIMIT {
            return Err(Rejection::at(
                path,
                format!("a Definition may have at most {ELEMENT_LIMIT} Elements"),
            ));
        }
        Ok(())
    }

    pub(super) fn warn(
        &mut self,
        path: &ElementPath,
        key: impl Into<String>,
        reason: WarningReason,
        detail: Option<String>,
    ) {
        self.warnings.push(Warning {
            path: path.clone(),
            key: key.into(),
            reason,
            detail,
        });
    }

    fn element<S: Source>(
        &mut self,
        source: &S,
        path: &ElementPath,
    ) -> Result<ViewNode, Rejection> {
        self.elements += 1;
        if self.elements > ELEMENT_LIMIT {
            return Err(Rejection::at(
                path,
                format!("a Definition may have at most {ELEMENT_LIMIT} Elements"),
            ));
        }
        if path.len() > DEPTH_LIMIT {
            return Err(Rejection::at(
                path,
                format!("an Element may be at most at level {DEPTH_LIMIT}"),
            ));
        }

        let Shape::Table(table) = source.shape() else {
            return Err(Rejection::at(
                path,
                format!("an Element must be a table, found {}", type_name(source)),
            ));
        };
        let Some(raw_type) = checked_type_name(&table, path)? else {
            return Err(Rejection::at(
                path,
                format!(
                    "an Element needs a string `type`, found {}",
                    value_type_name(&table)
                ),
            ));
        };
        let Some(element_type) = ElementType::from_name(&raw_type) else {
            return Err(Rejection::at(
                path,
                format!("unknown Element type {raw_type:?}"),
            ));
        };
        let path = path.clone().with_last_type(Some(element_type.name()));

        if element_type.is_template() {
            if self.template_seen {
                return Err(Rejection::at(
                    &path,
                    "a Definition may hold at most one template Element",
                ));
            }
            self.template_seen = true;
        }

        let keys = keys_of(&table).map_err(|error| Rejection::at(&path, error))?;
        let sequence = Sequence::from_keys(&keys);

        let node = match element_type {
            ElementType::Column | ElementType::Row => {
                let layout = self.layout(&table, &path, element_type, &sequence)?;
                if element_type == ElementType::Column {
                    ViewNode::Column(layout)
                } else {
                    ViewNode::Row(layout)
                }
            }
            ElementType::Container => {
                let padding = self.token_opt::<Space, _>(&table, &path, "padding")?;
                let tone = self
                    .token::<SurfaceTone, _>(&table, &path, "tone")?
                    .unwrap_or(SurfaceTone::None);
                let border = self.boolean(&table, &path, "border")?.unwrap_or(false);
                let size = template_props::sizing(self, &table, &path)?;
                let align_x = template_props::align_axis(self, &table, &path, "align_x")?;
                let align_y = template_props::align_axis(self, &table, &path, "align_y")?;
                let max_width = template_props::max_width(self, &table, &path)?;
                let radius = template_props::radius(self, &table, &path)?;
                let mut children = self.children(&table, &path, &sequence, 1)?;
                children.extend(self.named_children(&table, &path, 1)?);
                if children.len() > 1 {
                    return Err(Rejection::at(&path, "a container needs exactly one child"));
                }
                ViewNode::Container {
                    padding,
                    tone,
                    border,
                    child: Box::new(children.into_iter().next().ok_or_else(|| {
                        Rejection::at(&path, "a container needs exactly one child, found 0")
                    })?),
                    size,
                    align_x,
                    align_y,
                    max_width,
                    radius,
                }
            }
            ElementType::Scrollable => {
                let id = self.element_id(&table, &path, "id")?;
                let direction = self
                    .token::<ScrollDirection, _>(&table, &path, "direction")?
                    .unwrap_or(ScrollDirection::Vertical);
                let mut children = self.children(&table, &path, &sequence, 1)?;
                children.extend(self.named_children(&table, &path, 1)?);
                if children.len() > 1 {
                    return Err(Rejection::at(&path, "a scrollable needs exactly one child"));
                }
                ViewNode::Scrollable {
                    id,
                    direction,
                    child: Box::new(children.into_iter().next().ok_or_else(|| {
                        Rejection::at(&path, "a scrollable needs exactly one child, found 0")
                    })?),
                    size: template_props::sizing(self, &table, &path)?,
                }
            }
            ElementType::Spacer => ViewNode::Spacer {
                grow: self.boolean(&table, &path, "grow")?.unwrap_or(false),
            },
            ElementType::Divider => ViewNode::Divider,
            ElementType::Text => ViewNode::Text {
                value: self.required_string(&table, &path, "value")?,
                size: self
                    .token::<TextSize, _>(&table, &path, "size")?
                    .unwrap_or(TextSize::Md),
                tone: self
                    .token::<Tone, _>(&table, &path, "tone")?
                    .unwrap_or(Tone::Default),
                weight: self
                    .token::<Weight, _>(&table, &path, "weight")?
                    .unwrap_or(Weight::Regular),
                wrap: self.boolean(&table, &path, "wrap")?.unwrap_or(true),
                sizing: template_props::sizing(self, &table, &path)?,
            },
            ElementType::Icon => {
                let requested = self.required_string(&table, &path, "name")?;
                let (name, asset) = if let Some(icon) = IconName::from_name(&requested) {
                    (icon, None)
                } else {
                    match self
                        .dir
                        .as_deref()
                        .and_then(|dir| crate::contract::read_icon_asset(dir, &requested).ok())
                    {
                        Some(bytes) => (
                            IconName::Views,
                            Some(view_model::icon::ViewIcon::Asset {
                                path: requested,
                                bytes,
                            }),
                        ),
                        None => {
                            self.warn(&path, "name", WarningReason::InvalidToken, Some(requested));
                            (IconName::Views, None)
                        }
                    }
                };
                ViewNode::Icon {
                    name,
                    asset,
                    tone: self
                        .token::<Tone, _>(&table, &path, "tone")?
                        .unwrap_or(Tone::Default),
                    size: self
                        .token::<TextSize, _>(&table, &path, "size")?
                        .unwrap_or(TextSize::Md),
                }
            }
            ElementType::Badge => ViewNode::Badge {
                label: self.required_string(&table, &path, "label")?,
                tone: self
                    .token::<Tone, _>(&table, &path, "tone")?
                    .unwrap_or(Tone::Default),
            },
            ElementType::Progress => {
                let value = match table.get("value").map_err(|e| Rejection::at(&path, e.0))? {
                    absent if matches!(absent.shape(), Shape::Nil) => {
                        return Err(Rejection::at(&path, "missing required property `value`"));
                    }
                    value => match value.shape() {
                        Shape::Integer(value) => value as f64,
                        Shape::Number(value) if value.is_nan() => {
                            return Err(Rejection::at(&path, "property `value` must not be NaN"));
                        }
                        Shape::Number(value) => value,
                        Shape::Other(name) => {
                            return Err(Rejection::at(
                                &path,
                                format!("property `value` must be a number, found {name}"),
                            ));
                        }
                        _ => {
                            return Err(Rejection::at(
                                &path,
                                format!(
                                    "property `value` must be a number, found {}",
                                    type_name(&value)
                                ),
                            ));
                        }
                    },
                };
                let value = Fraction::from_f64(value)
                    .ok_or_else(|| Rejection::at(&path, "property `value` must not be NaN"))?;
                ViewNode::Progress {
                    value,
                    tone: self
                        .token::<Tone, _>(&table, &path, "tone")?
                        .unwrap_or(Tone::Accent),
                }
            }
            ElementType::Button => {
                let label = self.string(&table, &path, "label")?;
                let icon = self.token::<IconName, _>(&table, &path, "icon")?;
                if label.is_none() && icon.is_none() {
                    return Err(Rejection::at(
                        &path,
                        "a button needs a `label` or an `icon`",
                    ));
                }
                ViewNode::Button {
                    label,
                    icon,
                    style: self
                        .token::<ButtonStyle, _>(&table, &path, "style")?
                        .unwrap_or(ButtonStyle::Secondary),
                    on_press: self.action(&table, &path, "on_press")?,
                    size: template_props::sizing(self, &table, &path)?,
                }
            }
            ElementType::Input => ViewNode::Input {
                id: self.required_element_id(&table, &path, "id")?,
                value: self.string(&table, &path, "value")?.unwrap_or_default(),
                placeholder: self.string(&table, &path, "placeholder")?,
                on_change: self.action(&table, &path, "on_change")?,
                on_submit: self.action(&table, &path, "on_submit")?,
            },
            ElementType::Toggle => ViewNode::Toggle {
                id: self.required_element_id(&table, &path, "id")?,
                label: self.required_string(&table, &path, "label")?,
                value: self.boolean(&table, &path, "value")?.unwrap_or(false),
                on_toggle: self.action(&table, &path, "on_toggle")?,
            },
            ElementType::Select => {
                let id = self.required_element_id(&table, &path, "id")?;
                let options = self.options(&table, &path)?;
                let value = self.string(&table, &path, "value")?;
                let value = match value {
                    None => None,
                    Some(value) if options.iter().any(|option| option.value == value) => {
                        Some(value)
                    }
                    Some(value) => {
                        self.warn(
                            &path,
                            "value",
                            WarningReason::ValueCleared,
                            Some(value.clone()),
                        );
                        None
                    }
                };
                ViewNode::Select {
                    id,
                    options,
                    value,
                    on_select: self.action(&table, &path, "on_select")?,
                }
            }
            ElementType::Table | ElementType::Tree => {
                let spec = self.table_spec(&table, &path, element_type == ElementType::Table)?;
                if element_type == ElementType::Table {
                    ViewNode::Table(spec)
                } else {
                    ViewNode::Tree(spec)
                }
            }
            ElementType::Grid => ViewNode::Grid(self.grid_spec(&table, &path)?),
            ElementType::Cards => ViewNode::Cards(self.cards_spec(&table, &path)?),
            ElementType::Image => ViewNode::Image(ImageNode {
                entry: self.image_entry(&table, &path)?,
                size: self
                    .token::<ImageSize, _>(&table, &path, "size")?
                    .unwrap_or_default(),
                sizing: template_props::sizing(self, &table, &path)?,
            }),
        };

        self.unknown_keys(&keys, element_type, &path, &sequence);
        if !element_type.takes_children() && sequence.length > 0 {
            self.warn(
                &path,
                "sequence",
                WarningReason::SequenceIgnored,
                Some(format!("{} values", sequence.length)),
            );
        }

        Ok(node)
    }

    fn layout<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
        element_type: ElementType,
        sequence: &Sequence,
    ) -> Result<Layout, Rejection> {
        let gap = self.token_opt::<Space, _>(table, path, "gap")?;
        let padding = self.token_opt::<Space, _>(table, path, "padding")?;
        let align_present = !matches!(
            table
                .get("align")
                .map_err(|error| Rejection::at(path, error.0))?
                .shape(),
            Shape::Nil
        );
        let align = self
            .token::<Align, _>(table, path, "align")?
            .unwrap_or(Align::Start);
        let size = template_props::sizing(self, table, path)?;
        let align_x = template_props::align_axis(self, table, path, "align_x")?;
        let align_y = template_props::align_axis(self, table, path, "align_y")?;
        let max_width = template_props::max_width(self, table, path)?;
        let overridden = match element_type {
            ElementType::Column => align_x.is_some(),
            ElementType::Row => align_y.is_some(),
            _ => false,
        };
        if overridden && align_present {
            self.warn(path, "align", WarningReason::Ignored, None);
        }
        let mut children = self.children(table, path, sequence, usize::MAX)?;
        children.extend(self.named_children(table, path, usize::MAX)?);
        Ok(Layout {
            gap,
            align,
            padding,
            children,
            size,
            align_x,
            align_y,
            max_width,
        })
    }

    /// Children written as a named `children` table, as well as the positional
    /// array. The blank starter used this form, and the API documents
    /// `children`, so both are accepted.
    fn named_children<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
        maximum: usize,
    ) -> Result<Vec<ViewNode>, Rejection> {
        let value = table
            .get("children")
            .map_err(|error| Rejection::at(path, error.0))?;
        match value.shape() {
            Shape::Nil => Ok(Vec::new()),
            Shape::Table(children) => {
                let keys = keys_of(&children).map_err(|error| Rejection::at(path, error))?;
                let sequence = Sequence::from_keys(&keys);
                self.children(&children, path, &sequence, maximum)
            }
            Shape::Other(name) => {
                self.warn(
                    path,
                    "children",
                    WarningReason::InvalidToken,
                    Some(name.to_owned()),
                );
                Ok(Vec::new())
            }
            _ => {
                self.warn(path, "children", WarningReason::InvalidToken, None);
                Ok(Vec::new())
            }
        }
    }

    fn children<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
        sequence: &Sequence,
        maximum: usize,
    ) -> Result<Vec<ViewNode>, Rejection> {
        if sequence.length > maximum {
            return Err(Rejection::at(
                path,
                format!(
                    "expected at most {maximum} child, found {}",
                    sequence.length
                ),
            ));
        }
        // The Element budget caps the children the Definition may hold, so the
        // allocation is capped with it: a table of plugin-chosen key counts
        // cannot drive a large Rust allocation outside the Lua memory limit
        // (Requirement 13.1).
        let mut children = Vec::with_capacity(sequence.length.min(ELEMENT_LIMIT));
        for index in 1..=sequence.length {
            let value = table
                .index(index as i64)
                .map_err(|error| Rejection::at(path, error.0))?;
            // Read the child's `type` with the string limit, so an oversized
            // one is rejected here instead of being copied into a path
            // segment (Requirement 13.3).
            let child_type = {
                let provisional = path.child(index, None);
                checked_type_name(&value, &provisional)?
            };
            let child_path = path.child(index, child_type.as_deref());
            match value.shape() {
                Shape::Table(_) => children.push(self.element(&value, &child_path)?),
                _ => {
                    return Err(Rejection::at(
                        &child_path,
                        format!("a child must be a table, found {}", type_name(&value)),
                    ));
                }
            }
        }
        Ok(children)
    }

    fn unknown_keys(
        &mut self,
        keys: &[KeyShape],
        element_type: ElementType,
        path: &ElementPath,
        sequence: &Sequence,
    ) {
        let allowed = element_type.properties();
        for key in keys {
            match key {
                KeyShape::Str(bytes) => {
                    let name = String::from_utf8_lossy(bytes);
                    if !allowed.contains(&name.as_ref()) {
                        self.warn(path, name.into_owned(), WarningReason::UnknownKey, None);
                    }
                }
                KeyShape::Integer(value) => {
                    if *value < 1 || *value as usize > sequence.length {
                        self.warn(
                            path,
                            value.to_string(),
                            WarningReason::NonStringKey("integer".to_owned()),
                            None,
                        );
                    }
                }
                KeyShape::Other(name) => {
                    self.warn(
                        path,
                        *name,
                        WarningReason::NonStringKey((*name).to_owned()),
                        None,
                    );
                }
            }
        }
    }

    fn required_string<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
        key: &str,
    ) -> Result<String, Rejection> {
        self.string(table, path, key)?
            .ok_or_else(|| Rejection::at(path, format!("missing required property `{key}`")))
    }

    /// Reads `ui.image`'s `entry`: a non-string warns and becomes `None`.
    fn image_entry<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
    ) -> Result<Option<SessionId>, Rejection> {
        let value = table
            .get("entry")
            .map_err(|error| Rejection::at(path, error.0))?;
        match value.shape() {
            Shape::Nil => Ok(None),
            Shape::Str(bytes) => Ok(Some(SessionId::new(
                String::from_utf8_lossy(&bytes).into_owned(),
            ))),
            _ => {
                self.warn(
                    path,
                    "entry",
                    WarningReason::InvalidToken,
                    Some(value_type_name(&value).to_owned()),
                );
                Ok(None)
            }
        }
    }

    fn string<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
        key: &str,
    ) -> Result<Option<String>, Rejection> {
        self.checked_string(table, path, key, key, false)
    }

    /// Reads one string property. `label` is how the property is named in a
    /// rejection: the bare key at the top level of an Element, and the
    /// indexed form inside a nested table, for example `columns[2].width`
    /// (Requirement 10.6, 12.2).
    fn checked_string<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
        key: &str,
        label: &str,
        required: bool,
    ) -> Result<Option<String>, Rejection> {
        let value = table
            .get(key)
            .map_err(|error| Rejection::at(path, error.0))?;
        let bytes = match value.shape() {
            Shape::Nil if required => {
                return Err(Rejection::at(
                    path,
                    format!("missing required property `{label}`"),
                ));
            }
            Shape::Nil => return Ok(None),
            Shape::Str(bytes) => bytes.into_owned(),
            Shape::Other(name) => {
                return Err(Rejection::at(
                    path,
                    format!("property `{label}` must be a string, found {name}"),
                ));
            }
            _ => {
                return Err(Rejection::at(
                    path,
                    format!(
                        "property `{label}` must be a string, found {}",
                        type_name(&value)
                    ),
                ));
            }
        };
        if bytes.len() > STRING_LIMIT {
            return Err(Rejection::at(
                path,
                format!("property `{label}` is longer than {STRING_LIMIT} bytes"),
            ));
        }
        match String::from_utf8(bytes) {
            Ok(text) => Ok(Some(text)),
            Err(error) => {
                self.warn(path, key, WarningReason::InvalidUtf8, None);
                Ok(Some(String::from_utf8_lossy(error.as_bytes()).into_owned()))
            }
        }
    }

    fn token<T: Token, S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
        key: &str,
    ) -> Result<Option<T>, Rejection> {
        let Some(text) = self.checked_string(table, path, key, key, false)? else {
            return Ok(None);
        };
        T::from_name(&text).map(Some).ok_or_else(|| {
            Rejection::at(
                path,
                format!("property `{key}` is not a {} token: {text:?}", T::kind()),
            )
        })
    }

    fn token_opt<T: Token, S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
        key: &str,
    ) -> Result<Option<T>, Rejection> {
        self.token(table, path, key)
    }

    fn boolean<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
        key: &str,
    ) -> Result<Option<bool>, Rejection> {
        let value = table
            .get(key)
            .map_err(|error| Rejection::at(path, error.0))?;
        match value.shape() {
            Shape::Nil => Ok(None),
            Shape::Bool(value) => Ok(Some(value)),
            Shape::Other(name) => Err(Rejection::at(
                path,
                format!("property `{key}` must be a boolean, found {name}"),
            )),
            _ => Err(Rejection::at(
                path,
                format!(
                    "property `{key}` must be a boolean, found {}",
                    type_name(&value)
                ),
            )),
        }
    }

    fn element_id<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
        key: &str,
    ) -> Result<Option<ElementId>, Rejection> {
        let Some(text) = self.checked_string(table, path, key, key, false)? else {
            return Ok(None);
        };
        if text.is_empty() || text.len() > 64 {
            return Err(Rejection::at(
                path,
                format!(
                    "property `{key}` must be an element id of 1 to 64 bytes, found {} bytes",
                    text.len()
                ),
            ));
        }
        let id = ElementId::new(&text)
            .ok_or_else(|| Rejection::at(path, format!("property `{key}` is not an element id")))?;
        if let Some(first) = self.ids.insert(text.clone(), path.clone()) {
            return Err(Rejection::at(
                path,
                format!(
                    "duplicate element id {text:?}; already used at {}",
                    first.render()
                ),
            ));
        }
        Ok(Some(id))
    }

    fn required_element_id<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
        key: &str,
    ) -> Result<ElementId, Rejection> {
        self.element_id(table, path, key)?
            .ok_or_else(|| Rejection::at(path, format!("missing required property `{key}`")))
    }

    fn action<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
        key: &str,
    ) -> Result<Option<Action>, Rejection> {
        let value = table
            .get(key)
            .map_err(|error| Rejection::at(path, error.0))?;
        match value.shape() {
            Shape::Nil => Ok(None),
            Shape::Table(_) => {
                match super::action::convert_with_issued(&value, self.issued.as_ref()) {
                    Ok(action) => {
                        let size = super::action::action_size(&action);
                        if size > super::action::ACTION_SIZE_LIMIT {
                            self.warn(
                                path,
                                key,
                                WarningReason::ActionTooLarge,
                                Some(format!("{size} bytes")),
                            );
                            Ok(None)
                        } else {
                            Ok(Some(action))
                        }
                    }
                    Err(fault) if fault.unissued => {
                        self.warn(
                            path,
                            key,
                            WarningReason::ActionUnissued,
                            Some(fault.message),
                        );
                        Ok(None)
                    }
                    Err(fault) => Err(Rejection::at(
                        path,
                        format!("property `{key}`: {}", fault.message),
                    )),
                }
            }
            Shape::Other(name) => Err(Rejection::at(
                path,
                format!("property `{key}` must be a table, found {name}"),
            )),
            _ => Err(Rejection::at(
                path,
                format!(
                    "property `{key}` must be a table, found {}",
                    type_name(&value)
                ),
            )),
        }
    }

    fn options<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
    ) -> Result<Vec<SelectOption>, Rejection> {
        let value = table
            .get("options")
            .map_err(|error| Rejection::at(path, error.0))?;
        let Shape::Table(options) = value.shape() else {
            return Err(Rejection::at(
                path,
                format!(
                    "missing required property `options` or it is not a table, found {}",
                    type_name(&value)
                ),
            ));
        };
        let keys = keys_of(&options).map_err(|error| Rejection::at(path, error))?;
        let sequence = Sequence::from_keys(&keys);
        let mut result = Vec::with_capacity(sequence.length.min(ELEMENT_LIMIT));
        for index in 1..=sequence.length {
            let option = options
                .index(index as i64)
                .map_err(|error| Rejection::at(path, error.0))?;
            let Shape::Table(option_table) = option.shape() else {
                return Err(Rejection::at(
                    path,
                    format!(
                        "`options[{index}]` must be a table, found {}",
                        type_name(&option)
                    ),
                ));
            };
            let value = self
                .checked_string(
                    &option_table,
                    path,
                    "value",
                    &format!("options[{index}].value"),
                    true,
                )?
                .ok_or_else(|| {
                    Rejection::at(
                        path,
                        format!("missing required property `options[{index}].value`"),
                    )
                })?;
            let label = self.checked_string(
                &option_table,
                path,
                "label",
                &format!("options[{index}].label"),
                false,
            )?;
            for key in keys_of(&option_table).map_err(|error| Rejection::at(path, error))? {
                if let KeyShape::Str(bytes) = key {
                    let name = String::from_utf8_lossy(&bytes).into_owned();
                    if name != "value" && name != "label" {
                        self.warn(
                            path,
                            format!("options[{index}].{name}"),
                            WarningReason::UnknownKey,
                            None,
                        );
                    }
                }
            }
            result.push(SelectOption {
                value: value.clone(),
                label: label.unwrap_or(value),
            });
        }
        Ok(result)
    }

    fn table_spec<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
        allow_group_by: bool,
    ) -> Result<TableSpec, Rejection> {
        let mut columns = self.columns(table, path)?;
        self.ensure_name_first(path, &mut columns)?;
        let groups = self.groups(table, path)?;
        let mut group_by = if allow_group_by {
            template_props::group_by(self, table, path)?
        } else {
            None
        };
        if groups.is_some() && group_by.is_some() {
            self.warn(path, "group_by", WarningReason::GroupsWin, None);
            group_by = None;
        }
        let icon = match template_props::field_value(self, table, path, "icon", "icon")? {
            Some(FieldRef::Scraped(name)) => Some(FieldRef::Scraped(name)),
            Some(_) => {
                self.warn(path, "icon", WarningReason::Ignored, None);
                None
            }
            None => None,
        };
        let mut spec = TableSpec {
            columns,
            sort: self.sort(table, path)?,
            groups,
            group_by,
            summary: template_props::summary(self, table, path, "table")?,
            folders_first: self.boolean(table, path, "folders_first")?.unwrap_or(true),
            icon,
            icons: Vec::new(),
        };
        template_props::check_computed_refs(self, path, &mut spec);
        Ok(spec)
    }

    fn grid_spec<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
    ) -> Result<GridSpec, Rejection> {
        let title = self
            .field_ref(table, path, "title")?
            .unwrap_or(FieldRef::Name);
        let subtitle = self.field_ref(table, path, "subtitle")?;
        let badges = self.field_ref(table, path, "badges")?;
        let tile = self
            .token::<TileSize, _>(table, path, "tile")?
            .unwrap_or(TileSize::Md);
        let groups = self.groups(table, path)?;
        let mut group_by = template_props::group_by(self, table, path)?;
        if groups.is_some() && group_by.is_some() {
            self.warn(path, "group_by", WarningReason::GroupsWin, None);
            group_by = None;
        }
        Ok(GridSpec {
            title,
            subtitle,
            badges,
            tile,
            sort: self.sort(table, path)?,
            groups,
            group_by,
            summary: template_props::summary(self, table, path, "grid")?,
            folders_first: self.boolean(table, path, "folders_first")?.unwrap_or(true),
        })
    }

    fn cards_spec<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
    ) -> Result<CardsSpec, Rejection> {
        let title = template_props::field_value(self, table, path, "title", "title")?
            .unwrap_or(FieldRef::Name);
        let subtitle = template_props::field_value(self, table, path, "subtitle", "subtitle")?;
        let fields = self.card_fields(table, path)?;
        let badge = self.card_badge(table, path)?;
        let image = self.card_image(table, path)?;
        let tile = match template_props::token(
            self,
            table,
            path,
            "tile",
            "tile",
            &["sm", "md", "lg", "xl"],
        )? {
            Some(name) => TileSize::from_name(&name).unwrap_or(TileSize::Md),
            None => TileSize::Md,
        };
        let title_align = match template_props::token(
            self,
            table,
            path,
            "title_align",
            "title_align",
            &["start", "center", "end"],
        )? {
            Some(name) => TitleAlign::from_name(&name).unwrap_or_default(),
            None => TitleAlign::default(),
        };
        let surface = match template_props::token(
            self,
            table,
            path,
            "surface",
            "surface",
            &["card", "plain"],
        )? {
            Some(name) => CardSurface::from_name(&name).unwrap_or_default(),
            None => CardSurface::default(),
        };
        let gap = match template_props::token(
            self,
            table,
            path,
            "gap",
            "gap",
            &["xs", "sm", "md", "lg", "xl"],
        )? {
            Some(name) => Space::from_name(&name),
            None => None,
        };
        let groups = self.groups(table, path)?;
        let mut group_by = template_props::group_by(self, table, path)?;
        if groups.is_some() && group_by.is_some() {
            self.warn(path, "group_by", WarningReason::GroupsWin, None);
            group_by = None;
        }
        Ok(CardsSpec {
            title,
            subtitle,
            fields,
            badge,
            image,
            tile,
            title_align,
            surface,
            gap,
            sort: self.sort(table, path)?,
            group_by,
            groups,
            summary: template_props::summary(self, table, path, "cards")?,
            folders_first: self.boolean(table, path, "folders_first")?.unwrap_or(true),
        })
    }

    fn card_fields<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
    ) -> Result<Vec<CardField>, Rejection> {
        let value = table
            .get("fields")
            .map_err(|error| Rejection::at(path, error.0))?;
        let Shape::Table(items) = value.shape() else {
            if matches!(value.shape(), Shape::Nil) {
                return Ok(Vec::new());
            }
            self.warn(
                path,
                "fields",
                WarningReason::InvalidToken,
                Some(type_name(&value).to_owned()),
            );
            return Ok(Vec::new());
        };
        let keys = keys_of(&items).map_err(|error| Rejection::at(path, error))?;
        let sequence = Sequence::from_keys(&keys);
        if sequence.length > template_props::CARD_FIELD_LIMIT {
            self.warn(
                path,
                "fields",
                WarningReason::TooMany,
                Some(sequence.length.to_string()),
            );
        }
        let mut result = Vec::with_capacity(sequence.length.min(template_props::CARD_FIELD_LIMIT));
        for index in 1..=sequence.length.min(template_props::CARD_FIELD_LIMIT) {
            let item = items
                .index(index as i64)
                .map_err(|error| Rejection::at(path, error.0))?;
            let label = format!("fields[{index}]");
            let Shape::Table(item_table) = item.shape() else {
                self.warn(
                    path,
                    &label,
                    WarningReason::InvalidToken,
                    Some(type_name(&item).to_owned()),
                );
                continue;
            };
            self.count(path)?;
            let Some(field) = template_props::field_value(
                self,
                &item_table,
                path,
                "field",
                &format!("{label}.field"),
            )?
            else {
                self.warn(
                    path,
                    format!("{label}.field"),
                    WarningReason::InvalidToken,
                    None,
                );
                continue;
            };
            if matches!(field, FieldRef::Computed(_)) {
                self.warn(
                    path,
                    format!("{label}.field"),
                    WarningReason::UnknownComputed,
                    None,
                );
                continue;
            }
            let field_label = template_props::raw_string(
                self,
                &item_table,
                path,
                "label",
                &format!("{label}.label"),
            )?;
            let format = template_props::format(self, &item_table, path, &label)?;
            let rules = template_props::rules(self, &item_table, path, &label)?;
            result.push(CardField {
                field,
                label: field_label,
                format,
                rules,
            });
        }
        Ok(result)
    }

    fn card_badge<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
    ) -> Result<Option<CardBadge>, Rejection> {
        let value = table
            .get("badge")
            .map_err(|error| Rejection::at(path, error.0))?;
        match value.shape() {
            Shape::Nil => Ok(None),
            Shape::Str(bytes) => {
                let text = String::from_utf8_lossy(&bytes);
                match FieldRef::from_str(&text) {
                    Ok(field) => Ok(Some(CardBadge {
                        field,
                        rules: Vec::new(),
                    })),
                    Err(_) => {
                        self.warn(
                            path,
                            "badge",
                            WarningReason::InvalidToken,
                            Some(text.into_owned()),
                        );
                        Ok(None)
                    }
                }
            }
            Shape::Table(badge) => {
                let Some(field) =
                    template_props::field_value(self, &badge, path, "field", "badge.field")?
                else {
                    self.warn(path, "badge.field", WarningReason::InvalidToken, None);
                    return Ok(None);
                };
                let rules = template_props::rules(self, &badge, path, "badge")?;
                Ok(Some(CardBadge { field, rules }))
            }
            _ => {
                self.warn(
                    path,
                    "badge",
                    WarningReason::InvalidToken,
                    Some(type_name(&value).to_owned()),
                );
                Ok(None)
            }
        }
    }

    fn card_image<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
    ) -> Result<Option<CardImage>, Rejection> {
        let value = table
            .get("image")
            .map_err(|error| Rejection::at(path, error.0))?;
        match value.shape() {
            Shape::Nil => Ok(None),
            Shape::Str(bytes) => {
                let text = String::from_utf8_lossy(&bytes);
                if text == "entry" {
                    return Ok(Some(CardImage::Entry));
                }
                match FieldRef::from_str(&text) {
                    Ok(FieldRef::Computed(_)) => {
                        self.warn(
                            path,
                            "image",
                            WarningReason::UnknownComputed,
                            Some(text.into_owned()),
                        );
                        Ok(None)
                    }
                    Ok(field) => Ok(Some(CardImage::Field(field))),
                    Err(_) => {
                        self.warn(
                            path,
                            "image",
                            WarningReason::InvalidToken,
                            Some(text.into_owned()),
                        );
                        Ok(None)
                    }
                }
            }
            _ => {
                self.warn(
                    path,
                    "image",
                    WarningReason::InvalidToken,
                    Some(type_name(&value).to_owned()),
                );
                Ok(None)
            }
        }
    }

    fn columns<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
    ) -> Result<Vec<ColumnSpec>, Rejection> {
        let value = table
            .get("columns")
            .map_err(|error| Rejection::at(path, error.0))?;
        let Shape::Table(columns) = value.shape() else {
            if matches!(value.shape(), Shape::Nil) {
                return Ok(TableSpec::default_columns());
            }
            return Err(Rejection::at(
                path,
                format!(
                    "property `columns` must be a sequence of tables, found {}",
                    type_name(&value)
                ),
            ));
        };
        let keys = keys_of(&columns).map_err(|error| Rejection::at(path, error))?;
        let sequence = Sequence::from_keys(&keys);
        if sequence.length == 0 {
            return Err(Rejection::at(path, "property `columns` must not be empty"));
        }
        // The Element budget caps the columns the Definition may hold, so the
        // allocation is capped with it: a table of plugin-chosen key counts
        // cannot drive a large Rust allocation (Requirement 13.1).
        let mut result = Vec::with_capacity(sequence.length.min(ELEMENT_LIMIT));
        let mut computed_keys: HashSet<String> = HashSet::new();
        for index in 1..=sequence.length {
            let column = columns
                .index(index as i64)
                .map_err(|error| Rejection::at(path, error.0))?;
            let Shape::Table(column_table) = column.shape() else {
                return Err(Rejection::at(
                    path,
                    format!(
                        "`columns[{index}]` must be a table, found {}",
                        type_name(&column)
                    ),
                ));
            };
            let column_label = format!("columns[{index}]");
            let button_present = !matches!(
                column_table
                    .get("button")
                    .map_err(|error| Rejection::at(path, error.0))?
                    .shape(),
                Shape::Nil
            );
            if button_present {
                if let Some(button) = self.row_button(&column_table, path, index)? {
                    // The column's own `label` is its header, which may be
                    // empty; the button's label is drawn in each row.
                    let header = self
                        .checked_string(
                            &column_table,
                            path,
                            "label",
                            &format!("columns[{index}].label"),
                            false,
                        )?
                        .unwrap_or_default();
                    result.push(ColumnSpec {
                        field: FieldRef::Name,
                        label: Some(header),
                        width: NonZeroU16::new(1).unwrap_or(NonZeroU16::MIN),
                        align: ColumnAlign::Start,
                        button: Some(button),
                        ..ColumnSpec::default()
                    });
                }
                continue;
            }
            let from_present = !matches!(
                column_table
                    .get("from")
                    .map_err(|error| Rejection::at(path, error.0))?
                    .shape(),
                Shape::Nil
            );
            let computed =
                template_props::computed(self, &column_table, path, index, &column_label)?;
            if computed.is_none() && from_present {
                // An invalid `from` drops the column and keeps the rest.
                continue;
            }
            let (field, computed) = match computed {
                Some((key, spec)) => {
                    let has_field = !matches!(
                        column_table
                            .get("field")
                            .map_err(|error| Rejection::at(path, error.0))?
                            .shape(),
                        Shape::Nil
                    );
                    if has_field {
                        self.warn(
                            path,
                            format!("{column_label}.field"),
                            WarningReason::Ignored,
                            None,
                        );
                    }
                    let key = if computed_keys.insert(key.as_str().to_owned()) {
                        key
                    } else {
                        self.warn(
                            path,
                            format!("{column_label}.key"),
                            WarningReason::InvalidToken,
                            Some(key.as_str().to_owned()),
                        );
                        template_props::unique_key(&mut computed_keys, index)
                    };
                    (FieldRef::Computed(key), Some(spec))
                }
                None => (
                    self.required_field_ref(&column_table, path, "field", index)?,
                    None,
                ),
            };
            let label = self.checked_string(
                &column_table,
                path,
                "label",
                &format!("columns[{index}].label"),
                false,
            )?;
            // `width` keeps the number as found until the range check, so an
            // integral float such as 1e300 is reported as written, not as the
            // saturated integer it would cast to (Requirement 10.6).
            let width_value = column_table
                .get("width")
                .map_err(|error| Rejection::at(path, error.0))?;
            let width: Option<u16> = match width_value.shape() {
                Shape::Nil => None,
                Shape::Integer(width) => match width {
                    width if (1..=65_535).contains(&width) => Some(width as u16),
                    width => {
                        return Err(Rejection::at(
                            path,
                            format!("`columns[{index}].width` is {width}, outside 1 to 65,535"),
                        ));
                    }
                },
                Shape::Number(width) => {
                    if !width.is_finite() || width.fract() != 0.0 {
                        return Err(Rejection::at(
                            path,
                            format!(
                                "`columns[{index}].width` must be an integer, found the number {width}"
                            ),
                        ));
                    }
                    if (1.0..=65_535.0).contains(&width) {
                        Some(width as u16)
                    } else {
                        return Err(Rejection::at(
                            path,
                            format!("`columns[{index}].width` is {width}, outside 1 to 65,535"),
                        ));
                    }
                }
                Shape::Other(name) => {
                    return Err(Rejection::at(
                        path,
                        format!("`columns[{index}].width` must be an integer, found {name}"),
                    ));
                }
                _ => {
                    return Err(Rejection::at(
                        path,
                        format!(
                            "`columns[{index}].width` must be an integer, found {}",
                            type_name(&width_value)
                        ),
                    ));
                }
            };
            let align = self.checked_string(
                &column_table,
                path,
                "align",
                &format!("columns[{index}].align"),
                false,
            )?;
            let align = match align.as_deref() {
                Some(name) => ColumnAlign::from_name(name).ok_or_else(|| {
                    Rejection::at(
                        path,
                        format!("`columns[{index}].align` is not a ColumnAlign token: {name:?}"),
                    )
                })?,
                None => default_align(&field),
            };
            let width = width.unwrap_or_else(|| default_width(&field));
            let format = template_props::format(self, &column_table, path, &column_label)?;
            let rules = template_props::rules(self, &column_table, path, &column_label)?;
            if computed.is_some() && rules.is_empty() {
                self.warn(
                    path,
                    format!("{column_label}.rules"),
                    WarningReason::RuleDropped,
                    None,
                );
            }
            let visible = template_props::boolean(
                self,
                &column_table,
                path,
                "visible",
                &format!("{column_label}.visible"),
            )?
            .unwrap_or(true);
            let visible = if !visible && matches!(field, FieldRef::Name) {
                self.warn(
                    path,
                    format!("{column_label}.visible"),
                    WarningReason::Ignored,
                    None,
                );
                true
            } else {
                visible
            };
            let folders_present = !matches!(
                column_table
                    .get("folders")
                    .map_err(|error| Rejection::at(path, error.0))?
                    .shape(),
                Shape::Nil
            );
            let folders = match template_props::token(
                self,
                &column_table,
                path,
                "folders",
                &format!("{column_label}.folders"),
                &["default", "count", "size"],
            )? {
                Some(name) if name == "count" || name == "size" => {
                    if matches!(field, FieldRef::Size) {
                        if name == "size" {
                            FolderCell::Size
                        } else {
                            FolderCell::Count
                        }
                    } else {
                        self.warn(
                            path,
                            format!("{column_label}.folders"),
                            WarningReason::Ignored,
                            None,
                        );
                        FolderCell::Default
                    }
                }
                _ => {
                    if folders_present && !matches!(field, FieldRef::Size) {
                        self.warn(
                            path,
                            format!("{column_label}.folders"),
                            WarningReason::Ignored,
                            None,
                        );
                    }
                    FolderCell::Default
                }
            };
            for key in keys_of(&column_table).map_err(|error| Rejection::at(path, error))? {
                if let KeyShape::Str(bytes) = key {
                    let name = String::from_utf8_lossy(&bytes).into_owned();
                    if ![
                        "field", "from", "key", "label", "width", "align", "format", "decimals",
                        "currency", "rules", "visible", "folders", "default",
                    ]
                    .contains(&name.as_str())
                    {
                        self.warn(
                            path,
                            format!("columns[{index}].{name}"),
                            WarningReason::UnknownKey,
                            None,
                        );
                    }
                }
            }
            result.push(ColumnSpec {
                field,
                label,
                width: NonZeroU16::new(width).unwrap_or(NonZeroU16::MIN),
                align,
                format,
                rules,
                visible,
                folders,
                computed,
                button: None,
            });
        }
        Ok(result)
    }

    /// Parses one row button column; `None` drops it with a warning.
    fn row_button<S: Source>(
        &mut self,
        column: &S,
        path: &ElementPath,
        index: usize,
    ) -> Result<Option<RowButton>, Rejection> {
        let label = format!("columns[{index}]");
        let keys = keys_of(column).map_err(|error| Rejection::at(path, error))?;
        for key in &keys {
            if let KeyShape::Str(bytes) = key {
                let name = String::from_utf8_lossy(bytes).into_owned();
                if !["label", "button"].contains(&name.as_str()) {
                    self.warn(
                        path,
                        format!("{label}.{name}"),
                        WarningReason::UnknownKey,
                        None,
                    );
                    return Ok(None);
                }
            }
        }
        let button = column
            .get("button")
            .map_err(|error| Rejection::at(path, error.0))?;
        let Shape::Table(button_table) = button.shape() else {
            self.warn(
                path,
                format!("{label}.button"),
                WarningReason::Ignored,
                None,
            );
            return Ok(None);
        };
        let button_keys = keys_of(&button_table).map_err(|error| Rejection::at(path, error))?;
        let mut actions = 0;
        for key in &button_keys {
            if let KeyShape::Str(bytes) = key {
                let name = String::from_utf8_lossy(bytes).into_owned();
                if !["label", "open_with", "open_uri", "open"].contains(&name.as_str()) {
                    self.warn(
                        path,
                        format!("{label}.button.{name}"),
                        WarningReason::UnknownKey,
                        None,
                    );
                    return Ok(None);
                }
            }
        }
        let mut action = None;
        if !matches!(
            button_table
                .get("open_with")
                .map_err(|error| Rejection::at(path, error.0))?
                .shape(),
            Shape::Nil
        ) {
            actions += 1;
            let role = self.checked_string(
                &button_table,
                path,
                "open_with",
                &format!("{label}.button.open_with"),
                false,
            )?;
            let Some(role) = role.and_then(|role| view_model::action::Role::parse(&role)) else {
                self.warn(
                    path,
                    format!("{label}.button.open_with"),
                    WarningReason::InvalidToken,
                    None,
                );
                return Ok(None);
            };
            action = Some(RowAction::OpenWith(role));
        }
        if !matches!(
            button_table
                .get("open_uri")
                .map_err(|error| Rejection::at(path, error.0))?
                .shape(),
            Shape::Nil
        ) {
            actions += 1;
            let field = self.checked_string(
                &button_table,
                path,
                "open_uri",
                &format!("{label}.button.open_uri"),
                false,
            )?;
            let Some(field) = field.and_then(|field| FieldRef::from_str(&field).ok()) else {
                self.warn(
                    path,
                    format!("{label}.button.open_uri"),
                    WarningReason::InvalidToken,
                    None,
                );
                return Ok(None);
            };
            action = Some(RowAction::OpenUri(field));
        }
        if !matches!(
            button_table
                .get("open")
                .map_err(|error| Rejection::at(path, error.0))?
                .shape(),
            Shape::Nil
        ) {
            actions += 1;
            if !matches!(
                button_table
                    .get("open")
                    .map_err(|error| Rejection::at(path, error.0))?
                    .shape(),
                Shape::Bool(true)
            ) {
                self.warn(
                    path,
                    format!("{label}.button.open"),
                    WarningReason::InvalidToken,
                    None,
                );
                return Ok(None);
            }
            action = Some(RowAction::Open);
        }
        if actions != 1 {
            self.warn(
                path,
                format!("{label}.button"),
                WarningReason::Ignored,
                None,
            );
            return Ok(None);
        }
        let button_label = self
            .checked_string(
                &button_table,
                path,
                "label",
                &format!("{label}.button.label"),
                false,
            )?
            .unwrap_or_default();
        Ok(action.map(|action| RowButton {
            label: button_label,
            action,
        }))
    }

    fn ensure_name_first(
        &mut self,
        path: &ElementPath,
        columns: &mut Vec<ColumnSpec>,
    ) -> Result<(), Rejection> {
        let name_at = columns
            .iter()
            .position(|column| column.button.is_none() && column.field == FieldRef::Name);
        match name_at {
            Some(0) => Ok(()),
            Some(index) => {
                let column = columns.remove(index);
                columns.insert(0, column);
                self.warn(path, "columns", WarningReason::NameColumnMoved, None);
                Ok(())
            }
            None => {
                columns.insert(
                    0,
                    ColumnSpec {
                        field: FieldRef::Name,
                        label: None,
                        // The inserted column is the default `name` column of
                        // Table 11.1: width 3, align start, no label (R12.4).
                        width: NonZeroU16::new(3).unwrap_or(NonZeroU16::MIN),
                        align: ColumnAlign::Start,
                        button: None,
                        ..ColumnSpec::default()
                    },
                );
                self.warn(path, "columns", WarningReason::NameColumnInserted, None);
                Ok(())
            }
        }
    }

    fn field_ref<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
        key: &str,
    ) -> Result<Option<FieldRef>, Rejection> {
        let Some(text) = self.checked_string(table, path, key, key, false)? else {
            return Ok(None);
        };
        FieldRef::from_str(&text).map(Some).map_err(|_| {
            Rejection::at(
                path,
                format!("property `{key}` is not a field reference: {text:?}"),
            )
        })
    }

    fn required_field_ref<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
        key: &str,
        index: usize,
    ) -> Result<FieldRef, Rejection> {
        match self.checked_string(table, path, key, &format!("columns[{index}].{key}"), false)? {
            None => Err(Rejection::at(
                path,
                format!("missing required property `columns[{index}].{key}`"),
            )),
            Some(text) => FieldRef::from_str(&text).map_err(|_| {
                Rejection::at(
                    path,
                    format!("`columns[{index}].{key}` is not a field reference: {text:?}"),
                )
            }),
        }
    }

    fn sort<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
    ) -> Result<Option<SortSpec>, Rejection> {
        let value = table
            .get("sort")
            .map_err(|error| Rejection::at(path, error.0))?;
        let Shape::Table(sort) = value.shape() else {
            if matches!(value.shape(), Shape::Nil) {
                return Ok(None);
            }
            return Err(Rejection::at(
                path,
                format!(
                    "property `sort` must be a table, found {}",
                    type_name(&value)
                ),
            ));
        };
        let by = match self.checked_string(&sort, path, "by", "sort.by", false)? {
            Some(text) => FieldRef::from_str(&text).map_err(|_| {
                Rejection::at(
                    path,
                    format!("`sort.by` is not a field reference: {text:?}"),
                )
            })?,
            None => return Err(Rejection::at(path, "missing required property `sort.by`")),
        };
        let dir = match self.checked_string(&sort, path, "dir", "sort.dir", false)? {
            Some(name) => SortDir::from_name(&name).ok_or_else(|| {
                Rejection::at(path, format!("`sort.dir` is not a SortDir token: {name:?}"))
            })?,
            None => SortDir::Asc,
        };
        for key in keys_of(&sort).map_err(|error| Rejection::at(path, error))? {
            if let KeyShape::Str(bytes) = key {
                let name = String::from_utf8_lossy(&bytes).into_owned();
                if name != "by" && name != "dir" {
                    self.warn(
                        path,
                        format!("sort.{name}"),
                        WarningReason::UnknownKey,
                        None,
                    );
                }
            }
        }
        Ok(Some(SortSpec { by, dir }))
    }

    fn groups<S: Source>(
        &mut self,
        table: &S,
        path: &ElementPath,
    ) -> Result<Option<Vec<Group>>, Rejection> {
        let value = table
            .get("groups")
            .map_err(|error| Rejection::at(path, error.0))?;
        let Shape::Table(groups) = value.shape() else {
            if matches!(value.shape(), Shape::Nil) {
                return Ok(None);
            }
            return Err(Rejection::at(
                path,
                format!(
                    "property `groups` must be a sequence of tables, found {}",
                    type_name(&value)
                ),
            ));
        };
        let keys = keys_of(&groups).map_err(|error| Rejection::at(path, error))?;
        let sequence = Sequence::from_keys(&keys);
        let mut result = Vec::with_capacity(sequence.length.min(ELEMENT_LIMIT));
        for index in 1..=sequence.length {
            let group = groups
                .index(index as i64)
                .map_err(|error| Rejection::at(path, error.0))?;
            let Shape::Table(group_table) = group.shape() else {
                return Err(Rejection::at(
                    path,
                    format!(
                        "`groups[{index}]` must be a table, found {}",
                        type_name(&group)
                    ),
                ));
            };
            let id = self
                .checked_string(
                    &group_table,
                    path,
                    "id",
                    &format!("groups[{index}].id"),
                    false,
                )?
                .ok_or_else(|| {
                    Rejection::at(
                        path,
                        format!("missing required property `groups[{index}].id`"),
                    )
                })?;
            let title = self
                .checked_string(
                    &group_table,
                    path,
                    "title",
                    &format!("groups[{index}].title"),
                    false,
                )?
                .ok_or_else(|| {
                    Rejection::at(
                        path,
                        format!("missing required property `groups[{index}].title`"),
                    )
                })?;
            let ids_value = group_table
                .get("ids")
                .map_err(|error| Rejection::at(path, error.0))?;
            let Shape::Table(ids_table) = ids_value.shape() else {
                return Err(Rejection::at(
                    path,
                    format!("missing required property `groups[{index}].ids`"),
                ));
            };
            let id_keys = keys_of(&ids_table).map_err(|error| Rejection::at(path, error))?;
            let id_sequence = Sequence::from_keys(&id_keys);
            let mut ids = Vec::with_capacity(id_sequence.length.min(ELEMENT_LIMIT));
            for position in 1..=id_sequence.length {
                let member = ids_table
                    .index(position as i64)
                    .map_err(|error| Rejection::at(path, error.0))?;
                let Shape::Str(bytes) = member.shape() else {
                    return Err(Rejection::at(
                        path,
                        format!(
                            "`groups[{index}].ids[{position}]` must be a string, found {}",
                            type_name(&member)
                        ),
                    ));
                };
                if bytes.len() > STRING_LIMIT {
                    return Err(Rejection::at(
                        path,
                        format!(
                            "`groups[{index}].ids[{position}]` is longer than {STRING_LIMIT} bytes"
                        ),
                    ));
                }
                let text = match String::from_utf8(bytes.to_vec()) {
                    Ok(text) => text,
                    Err(error) => {
                        self.warn(
                            path,
                            format!("groups[{index}].ids[{position}]"),
                            WarningReason::InvalidUtf8,
                            None,
                        );
                        String::from_utf8_lossy(error.as_bytes()).into_owned()
                    }
                };
                ids.push(view_model::action::SessionId::new(text));
            }
            for key in keys_of(&group_table).map_err(|error| Rejection::at(path, error))? {
                if let KeyShape::Str(bytes) = key {
                    let name = String::from_utf8_lossy(&bytes).into_owned();
                    if !["id", "title", "ids"].contains(&name.as_str()) {
                        self.warn(
                            path,
                            format!("groups[{index}].{name}"),
                            WarningReason::UnknownKey,
                            None,
                        );
                    }
                }
            }
            result.push(Group { id, title, ids });
        }
        Ok(Some(result))
    }
}

trait Token: Sized {
    fn from_name(name: &str) -> Option<Self>;
    fn kind() -> &'static str;
}

macro_rules! tokens {
    ($($type:ty => $kind:literal),* $(,)?) => {
        $(impl Token for $type {
            fn from_name(name: &str) -> Option<Self> {
                <$type>::from_name(name)
            }
            fn kind() -> &'static str {
                $kind
            }
        })*
    };
}

tokens!(
    Space => "Space",
    Align => "Align",
    SurfaceTone => "SurfaceTone",
    ScrollDirection => "ScrollDirection",
    TextSize => "TextSize",
    Tone => "Tone",
    Weight => "Weight",
    IconName => "IconName",
    ButtonStyle => "ButtonStyle",
    ColumnAlign => "ColumnAlign",
    SortDir => "SortDir",
    TileSize => "TileSize",
    ImageSize => "ImageSize",
);

/// The sequence part of one table: the integer keys `1..=n`.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Sequence {
    pub(super) length: usize,
}

impl Sequence {
    pub(super) fn from_keys(keys: &[KeyShape]) -> Self {
        let integers: HashSet<i64> = keys
            .iter()
            .filter_map(|key| match key {
                KeyShape::Integer(value) => Some(*value),
                _ => None,
            })
            .collect();
        let mut length = 0_usize;
        while integers.contains(&(length as i64 + 1)) {
            length += 1;
        }
        Self { length }
    }
}

pub(super) fn keys_of<S: Source>(source: &S) -> Result<Vec<KeyShape>, String> {
    source
        .keys()
        .map_err(|error| format!("the table cannot be read: {}", error.0))
}

fn default_width(field: &FieldRef) -> u16 {
    if matches!(field, FieldRef::Name) {
        3
    } else {
        1
    }
}

fn default_align(field: &FieldRef) -> ColumnAlign {
    if matches!(field, FieldRef::Size) {
        ColumnAlign::End
    } else {
        ColumnAlign::Start
    }
}
