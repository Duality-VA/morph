//! The assistant panel: state, messages, reducer and Iced rendering.
//!
//! The panel is host code. It draws beside the view area and never replaces it,
//! and all of its behaviour stays in this module so the shared frame files only
//! carry mechanical hooks (Requirement 32.1).
//!
//! The architecture is `docs/specs/view.md` and `.kiro/specs/ai-panel/design.md`.

pub(crate) mod cards;
/// Superseded by `cards.rs` and `screens.rs` after the MOR-27 merge; kept until
/// the panel content settles, so the older drawing code is not lost.
#[allow(dead_code)]
pub(crate) mod hints;
pub(crate) mod kit;
pub(crate) mod landing;
pub mod markdown;
pub mod message;
pub(crate) mod project;
pub(crate) mod project_reduce;
pub mod reduce;
pub(crate) mod screens;
pub mod state;
/// Superseded by `cards.rs` and `screens.rs` after the MOR-27 merge; kept until
/// the panel content settles, so the older drawing code is not lost.
#[allow(dead_code)]
pub(crate) mod timeline;
pub(crate) mod ui;

pub use markdown::{LinkTarget, file_link, is_openable_link, link_target};
pub use message::{PanelMessage, ProjectMessage};
pub use project_reduce::ProjectControls;
pub use reduce::{KeyOutcome, PanelEffect, key, reduce, text_editing_focused};
pub use state::{
    Catalog, ChatState, ComposerAction, ContextItem, EditorContent, GrantRow, HistoryRow,
    KeyProjection, LandingDialog, LandingState, PANEL_DEFAULT_WIDTH, PANEL_MAX_WIDTH,
    PANEL_MIN_WIDTH, PanelFocus, PanelLayout, PanelPopover, PanelScreen, PanelState, PrivacyRow,
    ProjectConfirm, ProviderFields, STEP_OUTPUT_LIMIT, ScrollState, SetupState, SetupStep,
    SetupValidation, TruncatedOutput, TurnEnd, VIEW_MIN_WIDTH, default_base_url, matching_models,
    panel_layout, step_output_text, truncate_step_output, valid_base_url,
};
