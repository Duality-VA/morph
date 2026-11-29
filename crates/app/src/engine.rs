//! Building the Shell's engine: `LocalFs` over the compile-time platform.
//!
//! The platform is chosen with `cfg` when the binary is built, so no runtime
//! switch and no feature flag decides what a release uses (Requirement 2.4).

use std::sync::Arc;

use engine_core::{ProviderId, Vfs};
use engine_fs_local::provider::LocalFs;
use engine_fs_local::spi::PlatformFs;

/// The provider id the Shell's engine reports, and the id every path it
/// accepts must carry.
pub const PROVIDER_ID: &str = "local";

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
compile_error!("morph runs on Linux and Windows only");

/// The local filesystem as an object-safe [`Vfs`].
///
/// The returned value is `Send + Sync`, owns no OS handle of its own beyond
/// what the platform keeps internally, and is shared as an `Arc` by the Shell
/// and by the plugin host's `fs.*` access (Requirement 2.9).
#[must_use]
pub fn local_vfs() -> Arc<dyn Vfs> {
    Arc::new(LocalFs::new(ProviderId::new(PROVIDER_ID), platform()))
}

/// The platform this build runs on.
#[cfg(target_os = "linux")]
fn platform() -> Arc<dyn PlatformFs> {
    Arc::new(engine_platform_linux::LinuxPlatform::new())
}

/// The platform this build runs on.
#[cfg(target_os = "windows")]
fn platform() -> Arc<dyn PlatformFs> {
    Arc::new(engine_platform_windows::WindowsPlatform::new())
}
