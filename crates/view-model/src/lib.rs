//! Plain view data shared by `plugin-host` and `view-host`.
//!
//! Why this file exists: the view schema, tokens, actions and formatters belong to
//! neither host alone. Keeping them here lets `plugin-host` build view definitions
//! without Iced and lets `view-host` render them without Lua.
//!
//! The architecture is `docs/specs/view.md`; the implementation plan is
//! `.kiro/specs/view-frame/tasks.md`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod action;
pub mod assistant;
pub mod attachment;
pub mod field;
pub mod filter;
pub mod format;
pub mod group;
pub mod icon;
pub mod layout;
pub mod markdown;
pub mod natural;
pub mod node;
pub mod palette;
pub mod preview;
pub mod project;
pub mod rules;
pub mod selection;
pub mod template;
pub mod tokens;
pub mod value;
