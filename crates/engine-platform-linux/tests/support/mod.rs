//! Test support for `engine-platform-linux`: a [`FixtureFactory`] that builds
//! fixtures on real Linux temporary directories, plus the capability probe the
//! Linux tests share.
//!
//! This is test infrastructure, not public API. It has no dependency beyond
//! `std`, `tempfile`, and the `testing` feature of `engine-fs-local`.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use rustix::fs::{FileType, Mode, mknodat};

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
            extra: Vec::new(),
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
                FixtureNode::Special { path } => {
                    let full = root.join(path);
                    make_parent(&full);
                    make_fifo(&full);
                }
                FixtureNode::ReadOnlyFile { path, bytes } => {
                    let full = root.join(path);
                    make_parent(&full);
                    fs::write(&full, bytes).expect("test setup: write read-only file");
                    fs::set_permissions(&full, fs::Permissions::from_mode(0o444))
                        .expect("test setup: make file read-only");
                }
                FixtureNode::OtherDevice { path } => {
                    let full = root.join(path);
                    if let Some(parent) = full.parent() {
                        fs::create_dir_all(parent).expect("test setup: create parent dir");
                    }
                    // A directory of its own on `/dev/shm`, reached through a
                    // symlink at the fixture path, so a rename into it crosses
                    // devices.
                    let shm = tempfile::TempDir::new_in("/dev/shm")
                        .expect("test setup: temp dir on /dev/shm");
                    guard.extra.push(shm);
                    std::os::unix::fs::symlink(shm_path(&guard), &full)
                        .expect("test setup: other-device symlink");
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
    /// Directories on another filesystem, removed with the guard.
    extra: Vec<tempfile::TempDir>,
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

    let cross_device = shm_is_another_device(path);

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
        operations: true,
        special_files: true,
        cross_device,
        // Real-disk factories never let the suite use the user's Trash.
        trash: false,

        faults: false,
    }
}

/// Whether `/dev/shm` is a directory on a different device from `path`.
fn shm_is_another_device(path: &Path) -> bool {
    let (Ok(shm), Ok(here)) = (fs::metadata("/dev/shm"), fs::metadata(path)) else {
        println!("cross-device cases skipped: /dev/shm is not available");
        return false;
    };
    if !shm.is_dir() {
        println!("cross-device cases skipped: /dev/shm is not a directory");
        return false;
    }
    if shm.dev() == here.dev() {
        println!("cross-device cases skipped: /dev/shm is on the same device as the fixture");
        return false;
    }
    true
}

/// The path of the guard's most recent `/dev/shm` directory.
fn shm_path(guard: &FixtureGuard) -> PathBuf {
    guard
        .extra
        .last()
        .map(|dir| dir.path().to_path_buf())
        .unwrap_or_default()
}

/// Creates a FIFO at `path`.
fn make_fifo(path: &Path) {
    mknodat(
        rustix::fs::CWD,
        path,
        FileType::Fifo,
        Mode::from_bits_truncate(0o644),
        0,
    )
    .unwrap_or_else(|err| panic!("test setup: cannot create FIFO {}: {err}", path.display()));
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
