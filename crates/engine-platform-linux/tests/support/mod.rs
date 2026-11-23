//! Test support for `engine-platform-linux`: a [`FixtureFactory`] that builds
//! fixtures on real Linux temporary directories, plus the capability probe the
//! Linux tests share.
//!
//! This is test infrastructure, not public API. It has no dependency beyond
//! `std`, `tempfile`, and the `testing` feature of `engine-fs-local`.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use engine_fs_local::testing::{
    Capabilities, Fixture, FixtureChange, FixtureEnv, FixtureFactory, FixtureNode, apply_on_disk,
};
use engine_platform_linux::LinuxPlatform;

/// Whether `chmod 000` on a directory really stops this process from listing
/// it.
///
/// A process with `CAP_DAC_OVERRIDE` — root, including the `rust:1` CI image —
/// reads a mode-`000` directory anyway, so the denial cases cannot run there.
pub(crate) fn denial_capable() -> bool {
    let Ok(scratch) = tempfile::TempDir::new() else {
        return false;
    };
    let locked = scratch.path().join("locked");
    if fs::create_dir(&locked).is_err() || !deny(&locked) {
        return false;
    }
    let denied = fs::read_dir(&locked).is_err();
    // Restore access before the scratch directory is removed.
    restore(&locked);
    denied
}

/// Builds fixtures on real temporary directories. Each `build` gets its own
/// directory, which is removed when the returned environment is dropped.
#[derive(Debug, Clone, Copy)]
pub struct LinuxFixtureFactory {
    capabilities: Capabilities,
}

impl LinuxFixtureFactory {
    /// A factory whose capabilities were probed on this host once.
    pub fn new() -> Self {
        Self {
            capabilities: probe_capabilities(),
        }
    }
}

impl FixtureFactory for LinuxFixtureFactory {
    type Platform = LinuxPlatform;

    fn build(&self, fixture: &Fixture) -> FixtureEnv<LinuxPlatform> {
        let dir = tempfile::TempDir::new().expect("test setup: temp dir");
        // Resolve symlinks in the temp location, so the fixture root is already
        // canonical even when `$TMPDIR` goes through a symlink.
        let root = fs::canonicalize(dir.path()).expect("test setup: canonical temp dir");
        let mut guard = FixtureGuard {
            _dir: dir,
            denied: Vec::new(),
        };
        let mut denied = Vec::new();

        for node in fixture.nodes() {
            match node {
                FixtureNode::Dir { path } => {
                    fs::create_dir_all(root.join(path)).expect("test setup: create dir");
                }
                FixtureNode::File { path, bytes, .. } => {
                    // A hidden file already has a dot name on Linux; the
                    // `hidden` flag needs no extra work.
                    let full = root.join(path);
                    make_parent(&full);
                    fs::write(&full, bytes).expect("test setup: write file");
                }
                FixtureNode::Symlink { path, target } => {
                    let full = root.join(path);
                    make_parent(&full);
                    if self.capabilities.symlinks {
                        std::os::unix::fs::symlink(root.join(target), &full)
                            .expect("test setup: symlink");
                    }
                }
                FixtureNode::Denied { path } => {
                    let full = root.join(path);
                    fs::create_dir_all(&full).expect("test setup: create denied dir");
                    denied.push(full);
                }
                FixtureNode::RawName {
                    dir: parent,
                    stem,
                    bytes,
                } => {
                    let parent = root.join(parent);
                    fs::create_dir_all(&parent).expect("test setup: create dir");
                    if self.capabilities.non_utf8_names {
                        fs::write(parent.join(Fixture::raw_name(stem)), bytes)
                            .expect("test setup: write raw-name file");
                    }
                }
            }
        }

        // Denied last: no later node needs to enter a locked directory.
        if self.capabilities.permission_denied {
            for path in denied {
                assert!(deny(&path), "test setup: cannot deny {}", path.display());
                guard.denied.push(path);
            }
        }

        FixtureEnv::new(LinuxPlatform::new(), root).with_guard(guard)
    }

    fn capabilities(&self) -> Capabilities {
        self.capabilities
    }

    /// Applies a change with `std::fs`, so the platform sees a real file.
    fn apply(&self, env: &FixtureEnv<LinuxPlatform>, change: &FixtureChange) -> Result<(), String> {
        apply_on_disk(env.root(), change)
    }
}

/// Holds the temporary directory and restores access to denied directories
/// before the directory is removed on drop.
struct FixtureGuard {
    // Dropped after this guard's `Drop` body, which removes the tree.
    _dir: tempfile::TempDir,
    denied: Vec<PathBuf>,
}

impl Drop for FixtureGuard {
    fn drop(&mut self) {
        // `remove_dir_all` cannot descend into a mode-`000` directory, so the
        // tree would leak without this.
        for dir in &self.denied {
            restore(dir);
        }
    }
}

/// What this host can express, probed once in a scratch directory.
fn probe_capabilities() -> Capabilities {
    let scratch = tempfile::TempDir::new().expect("test setup: probe dir");
    let path = scratch.path();

    let target = path.join("probe-target");
    let symlinks = fs::create_dir(&target).is_ok()
        && std::os::unix::fs::symlink(&target, path.join("probe-link")).is_ok();
    // Creating a symlink is not the same as travelling through one, and the
    // identity case depends on traversal.
    let symlink_traversal = symlinks && fs::read_dir(path.join("probe-link")).is_ok();

    let raw = path.join(Fixture::raw_name("probe"));
    let non_utf8_names = fs::write(&raw, b"").is_ok() && raw.exists();

    Capabilities {
        symlinks,
        symlink_traversal,
        permission_denied: denial_capable(),
        non_utf8_names,
        // `LinuxPlatform::roots` reports the real roots, so the suite checks
        // root invariants only.
        controlled_roots: false,
        // `LinuxPlatform` implements `watch` with inotify.
        watch: true,
    }
}

/// Creates the parent directory of `path`, when it has one.
fn make_parent(path: &Path) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("test setup: create parent dir");
    }
}

/// Makes `dir` unlistable for a process without `CAP_DAC_OVERRIDE`.
fn deny(dir: &Path) -> bool {
    fs::set_permissions(dir, fs::Permissions::from_mode(0o000)).is_ok()
}

/// Restores a directory to mode `755`.
fn restore(dir: &Path) {
    let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o755));
}
