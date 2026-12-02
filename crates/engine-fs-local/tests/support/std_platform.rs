//! `StdPlatform`: a throwaway `std::fs` implementation of `PlatformFs`, and a
//! `FixtureFactory` that builds fixtures on a real temporary directory.
//!
//! This is test infrastructure, not public API. It exists to show that the
//! contract suite is not specific to `FakePlatform`. It does not try to be a
//! production platform: it has no long-path handling, no drive enumeration,
//! and no tuning.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use engine_core::{EntryKind, RootKind};
use engine_fs_local::spi::{
    DirCursor, PlatformEntry, PlatformError, PlatformFs, PlatformMeta, PlatformRead,
    PlatformResult, PlatformRoot,
};
use engine_fs_local::testing::{Capabilities, Fixture, FixtureEnv, FixtureFactory, FixtureNode};

/// The Windows hidden attribute, `FILE_ATTRIBUTE_HIDDEN`.
#[cfg(windows)]
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;

// ---------------------------------------------------------------------------
// The platform
// ---------------------------------------------------------------------------

/// A `PlatformFs` over `std::fs`. It offers a fixed list of roots.
#[derive(Debug, Clone)]
pub struct StdPlatform {
    roots: Vec<PathBuf>,
}

impl StdPlatform {
    /// A platform whose `roots()` are exactly `roots`, in order.
    pub fn new(roots: Vec<PathBuf>) -> Self {
        Self { roots }
    }
}

/// Whether the platform considers the entry hidden: a leading dot on Unix and
/// the hidden attribute on Windows.
fn is_hidden(name: Option<&OsStr>, md: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let _ = md;
        name.is_some_and(|n| n.as_bytes().starts_with(b"."))
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        let _ = name;
        md.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (name, md);
        false
    }
}

/// Converts `std` metadata of `path` (read without following a final symlink)
/// into `PlatformMeta`.
fn meta_from(path: &Path, md: &fs::Metadata) -> PlatformMeta {
    let file_type = md.file_type();
    let kind = if file_type.is_symlink() {
        EntryKind::Symlink
    } else if file_type.is_dir() {
        EntryKind::Directory
    } else if file_type.is_file() {
        EntryKind::File
    } else {
        EntryKind::Other
    };
    let link_target = if kind == EntryKind::Symlink {
        fs::read_link(path).ok()
    } else {
        None
    };
    PlatformMeta {
        kind,
        size: Some(md.len()),
        modified: md.modified().ok(),
        created: md.created().ok(),
        accessed: md.accessed().ok(),
        readonly: md.permissions().readonly(),
        hidden: is_hidden(path.file_name(), md),
        link_target,
        // A `std`-only double cannot read a link's stored name; it makes no
        // claim, exactly as a real platform may.
        details: Default::default(),
        on_disk_name: None,
    }
}

/// A directory enumeration over `std::fs::ReadDir`.
struct StdCursor {
    dir: PathBuf,
    entries: fs::ReadDir,
    done: bool,
}

impl DirCursor for StdCursor {
    fn next_batch(&mut self, max: usize) -> PlatformResult<Vec<PlatformEntry>> {
        let mut batch = Vec::new();
        while !self.done && batch.len() < max {
            match self.entries.next() {
                None => self.done = true,
                Some(Err(err)) => return Err(PlatformError::from_io(&err)),
                Some(Ok(entry)) => {
                    let name = entry.file_name();
                    // `DirEntry::metadata` does not follow a symlink. When it
                    // fails (for example the entry vanished), report no
                    // metadata and let EFL's own `lstat` classify the failure.
                    let meta = entry
                        .metadata()
                        .ok()
                        .map(|md| meta_from(&self.dir.join(&name), &md));
                    batch.push(PlatformEntry { name, meta });
                }
            }
        }
        Ok(batch)
    }
}

impl PlatformFs for StdPlatform {
    fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
        Ok(self
            .roots
            .iter()
            .map(|path| PlatformRoot {
                path: path.clone(),
                label: None,
                kind: RootKind::Filesystem,
            })
            .collect())
    }

    fn open_dir(&self, path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
        let entries = fs::read_dir(path).map_err(|e| PlatformError::from_io(&e))?;
        Ok(Box::new(StdCursor {
            dir: path.to_path_buf(),
            entries,
            done: false,
        }))
    }

    fn lstat(&self, path: &Path) -> PlatformResult<PlatformMeta> {
        let md = fs::symlink_metadata(path).map_err(|e| PlatformError::from_io(&e))?;
        Ok(meta_from(path, &md))
    }

    fn read_at(&self, path: &Path, offset: u64, max_bytes: u64) -> PlatformResult<PlatformRead> {
        // `metadata` follows symlinks. Checking it first makes a directory an
        // `IsDirectory` error on every host, including `max_bytes == 0`.
        let md = fs::metadata(path).map_err(|e| PlatformError::from_io(&e))?;
        if md.is_dir() {
            return Err(PlatformError::IsDirectory);
        }
        let mut file = File::open(path).map_err(|e| PlatformError::from_io(&e))?;
        let file_size = file
            .metadata()
            .map_err(|e| PlatformError::from_io(&e))?
            .len();
        if max_bytes == 0 || offset >= file_size {
            return Ok(PlatformRead {
                bytes: Vec::new(),
                file_size,
            });
        }
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| PlatformError::from_io(&e))?;
        // `offset < file_size`, so the subtraction cannot underflow, and the
        // limit cannot overflow whatever `max_bytes` is.
        let wanted = max_bytes.min(file_size - offset);
        let mut bytes = Vec::new();
        file.take(wanted)
            .read_to_end(&mut bytes)
            .map_err(|e| PlatformError::from_io(&e))?;
        Ok(PlatformRead { bytes, file_size })
    }

    fn canonicalize(&self, path: &Path) -> PlatformResult<PathBuf> {
        fs::canonicalize(path).map_err(|e| PlatformError::from_io(&e))
    }
}

// ---------------------------------------------------------------------------
// Temporary directories
// ---------------------------------------------------------------------------

/// A unique directory under the system temp dir, removed on drop.
///
/// Directories that the fixture made unreadable are made accessible again
/// before the removal, so that a `Denied` node does not leak a directory.
struct TempDir {
    path: PathBuf,
    denied: Vec<PathBuf>,
}

impl TempDir {
    fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let name = format!(
            "morph-efl-{}-{}-{nanos}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        // `create_dir` fails when the directory exists, so two environments
        // can never share one.
        fs::create_dir(&path).expect("test setup: cannot create a unique temp dir");
        // Resolve symlinks in the temp location (for example `/tmp` on macOS)
        // so the fixture root is already canonical.
        let path = fs::canonicalize(&path).expect("test setup: cannot canonicalize the temp dir");
        Self {
            path,
            denied: Vec::new(),
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for dir in &self.denied {
                let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o755));
            }
        }
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Makes `dir` fail with permission denied when opened. Returns whether the
/// host supports it.
#[cfg(unix)]
fn deny(dir: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o000)).is_ok()
}

#[cfg(not(unix))]
fn deny(_dir: &Path) -> bool {
    false
}

#[cfg(unix)]
fn make_symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn make_symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

#[cfg(not(any(unix, windows)))]
fn make_symlink(_target: &Path, _link: &Path) -> std::io::Result<()> {
    Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
}

/// Writes a file. A hidden file gets the hidden attribute on Windows. On Unix
/// the fixture's dot-prefixed name is what makes it hidden.
fn write_file(path: &Path, bytes: &[u8], hidden: bool) -> std::io::Result<()> {
    use std::io::Write;

    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(windows)]
    if hidden {
        use std::os::windows::fs::OpenOptionsExt;
        options.attributes(FILE_ATTRIBUTE_HIDDEN);
    }
    #[cfg(not(windows))]
    let _ = hidden;
    options.open(path)?.write_all(bytes)
}

fn make_readonly(path: &Path) {
    if let Ok(meta) = fs::metadata(path) {
        let mut permissions = meta.permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            permissions.set_mode(0o444);
        }
        #[cfg(not(unix))]
        permissions.set_readonly(true);
        let _ = fs::set_permissions(path, permissions);
    }
}

// ---------------------------------------------------------------------------
// The factory
// ---------------------------------------------------------------------------

/// Builds fixtures on real temporary directories. Each `build` gets its own
/// directory, which is removed when the returned environment is dropped.
#[derive(Debug, Clone, Copy)]
pub struct StdFactory {
    capabilities: Capabilities,
}

impl StdFactory {
    /// A factory whose capabilities were probed on this host.
    pub fn new() -> Self {
        Self {
            capabilities: probe_capabilities(),
        }
    }
}

/// Finds out what this host can express, by trying it in a scratch directory.
fn probe_capabilities() -> Capabilities {
    let mut scratch = TempDir::new();

    let target = scratch.path.join("probe-target");
    let symlinks = fs::create_dir(&target).is_ok()
        && make_symlink(&target, &scratch.path.join("probe-link")).is_ok();
    // Creating a symlink is not the same as being able to travel through one:
    // Windows 11 24H2 and later let an unprivileged process create a symlink
    // but refuse to traverse it (ERROR_UNTRUSTED_MOUNT_POINT, os error 448).
    // The traversal cases depend on traversal, so probe that property itself.
    let symlink_traversal = symlinks && fs::read_dir(scratch.path.join("probe-link")).is_ok();

    // A process that may read any directory (root) cannot see a denial. The
    // probe therefore checks that opening the denied directory really fails.
    let locked = scratch.path.join("probe-locked");
    let permission_denied =
        fs::create_dir(&locked).is_ok() && deny(&locked) && fs::read_dir(&locked).is_err();
    // Restore access so the scratch directory can be removed.
    scratch.denied.push(locked);

    let raw = scratch.path.join(Fixture::raw_name("probe"));
    let non_utf8_names = write_file(&raw, b"", false).is_ok() && raw.exists();

    Capabilities {
        symlinks,
        symlink_traversal,
        permission_denied,
        non_utf8_names,
        // `StdPlatform::roots` returns exactly the fixture root.
        controlled_roots: true,
        // `StdPlatform` keeps the default `PlatformFs::watch`, which returns
        // `Unsupported`, so watch cases are skipped with a reason.
        watch: false,
        // Every operation method keeps its default `Unsupported` body.
        operations: false,
        special_files: false,
        cross_device: false,
        trash: false,

        faults: false,
    }
}

impl FixtureFactory for StdFactory {
    type Platform = StdPlatform;

    fn build(&self, fixture: &Fixture) -> FixtureEnv<StdPlatform> {
        let mut dir = TempDir::new();
        let root = dir.path.clone();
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
                    let full = root.join(path);
                    make_parent(&full);
                    if self.capabilities.symlinks {
                        make_symlink(&root.join(target), &full).expect("test setup: symlink");
                    }
                }
                FixtureNode::Denied { path } => {
                    let full = root.join(path);
                    fs::create_dir_all(&full).expect("test setup: create denied dir");
                    denied.push(full);
                }
                // The operations capability is absent, so the suite never
                // sends these; a fixture may still carry one.
                FixtureNode::Special { .. } | FixtureNode::OtherDevice { .. } => {}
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
                    let parent = root.join(parent);
                    fs::create_dir_all(&parent).expect("test setup: create dir");
                    if self.capabilities.non_utf8_names {
                        write_file(&parent.join(Fixture::raw_name(stem)), bytes, false)
                            .expect("test setup: write raw-name file");
                    }
                }
            }
        }

        // Deny last, so that no later node needs to enter a locked directory.
        if self.capabilities.permission_denied {
            for path in denied {
                assert!(deny(&path), "test setup: cannot deny {}", path.display());
                dir.denied.push(path);
            }
        }

        FixtureEnv::new(StdPlatform::new(vec![root.clone()]), root).with_guard(dir)
    }

    fn capabilities(&self) -> Capabilities {
        self.capabilities
    }
}

/// Creates the parent directory of `path`, when it has one.
fn make_parent(path: &Path) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("test setup: create parent dir");
    }
}
