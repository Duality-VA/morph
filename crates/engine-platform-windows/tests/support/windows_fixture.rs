//! `WindowsFixtureFactory`: materialises `Fixture` trees on real NTFS and runs
//! the shared contract suite against `WindowsPlatform`.
//!
//! Test infrastructure, not public API. Deliberately does the unfriendly things
//! the suite needs: hidden attributes, junctions and symlinks, an ACL-denied
//! directory, and a name that is not valid Unicode.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use engine_fs_local::testing::{
    Capabilities, Fixture, FixtureChange, FixtureEnv, FixtureFactory, FixtureNode, apply_on_disk,
};
use engine_platform_windows::WindowsPlatform;

/// `FILE_ATTRIBUTE_HIDDEN`
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;

// ---------------------------------------------------------------------------
// Scratch directory with ACL cleanup
// ---------------------------------------------------------------------------

/// A unique temporary directory that removes itself, un-denying any directory
/// first so deletion can succeed.
struct Scratch {
    path: PathBuf,
    denied: Vec<PathBuf>,
}

impl Scratch {
    fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let name = format!(
            "morph-win-{}-{}-{nanos}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).expect("test setup: cannot create a unique temp dir");
        let path = fs::canonicalize(&path).expect("test setup: cannot canonicalize the temp dir");
        Self {
            path,
            denied: Vec::new(),
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A denied directory cannot be deleted by its owner, so lift the deny
        // first. Failures are ignored: the directory is disposable either way.
        for dir in &self.denied {
            let _ = allow(dir);
        }
        let _ = fs::remove_dir_all(&self.path);
    }
}

// ---------------------------------------------------------------------------
// Fixture primitives
// ---------------------------------------------------------------------------

fn current_user() -> Option<String> {
    std::env::var("USERNAME")
        .ok()
        .filter(|name| !name.is_empty())
}

/// Denies this user access to `dir`, so opening it fails with a permission
/// error. Returns whether the deny was applied.
fn deny(dir: &Path) -> bool {
    let Some(user) = current_user() else {
        return false;
    };
    Command::new("icacls")
        .arg(dir)
        .arg("/deny")
        .arg(format!("{user}:(OI)(CI)(F)"))
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// Lifts a deny added by [`deny`].
fn allow(dir: &Path) -> bool {
    let Some(user) = current_user() else {
        return false;
    };
    Command::new("icacls")
        .arg(dir)
        .arg("/remove:d")
        .arg(user)
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// Writes a file, setting the hidden attribute when asked.
fn write_file(path: &Path, bytes: &[u8], hidden: bool) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    if hidden {
        options.attributes(FILE_ATTRIBUTE_HIDDEN);
    }
    options.open(path)?.write_all(bytes)
}

/// Creates a symlink, choosing the file or directory flavour from the target.
fn make_symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

/// Clears the write bit so the platform reports the file as read-only.
fn make_readonly(path: &Path) {
    if let Ok(meta) = fs::metadata(path) {
        let mut permissions = meta.permissions();
        permissions.set_readonly(true);
        let _ = fs::set_permissions(path, permissions);
    }
}

fn make_parent(path: &Path) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
}

// ---------------------------------------------------------------------------
// Capability probe
// ---------------------------------------------------------------------------

/// Finds out what this host can express, by trying it in a scratch directory.
fn probe_capabilities() -> Capabilities {
    let mut scratch = Scratch::new();

    // A file symlink needs SeCreateSymbolicLinkPrivilege, which is granted by
    // Developer Mode or an elevated shell but not by default.
    let target_file = scratch.path.join("probe-file");
    let _ = fs::write(&target_file, b"probe");
    let symlinks = make_symlink(&target_file, &scratch.path.join("probe-file-link")).is_ok();

    // Windows 11 24H2+ can create a symlink and still refuse to traverse it
    // (ERROR_UNTRUSTED_MOUNT_POINT), so traversal is its own property.
    let target_dir = scratch.path.join("probe-dir");
    let _ = fs::create_dir(&target_dir);
    let dir_link = scratch.path.join("probe-dir-link");
    let symlink_traversal =
        make_symlink(&target_dir, &dir_link).is_ok() && fs::read_dir(&dir_link).is_ok();

    // A process that can read any directory (an elevated shell) cannot observe
    // a denial, so the probe checks that opening really fails.
    let locked = scratch.path.join("probe-locked");
    let permission_denied =
        fs::create_dir(&locked).is_ok() && deny(&locked) && fs::read_dir(&locked).is_err();
    scratch.denied.push(locked);

    // Unpaired surrogates are legal in NTFS names and legal in OsString.
    let raw = scratch.path.join(Fixture::raw_name("probe"));
    let non_utf8_names = write_file(&raw, b"", false).is_ok() && raw.exists();

    Capabilities {
        symlinks,
        symlink_traversal,
        permission_denied,
        non_utf8_names,
        // `WindowsPlatform::roots` reports the real machine's roots, so the
        // suite must not expect exactly one.
        controlled_roots: false,
        // `WindowsPlatform` implements `watch` over `notify`.
        watch: true,
        operations: true,
        // A FIFO is not expressible on NTFS, and the VM has one volume.
        special_files: false,
        cross_device: false,
        // The suite must never fill the user's Recycle Bin.
        trash: false,

        faults: false,
    }
}

// ---------------------------------------------------------------------------
// The factory
// ---------------------------------------------------------------------------

/// Builds fixtures on real NTFS. Each `build` gets its own directory, removed
/// when the returned environment is dropped.
#[derive(Debug, Clone, Copy)]
pub struct WindowsFixtureFactory {
    capabilities: Capabilities,
}

impl WindowsFixtureFactory {
    /// A factory whose capabilities were probed on this host.
    pub fn new() -> Self {
        Self {
            capabilities: probe_capabilities(),
        }
    }
}

impl Default for WindowsFixtureFactory {
    fn default() -> Self {
        Self::new()
    }
}

impl FixtureFactory for WindowsFixtureFactory {
    type Platform = WindowsPlatform;

    fn build(&self, fixture: &Fixture) -> FixtureEnv<WindowsPlatform> {
        let mut scratch = Scratch::new();
        let root = scratch.path.clone();
        let mut denied = Vec::new();

        for node in fixture.nodes() {
            match node {
                FixtureNode::Dir { path } => {
                    fs::create_dir_all(root.join(path)).expect("test setup: create dir");
                }
                FixtureNode::File {
                    path,
                    bytes,
                    hidden,
                } => {
                    let full = root.join(path);
                    make_parent(&full);
                    write_file(&full, bytes, *hidden).expect("test setup: write file");
                }
                FixtureNode::Symlink { path, target } => {
                    if self.capabilities.symlinks {
                        let full = root.join(path);
                        make_parent(&full);
                        make_symlink(&root.join(target), &full).expect("test setup: symlink");
                    }
                }
                FixtureNode::Denied { path } => {
                    let full = root.join(path);
                    fs::create_dir_all(&full).expect("test setup: create denied dir");
                    denied.push(full);
                }
                FixtureNode::Special { .. } | FixtureNode::OtherDevice { .. } => {
                    // The capabilities say `false`, so the suite never sends
                    // these; ignore one defensively.
                }
                FixtureNode::ReadOnlyFile { path, bytes } => {
                    let full = root.join(path);
                    make_parent(&full);
                    write_file(&full, bytes, false).expect("test setup: write file");
                    make_readonly(&full);
                }
                FixtureNode::RawName {
                    dir: parent,
                    stem,
                    bytes,
                } => {
                    if self.capabilities.non_utf8_names {
                        let parent = root.join(parent);
                        fs::create_dir_all(&parent).expect("test setup: create dir");
                        write_file(&parent.join(Fixture::raw_name(stem)), bytes, false)
                            .expect("test setup: write raw-name file");
                    }
                }
            }
        }

        // Deny last: no later node needs to enter a locked directory.
        if self.capabilities.permission_denied {
            for path in denied {
                assert!(deny(&path), "test setup: cannot deny {}", path.display());
                scratch.denied.push(path);
            }
        }

        FixtureEnv::new(WindowsPlatform::new(), root).with_guard(scratch)
    }

    fn capabilities(&self) -> Capabilities {
        self.capabilities
    }

    /// Applies a change with `std::fs`, so the platform sees a real file.
    fn apply(
        &self,
        env: &FixtureEnv<WindowsPlatform>,
        change: &FixtureChange,
    ) -> Result<(), String> {
        apply_on_disk(env.root(), change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_are_probed_without_panicking() {
        let factory = WindowsFixtureFactory::new();
        let capabilities = factory.capabilities();
        // Nothing is asserted about the values: they depend on privileges and
        // on the OS build. The probe must simply finish and produce a report.
        let _ = capabilities;
    }

    #[test]
    fn a_fixture_is_materialised_on_disk() {
        let factory = WindowsFixtureFactory::new();
        let fixture = Fixture::new().dir("a").file("a/x.txt", b"12345678");
        let env = factory.build(&fixture);

        assert!(env.path("a").is_dir());
        assert_eq!(fs::read(env.path("a/x.txt")).expect("read"), b"12345678");
        assert!(env.root().is_absolute());
    }
}
