//! The Shell's assistant panel wiring.
//!
//! The panel's own state and drawing live in `view-host`; this module intercepts
//! its messages, applies its persisted settings and leaves every other frame
//! message to the existing reducer (Requirement 32.2).

pub mod bridge;
pub mod commands;
pub mod memory;
pub mod plans;
pub mod plugins;
pub mod read_tools;
pub mod settings;
pub mod tools;
pub mod update;
