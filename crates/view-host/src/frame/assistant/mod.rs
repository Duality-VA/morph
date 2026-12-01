//! The assistant panel: state, messages, reducer and Iced rendering.
//!
//! The panel is host code. It draws beside the view area and never replaces it,
//! and all of its behaviour stays in this module so the shared frame files only
//! carry mechanical hooks (Requirement 32.1).
//!
//! The architecture is `docs/specs/view.md` and `.kiro/specs/ai-panel/design.md`.

pub(crate) mod cards;
pub(crate) mod kit;
pub mod markdown;
pub mod message;
pub(crate) mod project;
pub mod reduce;
pub(crate) mod screens;
pub mod state;
pub(crate) mod timeline;
pub(crate) mod ui;

pub use markdown::{LinkTarget, file_link, is_openable_link, link_target};
pub use message::{PanelMessage, ProjectMessage};
pub use reduce::{KeyOutcome, PanelEffect, key, reduce, text_editing_focused};
pub use state::{
    Catalog, ChatState, ComposerAction, ContextItem, EditorContent, GrantRow, HistoryRow,
    KeyProjection, PANEL_DEFAULT_WIDTH, PANEL_MAX_WIDTH, PANEL_MIN_WIDTH, PanelFocus, PanelLayout,
    PanelPopover, PanelScreen, PanelState, PrivacyRow, ProviderFields, STEP_OUTPUT_LIMIT,
    ScrollState, SetupState, SetupStep, SetupValidation, TruncatedOutput, TurnEnd, VIEW_MIN_WIDTH,
    default_base_url, matching_models, panel_layout, step_output_text, truncate_step_output,
    valid_base_url,
};
