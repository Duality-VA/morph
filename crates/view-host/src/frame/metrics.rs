//! Fixed frame metrics from the design's visual specification.

/// Toolbar height in logical pixels.
pub const TOOLBAR_HEIGHT: u16 = 44;
/// Custom title-bar height in logical pixels.
pub const TITLE_BAR_HEIGHT: u16 = 36;
/// Width of one caption button (minimise, maximise, close).
pub const CAPTION_BUTTON_WIDTH: u16 = 46;
/// Path-bar height in logical pixels.
pub const PATH_BAR_HEIGHT: u16 = 42;
/// Size of the square buttons in the status bar.
pub const STATUS_BUTTON: u16 = 20;
/// Icon size inside a status-bar button, leaving 2 px of highlight round it.
pub const STATUS_BUTTON_ICON: u16 = 16;

/// The gap between a corner button and the window's bottom edge, which is
/// also used at the side and between the corner buttons, so the corner is
/// symmetric. 3 px also keeps the button's corner inside the window's
/// rounded corner.
pub const fn status_corner_gap() -> f32 {
    // The view card's own gap to the window edge, so a corner button's
    // highlight lines up with the card's right edge above it.
    VIEW_INSET as f32
}
/// Status-bar height in logical pixels.
/// The bar fits a corner button with the view card's gap above and below it.
pub const STATUS_BAR_HEIGHT: u16 = STATUS_BUTTON + 2 * VIEW_INSET;
/// Minimum window size in logical pixels.
pub const MIN_WINDOW: (f32, f32) = (900.0, 560.0);
/// Default window size in logical pixels.
pub const DEFAULT_WINDOW: (f32, f32) = (1200.0, 760.0);
/// Square icon-only toolbar button size.
pub const TOOLBAR_BUTTON: u16 = 32;
/// Height of a labelled toolbar button.
pub const TOOLBAR_LABEL_HEIGHT: u16 = 32;
/// Filter field width.
pub const FILTER_WIDTH: u16 = 200;
/// Text-field height.
pub const FIELD_HEIGHT: u16 = 32;
/// Divider hit area.
pub const DIVIDER_HIT: u16 = 6;
/// Divider line width.
pub const DIVIDER_WIDTH: u16 = 1;
/// Sidebar section header height.
pub const SECTION_HEADER_HEIGHT: u16 = 24;
/// Toolbar icon size.
pub const TOOLBAR_ICON: u16 = 18;
/// Path-bar icon size.
pub const PATH_BAR_ICON: u16 = 16;
/// Breadcrumb height; every crumb and the `…` menu share it.
pub const CRUMB_HEIGHT: u16 = FIELD_HEIGHT;
/// Horizontal padding inside one breadcrumb.
pub const CRUMB_PADDING: u16 = 6;
/// Home and drive icon size inside a breadcrumb. The icon pack draws inside a
/// 2 px margin of its 24-unit box, so 16 px reads as the label's cap height.
pub const CRUMB_ICON: u16 = 16;
/// Gap between a breadcrumb's icon and its label.
pub const CRUMB_ICON_GAP: u16 = 6;
/// Breadcrumb separator icon size.
pub const CRUMB_SEPARATOR_ICON: u16 = 12;
/// Horizontal padding inside a sidebar row; section headers use it too, so
/// their text lines up with the row icons.
pub const SIDEBAR_ROW_PADDING: u16 = 8;
/// Vertical gap between sidebar rows.
pub const SIDEBAR_ROW_GAP: u16 = 2;
/// Sidebar icon size.
pub const SIDEBAR_ICON: u16 = 16;
/// Status-bar icon size.
pub const STATUS_ICON: u16 = 14;
/// Popover-row icon size.
pub const POPOVER_ICON: u16 = 16;
/// Toolbar group separator width.
pub const TOOLBAR_SEPARATOR_WIDTH: u16 = 1;
/// Toolbar group separator height.
pub const TOOLBAR_SEPARATOR_HEIGHT: u16 = 16;
/// Toolbar group separator margin on each side.
pub const TOOLBAR_SEPARATOR_MARGIN: u16 = 6;
/// How long the pointer must rest on a control before its tooltip shows.
/// Long enough that tooltips stay out of the way while moving around and
/// only appear when someone stops to wonder what a control does.
pub const TOOLTIP_DELAY: std::time::Duration = std::time::Duration::from_secs(2);
/// Space between the view area's rounded card and the bars and sidebar
/// around it.
pub const VIEW_INSET: u16 = 4;
/// Space between the view card and the status bar; smaller than
/// `VIEW_INSET`, which the other three sides use.
pub const VIEW_INSET_BOTTOM: u16 = 1;
/// Space between the view card's outline and the list inside it.
pub const VIEW_CONTENT_INSET: u16 = 4;
/// Corner radius of the view area's card.
pub const VIEW_RADIUS: u16 = 8;
/// Focus ring width.
pub const FOCUS_RING: u16 = 2;
/// Minimum sidebar width.
pub const SIDEBAR_MIN: u16 = 160;
/// Maximum sidebar width.
pub const SIDEBAR_MAX: u16 = 360;
/// Collapsed sidebar width: the icon rail.
pub const SIDEBAR_COLLAPSED: u16 = 64;
/// Default sidebar width.
pub const SIDEBAR_DEFAULT: u16 = 220;
