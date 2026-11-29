//! Morph: the application shell that wires the engine, the plugin host and the
//! frame together.
//!
//! The library target exists so that the end-to-end suite under `tests/e2e/` can
//! drive the `Update_Function` headlessly (`view_host` already depends on Iced,
//! so the library carries no Iced-free constraint beyond the reducer itself).

// The engine, plugin-host and view-host dependencies are declared now because the
// workspace-wide `unused_crate_dependencies` lint requires each one to be listed
// from the moment it is needed; the wiring tasks below consume them.
#![allow(unused_crate_dependencies)]

pub mod app;
pub mod command;
pub mod config;
pub mod engine;
pub mod message;
pub mod opener_impl;
pub mod settings;
pub mod state;
pub mod update;
pub mod visible;

/// Starts the application: the binary target calls this and nothing else.
///
/// # Errors
///
/// Fails when the startup values cannot be resolved or the window loop fails.
pub fn run(startup: crate::config::Startup) -> anyhow::Result<()> {
    app::run(startup)
}
