//! The fixed window frame: state, messages, metrics, pure component rules and the Iced view.

pub mod assistant;
pub mod breadcrumbs;
pub mod diagnostics;
pub mod dialog;
pub mod dropdown;
pub mod keymap;
pub mod message;
pub mod metrics;
pub mod notify;
pub mod overlay_ui;
pub mod places;
pub mod reduce;
pub mod settings;
pub(crate) mod settings_ui;
pub mod state;
pub mod status;
pub mod toolbar;
pub mod ui;

pub use assistant::{PanelFocus, PanelLayout, PanelMessage, PanelScreen, PanelState, panel_layout};
pub use ui::{
    chord_from_iced, run_effects, subscription, system_mode, system_theme, view, view_with_secret,
};
