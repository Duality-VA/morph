//! Iced rendering host and UI component catalog.
//!
//! Why this file exists: `view-model` describes views as plain data, and this crate
//! turns that data and the fixed window frame into Iced widgets. No Lua type and no
//! filesystem handle appears in its public API.
//!
//! The architecture is `docs/specs/view.md`; the implementation plan is
//! `.kiro/specs/view-frame/tasks.md`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod assets;
mod clipboard_image;
pub mod frame;
pub mod template;
pub mod theme;
pub mod view_area;
pub mod wording;

pub use assets::{Assets, INTER_BOLD, INTER_REGULAR};
pub use frame::message::*;
pub use frame::reduce::*;
pub use frame::settings::*;
pub use frame::state::*;
pub use frame::*;
pub use theme::*;
