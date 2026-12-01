//! The Shell's Plugin_Project state, its files and its project record.
//!
//! The Draft belongs to a project, not to one Turn. This module owns the
//! per-window [`ProjectState`], the confined Draft IO, the Project_Store and
//! the Save/Revert paths. Everything that touches the disk runs on the
//! Async_Runtime; the Update_Function only holds plain data.

pub mod draft_io;
pub mod hash;
pub mod manifest;
pub mod starters;
pub mod store;
