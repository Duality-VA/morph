//! The data and traits a platform author supplies to run the contract suite.
//!
//! A [`Fixture`] describes a directory tree as data. A [`FixtureFactory`]
//! materialises it on one platform and returns a [`FixtureEnv`]: the platform,
//! the native root the fixture lives under, and a guard that cleans up when
//! the environment is dropped. The factory also reports what its environment
//! can express through [`Capabilities`], and the suite reports what it did
//! through a [`SuiteReport`].
//!
//! All fixture paths are relative to [`FixtureEnv::root`] and may use `/` as
//! the separator on every host.

use std::any::Any;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use crate::spi::{PlatformDiskSpace, PlatformFs};
use crate::testing::FakePlatform;

/// One item of a [`Fixture`].
///
/// Missing parent directories are created implicitly. When a node is added at
/// a path that already exists, the later node wins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixtureNode {
    /// A directory.
    Dir {
        /// Path relative to the environment root.
        path: PathBuf,
    },
    /// A regular file.
    File {
        /// Path relative to the environment root.
        path: PathBuf,
        /// The file content.
        bytes: Vec<u8>,
        /// Whether the platform must report the file as hidden. The factory
        /// never renames the file. Fixtures therefore give hidden files a
        /// name with a leading dot, which Linux needs, and a Windows factory
        /// additionally sets the hidden attribute.
        hidden: bool,
    },
    /// A symbolic link, never followed by the fixture itself.
    Symlink {
        /// Path of the link, relative to the environment root.
        path: PathBuf,
        /// Where the link points, relative to the environment root. The
        /// factory turns it into the absolute path of the target. It does not
        /// have to exist.
        target: PathBuf,
    },
    /// A directory that exists and is listed in its parent, but fails with
    /// permission denied when opened.
    Denied {
        /// Path relative to the environment root.
        path: PathBuf,
    },
    /// A special file: a FIFO on Linux, an `EntryKind::Other` node in the
    /// fake. A factory without `special_files` never receives one.
    Special {
        /// Path relative to the environment root.
        path: PathBuf,
    },
    /// A regular file the platform must report as read-only: mode `0o444` on
    /// Linux, the read-only attribute on Windows.
    ReadOnlyFile {
        /// Path relative to the environment root.
        path: PathBuf,
        /// The file content.
        bytes: Vec<u8>,
    },
    /// A directory that lives on a different filesystem from the root, so a
    /// rename into it crosses devices. A factory without `cross_device`
    /// never receives one.
    OtherDevice {
        /// Path relative to the environment root.
        path: PathBuf,
    },
    /// A file whose name is not valid Unicode on this host.
    ///
    /// The name is [`Fixture::raw_name`]`(stem)`.
    RawName {
        /// The directory that holds the file, relative to the environment
        /// root.
        dir: PathBuf,
        /// The readable start of the file name.
        stem: String,
        /// The file content.
        bytes: Vec<u8>,
    },
}

/// A directory tree described as data, built with chained methods.
///
/// ```
/// use engine_fs_local::testing::{Fixture, FixtureNode};
///
/// let fixture = Fixture::new()
///     .dir("a")
///     .file("a/x.txt", b"12345678")
///     .symlink("a/l", "a/x.txt");
/// assert_eq!(fixture.nodes().len(), 3);
/// assert!(matches!(fixture.nodes()[0], FixtureNode::Dir { .. }));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fixture {
    nodes: Vec<FixtureNode>,
    /// Volume capacities a disk-space-capable factory applies to its
    /// platform. Real-disk factories may ignore them.
    volumes: Vec<(PathBuf, PlatformDiskSpace)>,
}

impl Fixture {
    /// An empty fixture: just the environment root.
    pub fn new() -> Self {
        Self::default()
    }

    /// The nodes in the order they were added. A factory applies them in this
    /// order.
    pub fn nodes(&self) -> &[FixtureNode] {
        &self.nodes
    }

    /// Adds a directory.
    pub fn dir(mut self, path: impl AsRef<Path>) -> Self {
        self.nodes.push(FixtureNode::Dir {
            path: path.as_ref().to_path_buf(),
        });
        self
    }

    /// Adds a visible file.
    pub fn file(mut self, path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> Self {
        self.nodes.push(FixtureNode::File {
            path: path.as_ref().to_path_buf(),
            bytes: bytes.as_ref().to_vec(),
            hidden: false,
        });
        self
    }

    /// Adds a file that the platform must report as hidden.
    pub fn hidden_file(mut self, path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> Self {
        self.nodes.push(FixtureNode::File {
            path: path.as_ref().to_path_buf(),
            bytes: bytes.as_ref().to_vec(),
            hidden: true,
        });
        self
    }

    /// Adds a symlink at `path` pointing at `target`. Both are relative to
    /// the environment root.
    pub fn symlink(mut self, path: impl AsRef<Path>, target: impl AsRef<Path>) -> Self {
        self.nodes.push(FixtureNode::Symlink {
            path: path.as_ref().to_path_buf(),
            target: target.as_ref().to_path_buf(),
        });
        self
    }

    /// Adds a special file (a FIFO on Linux).
    pub fn special(mut self, path: impl AsRef<Path>) -> Self {
        self.nodes.push(FixtureNode::Special {
            path: path.as_ref().to_path_buf(),
        });
        self
    }

    /// Adds a read-only file.
    pub fn readonly_file(mut self, path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> Self {
        self.nodes.push(FixtureNode::ReadOnlyFile {
            path: path.as_ref().to_path_buf(),
            bytes: bytes.as_ref().to_vec(),
        });
        self
    }

    /// Adds a directory on another filesystem, when the factory has one.
    pub fn other_device(mut self, path: impl AsRef<Path>) -> Self {
        self.nodes.push(FixtureNode::OtherDevice {
            path: path.as_ref().to_path_buf(),
        });
        self
    }

    /// Adds a directory that cannot be opened.
    pub fn denied(mut self, path: impl AsRef<Path>) -> Self {
        self.nodes.push(FixtureNode::Denied {
            path: path.as_ref().to_path_buf(),
        });
        self
    }

    /// Adds a file in `dir` with the non-Unicode name
    /// [`Fixture::raw_name`]`(stem)`.
    pub fn raw_name_file(
        mut self,
        dir: impl AsRef<Path>,
        stem: &str,
        bytes: impl AsRef<[u8]>,
    ) -> Self {
        self.nodes.push(FixtureNode::RawName {
            dir: dir.as_ref().to_path_buf(),
            stem: stem.to_owned(),
            bytes: bytes.as_ref().to_vec(),
        });
        self
    }

    /// Adds `count` empty files to `dir`, named by [`Fixture::bulk_name`], and
    /// marks file `i` hidden when `hidden(i)` is true.
    ///
    /// Use it for the large directories that pagination cases need.
    pub fn bulk(
        mut self,
        dir: impl AsRef<Path>,
        count: usize,
        hidden: impl Fn(usize) -> bool,
    ) -> Self {
        let dir = dir.as_ref();
        for i in 0..count {
            self.nodes.push(FixtureNode::File {
                path: dir.join(Self::bulk_name(i)),
                bytes: Vec::new(),
                hidden: hidden(i),
            });
        }
        self
    }

    /// The name of file `index` created by [`Fixture::bulk`], such as
    /// `e00007`.
    pub fn bulk_name(index: usize) -> String {
        format!("e{index:05}")
    }

    /// The file name that [`FixtureNode::RawName`] uses for `stem`: `stem`
    /// followed by a byte or code unit that is not valid Unicode on this host.
    pub fn raw_name(stem: &str) -> OsString {
        FakePlatform::non_utf8_name(stem)
    }

    /// Configures the capacity of the volume that holds `path`.
    ///
    /// A factory whose platform implements [`PlatformFs::disk_space`] applies
    /// these values; others ignore them. `path` is relative to the
    /// environment root, like every fixture path. `available` may exceed
    /// `total`, so a case can check that the provider clamps the free figure.
    pub fn volume(mut self, path: impl AsRef<Path>, total: u64, available: u64) -> Self {
        self.volumes.push((
            path.as_ref().to_path_buf(),
            PlatformDiskSpace { total, available },
        ));
        self
    }

    /// The configured volumes, in the order they were added.
    pub fn volumes(&self) -> &[(PathBuf, PlatformDiskSpace)] {
        &self.volumes
    }
}

/// What a [`FixtureFactory`]'s environment can express.
///
/// A case that needs a capability the factory lacks is reported as skipped
/// with a reason, never as passed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// The environment can create symlinks.
    pub symlinks: bool,
    /// The environment can traverse a symlink it created: listing and
    /// statting through it succeed. Creating a symlink is not the same
    /// property — Windows 11 24H2 and later let an unprivileged process
    /// create a symlink but refuse to traverse it
    /// (`ERROR_UNTRUSTED_MOUNT_POINT`, os error 448).
    pub symlink_traversal: bool,
    /// The environment can make a directory fail with permission denied. A
    /// process running as root usually cannot.
    pub permission_denied: bool,
    /// The environment can hold file names that are not valid Unicode.
    pub non_utf8_names: bool,
    /// `roots()` reports exactly one root: [`FixtureEnv::root`]. Without this,
    /// the suite checks only invariants of the roots, not exact counts.
    pub controlled_roots: bool,
    /// The environment can open a working watch and change the tree while one
    /// is open, through [`FixtureFactory::apply`].
    pub watch: bool,
    /// The environment can run the file-operation cases: `create_dir`,
    /// `rename`, and the long operations.
    pub operations: bool,
    /// The environment can create a special file such as a FIFO.
    pub special_files: bool,
    /// The environment has a second filesystem a fixture directory can live
    /// on, so a cross-device rename can be produced.
    pub cross_device: bool,
    /// The environment has a restorable Trash the fixture may use. Real-disk
    /// factories report `false` on purpose: the suite must never fill the
    /// maintainer's Trash.
    pub trash: bool,
    /// The environment can inject a failure on a named platform operation, so
    /// the write-cleanup cases can run. Only the in-memory fake reports it.
    pub faults: bool,
}

impl Capabilities {
    /// Every capability. `FakePlatform` has them all.
    pub const fn all() -> Self {
        Self {
            symlinks: true,
            symlink_traversal: true,
            permission_denied: true,
            non_utf8_names: true,
            controlled_roots: true,
            watch: true,
            operations: true,
            special_files: true,
            cross_device: true,
            trash: true,
            faults: true,
        }
    }

    /// No capability.
    pub const fn none() -> Self {
        Self {
            symlinks: false,
            symlink_traversal: false,
            permission_denied: false,
            non_utf8_names: false,
            controlled_roots: false,
            watch: false,
            operations: false,
            special_files: false,
            cross_device: false,
            trash: false,
            faults: false,
        }
    }
}

/// One change to a materialised fixture.
///
/// Paths are relative to [`FixtureEnv::root`], like every fixture path. The
/// same value describes a change for an in-memory [`FakePlatform`], through
/// `FakePlatform::apply`, and for a real disk, through [`apply_on_disk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixtureChange {
    /// Adds a file with `bytes`.
    CreateFile {
        /// Path relative to the environment root.
        path: PathBuf,
        /// The file content.
        bytes: Vec<u8>,
        /// Whether the platform must report the file as hidden. A disk factory
        /// requires a final component starting with `.`.
        hidden: bool,
    },
    /// Adds one directory.
    CreateDir {
        /// Path relative to the environment root.
        path: PathBuf,
    },
    /// Replaces a file's entire content.
    Write {
        /// Path relative to the environment root.
        path: PathBuf,
        /// The new content.
        bytes: Vec<u8>,
    },
    /// Removes a file, or a directory together with everything below it.
    Remove {
        /// Path relative to the environment root.
        path: PathBuf,
    },
    /// Moves `from` to `to`, replacing an existing file at `to`.
    Rename {
        /// Source path, relative to the environment root.
        from: PathBuf,
        /// Destination path, relative to the environment root.
        to: PathBuf,
    },
}

impl FixtureChange {
    /// The change's kind and affected path, used in error messages.
    fn describe(&self) -> (&'static str, &Path) {
        match self {
            Self::CreateFile { path, .. } => ("CreateFile", path),
            Self::CreateDir { path } => ("CreateDir", path),
            Self::Write { path, .. } => ("Write", path),
            Self::Remove { path } => ("Remove", path),
            Self::Rename { from, .. } => ("Rename", from),
        }
    }
}

/// Applies `change` under `root` with `std::fs`.
///
/// Disk factories call this, so the same [`FixtureChange`] drives a real
/// directory and an in-memory fake. `root` is joined with each relative path.
/// A hidden `CreateFile` must already name its file with a final component
/// starting with `.`; it is rejected otherwise, because Linux has no other way
/// to make a file hidden and the fixture must mean the same thing on every
/// platform. On Windows such a file also carries `FILE_ATTRIBUTE_HIDDEN` from
/// the moment it is created.
///
/// Every failure returns `Err` naming the variant and path; nothing panics.
/// A failure may leave earlier steps of the same call done (a missing `Rename`
/// target parent, for example), so callers treat `Err` as "the fixture is
/// unusable".
pub fn apply_on_disk(root: &Path, change: &FixtureChange) -> Result<(), String> {
    let fail = |err: std::io::Error| {
        let (kind, path) = change.describe();
        format!("{kind} {}: {err}", root.join(path).display())
    };
    match change {
        FixtureChange::CreateFile {
            path,
            bytes,
            hidden,
        } => {
            if *hidden {
                let dotted = path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with('.'));
                if !dotted {
                    return Err(format!(
                        "CreateFile {}: a hidden file needs a name starting with `.`",
                        root.join(path).display()
                    ));
                }
            }
            let full = root.join(path);
            if let Some(parent) = full.parent()
                && !parent.is_dir()
            {
                return Err(format!(
                    "CreateFile {}: the parent directory does not exist",
                    full.display()
                ));
            }
            create_file(&full, bytes, *hidden).map_err(fail)
        }
        FixtureChange::CreateDir { path } => {
            let full = root.join(path);
            if let Some(parent) = full.parent()
                && !parent.is_dir()
            {
                return Err(format!(
                    "CreateDir {}: the parent directory does not exist",
                    full.display()
                ));
            }
            fs::create_dir(&full).map_err(fail)
        }
        FixtureChange::Write { path, bytes } => {
            let full = root.join(path);
            if !full.is_file() {
                return Err(format!("Write {}: the file does not exist", full.display()));
            }
            fs::write(&full, bytes).map_err(fail)
        }
        FixtureChange::Remove { path } => {
            let full = root.join(path);
            let result = match fs::symlink_metadata(&full) {
                Ok(meta) if meta.is_dir() => fs::remove_dir_all(&full),
                Ok(_) => fs::remove_file(&full),
                Err(err) => Err(err),
            };
            result.map_err(fail)
        }
        FixtureChange::Rename { from, to } => {
            let source = root.join(from);
            let target = root.join(to);
            if !source.exists() {
                return Err(format!(
                    "Rename {}: the source does not exist (target {})",
                    source.display(),
                    target.display()
                ));
            }
            if let Some(parent) = target.parent()
                && !parent.is_dir()
            {
                return Err(format!(
                    "Rename {}: the target's parent directory does not exist (target {})",
                    source.display(),
                    target.display()
                ));
            }
            fs::rename(&source, &target).map_err(fail)
        }
    }
}

/// Writes a file, replacing its content, with the hidden attribute when asked.
/// Creates a new file, failing when one already exists (Requirement 22.3).
fn create_file(path: &Path, bytes: &[u8], hidden: bool) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    if hidden {
        use std::os::windows::fs::OpenOptionsExt;
        /// `FILE_ATTRIBUTE_HIDDEN`
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        options.attributes(FILE_ATTRIBUTE_HIDDEN);
    }
    let _ = hidden;
    let mut file = options.open(path)?;
    std::io::Write::write_all(&mut file, bytes)
}

/// A materialised [`Fixture`]: the platform, the native root the fixture
/// lives under, and a guard that cleans up when the environment is dropped.
///
/// The guard is whatever the factory needs to keep alive, such as a temporary
/// directory handle that deletes its directory on drop.
pub struct FixtureEnv<P> {
    platform: P,
    root: PathBuf,
    guard: Option<Box<dyn Any + Send>>,
}

impl<P> FixtureEnv<P> {
    /// An environment whose fixture lives under `root`, an absolute native
    /// path.
    pub fn new(platform: P, root: impl Into<PathBuf>) -> Self {
        Self {
            platform,
            root: root.into(),
            guard: None,
        }
    }

    /// Keeps `guard` alive for as long as this environment, or any
    /// environment made from it by [`map_platform`](Self::map_platform).
    /// Replaces an earlier guard, so bundle several into a tuple.
    pub fn with_guard(mut self, guard: impl Any + Send) -> Self {
        self.guard = Some(Box::new(guard));
        self
    }

    /// The platform the fixture was built on.
    pub fn platform(&self) -> &P {
        &self.platform
    }

    /// The native absolute path that fixture paths are relative to.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The native absolute path of the fixture path `relative`.
    pub fn path(&self, relative: impl AsRef<Path>) -> PathBuf {
        self.root.join(relative)
    }

    /// Replaces the platform, for example to wrap it in a decorator, and keeps
    /// the root and the guard.
    pub fn map_platform<Q>(self, f: impl FnOnce(P) -> Q) -> FixtureEnv<Q> {
        FixtureEnv {
            platform: f(self.platform),
            root: self.root,
            guard: self.guard,
        }
    }
}

impl<P> fmt::Debug for FixtureEnv<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FixtureEnv")
            .field("root", &self.root)
            .field("guarded", &self.guard.is_some())
            .finish_non_exhaustive()
    }
}

/// Builds [`FixtureEnv`]s for one platform. Implement it to run the contract
/// suite against that platform.
pub trait FixtureFactory {
    /// The platform under test.
    ///
    /// Clones are expected to share their state: the suite clones the platform
    /// to wrap it in its decorators while keeping the factory's own
    /// environment for [`apply`](Self::apply).
    type Platform: PlatformFs + Clone;

    /// Materialises `fixture` and returns the environment that holds it.
    ///
    /// A factory is test infrastructure, so it may panic when it cannot set
    /// the fixture up (for example when the disk is full). It should still
    /// skip nodes that need a capability it does not report.
    fn build(&self, fixture: &Fixture) -> FixtureEnv<Self::Platform>;

    /// What this factory's environment can express.
    fn capabilities(&self) -> Capabilities;

    /// Whether the platform implements [`PlatformFs::disk_space`].
    ///
    /// The default is `false`, because the SPI method itself defaults to
    /// `Unsupported`. A factory whose platform reports capacity overrides
    /// this so the disk-space contract case runs instead of being skipped.
    fn supports_disk_space(&self) -> bool {
        false
    }

    /// Applies `change` to an environment this factory built.
    ///
    /// The default refuses and touches nothing: a factory that reports
    /// `Capabilities::watch` must implement it. The default deliberately does
    /// not use `std::fs`, because the fake's environment root is `/` and a
    /// forgotten override would write to the real root.
    fn apply(
        &self,
        env: &FixtureEnv<Self::Platform>,
        change: &FixtureChange,
    ) -> Result<(), String> {
        let _ = (env, change);
        Err("this factory cannot apply fixture changes".to_owned())
    }

    /// Arms `fault` on the environment's platform.
    ///
    /// The default refuses: only an environment that can inject failures (the
    /// in-memory fake) can run the write-cleanup cases, and it reports
    /// [`Capabilities::faults`].
    fn inject_fault(
        &self,
        env: &FixtureEnv<Self::Platform>,
        fault: super::fake::Fault,
    ) -> Result<(), String> {
        let _ = (env, fault);
        Err("this factory cannot inject platform faults".to_owned())
    }
}

/// What `run_contract_suite` did: the cases that passed and the cases it
/// skipped, with the reason for each skip.
///
/// A case appears in at most one of the two lists. A failing case does not
/// appear at all, because the suite panics with its name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SuiteReport {
    /// Names of the cases that ran and passed, in run order.
    pub passed: Vec<&'static str>,
    /// Names of the cases that did not run, each with the reason.
    pub skipped: Vec<(&'static str, String)>,
}

impl SuiteReport {
    /// An empty report.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records that `case` ran and passed.
    pub fn pass(&mut self, case: &'static str) {
        self.passed.push(case);
    }

    /// Records that `case` did not run, and why.
    pub fn skip(&mut self, case: &'static str, reason: impl Into<String>) {
        self.skipped.push((case, reason.into()));
    }

    /// Whether `case` ran and passed.
    pub fn did_pass(&self, case: &str) -> bool {
        self.passed.contains(&case)
    }

    /// Whether `case` was skipped.
    pub fn was_skipped(&self, case: &str) -> bool {
        self.skipped.iter().any(|(name, _)| *name == case)
    }

    /// Whether no case was skipped.
    pub fn is_complete(&self) -> bool {
        self.skipped.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::spi::{PlatformError, PlatformFs};
    use crate::testing::FakePlatform;

    /// A unique scratch directory, removed on drop.
    struct Scratch {
        path: std::path::PathBuf,
    }

    impl Scratch {
        fn new() -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "efl-fixture-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).expect("scratch dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    /// Sets a flag when dropped, to observe when a guard is released.
    struct Flag(Arc<AtomicBool>);

    impl Drop for Flag {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    /// A factory over `FakePlatform`, enough to exercise the traits.
    struct FakeFactory;

    impl FixtureFactory for FakeFactory {
        type Platform = FakePlatform;

        fn build(&self, fixture: &Fixture) -> FixtureEnv<FakePlatform> {
            let mut builder = FakePlatform::builder();
            for node in fixture.nodes() {
                builder = match node {
                    FixtureNode::Dir { path } => builder.dir(path),
                    FixtureNode::File {
                        path,
                        bytes,
                        hidden,
                    } => {
                        let builder = builder.file(path, bytes);
                        if *hidden {
                            builder.hidden(path)
                        } else {
                            builder
                        }
                    }
                    FixtureNode::Symlink { path, target } => builder.symlink(path, target),
                    FixtureNode::Denied { path } => builder.deny(path),
                    FixtureNode::Special { path } => builder.special(path),
                    FixtureNode::ReadOnlyFile { path, bytes } => {
                        builder.file(path, bytes).readonly(path)
                    }
                    FixtureNode::OtherDevice { path } => builder.device(path),
                    FixtureNode::RawName { dir, stem, bytes } => {
                        builder.file(dir.join(Fixture::raw_name(stem)), bytes)
                    }
                };
            }
            for (path, space) in fixture.volumes() {
                builder = builder.volume(path, space.total, space.available);
            }
            FixtureEnv::new(builder.build(), FakePlatform::root())
        }

        fn capabilities(&self) -> Capabilities {
            Capabilities::all()
        }

        fn supports_disk_space(&self) -> bool {
            true
        }

        fn apply(
            &self,
            env: &FixtureEnv<FakePlatform>,
            change: &FixtureChange,
        ) -> Result<(), String> {
            env.platform().apply(change).map_err(|err| err.to_string())
        }
    }

    fn sample() -> Fixture {
        Fixture::new()
            .dir("a")
            .file("a/x.txt", b"12345678")
            .hidden_file("a/.h", b"")
            .symlink("a/l", "a/x.txt")
            .denied("secret")
            .raw_name_file("a", "raw", b"r")
    }

    #[test]
    fn fixture_keeps_nodes_in_insertion_order() {
        let nodes = sample().nodes().to_vec();
        assert_eq!(nodes.len(), 6);
        assert!(matches!(&nodes[0], FixtureNode::Dir { path } if path == Path::new("a")));
        assert!(matches!(
            &nodes[1],
            FixtureNode::File { bytes, hidden: false, .. } if bytes == b"12345678"
        ));
        assert!(matches!(&nodes[2], FixtureNode::File { hidden: true, .. }));
        assert!(
            matches!(&nodes[3], FixtureNode::Symlink { target, .. } if target == Path::new("a/x.txt"))
        );
        assert!(matches!(&nodes[4], FixtureNode::Denied { .. }));
        assert!(matches!(&nodes[5], FixtureNode::RawName { stem, .. } if stem == "raw"));
    }

    #[test]
    fn fixture_keeps_configured_volumes_in_insertion_order() {
        let fixture = Fixture::new()
            .volume("a", 1_000, 400)
            .volume("other", 2_000, 5_000);
        let volumes = fixture.volumes();
        assert_eq!(volumes.len(), 2);
        assert_eq!(volumes[0].0, Path::new("a"));
        assert_eq!(
            volumes[0].1,
            PlatformDiskSpace {
                total: 1_000,
                available: 400
            }
        );
        assert_eq!(volumes[1].0, Path::new("other"));
        assert_eq!(volumes[1].1.available, 5_000);
    }

    #[test]
    fn configured_volumes_reach_a_fake_factory() {
        let fixture = Fixture::new()
            .dir("a")
            .other_device("other")
            .volume("a", 1_000, 400)
            .volume("other", 2_000, 5_000);
        let env = FakeFactory.build(&fixture);
        assert_eq!(
            env.platform().disk_space(&FakePlatform::path("a")),
            Ok(PlatformDiskSpace {
                total: 1_000,
                available: 400
            })
        );
        assert_eq!(
            env.platform().disk_space(&FakePlatform::path("other")),
            Ok(PlatformDiskSpace {
                total: 2_000,
                available: 5_000
            })
        );
    }

    #[test]
    fn bulk_adds_named_empty_files_with_the_hidden_mask() {
        let fixture = Fixture::new().bulk("d", 4, |i| i % 2 == 1);
        let seen: Vec<(PathBuf, bool)> = fixture
            .nodes()
            .iter()
            .filter_map(|n| match n {
                FixtureNode::File {
                    path,
                    bytes,
                    hidden,
                } if bytes.is_empty() => Some((path.clone(), *hidden)),
                _ => None,
            })
            .collect();
        assert_eq!(
            seen,
            [
                (PathBuf::from("d/e00000"), false),
                (PathBuf::from("d/e00001"), true),
                (PathBuf::from("d/e00002"), false),
                (PathBuf::from("d/e00003"), true),
            ]
        );
        assert_eq!(Fixture::bulk_name(7), "e00007");
    }

    #[test]
    fn raw_name_is_not_valid_unicode() {
        let name = Fixture::raw_name("x");
        assert!(name.to_str().is_none());
        assert!(name.to_string_lossy().starts_with('x'));
    }

    #[test]
    fn capabilities_all_and_none_are_complementary() {
        let all = Capabilities::all();
        assert!(
            all.symlinks
                && all.symlink_traversal
                && all.permission_denied
                && all.non_utf8_names
                && all.controlled_roots
        );
        let none = Capabilities::none();
        assert!(
            !(none.symlinks
                || none.symlink_traversal
                || none.permission_denied
                || none.non_utf8_names
                || none.controlled_roots)
        );
        assert_eq!(Capabilities::default(), none);
    }

    #[test]
    fn a_factory_materialises_a_fixture_through_the_trait() {
        fn build_and_stat<F: FixtureFactory>(factory: &F) -> Result<(), PlatformError> {
            let env = factory.build(&sample());
            let meta = env.platform().lstat(&env.path("a/x.txt"))?;
            assert_eq!(meta.size, Some(8));
            assert!(env.platform().lstat(&env.path("a/.h"))?.hidden);
            assert!(env.root().is_absolute());
            Ok(())
        }
        assert_eq!(build_and_stat(&FakeFactory), Ok(()));
        assert!(FakeFactory.capabilities().symlinks);
    }

    #[test]
    fn env_path_joins_the_root() {
        let env = FixtureEnv::new((), FakePlatform::root());
        assert_eq!(env.path("a/b"), FakePlatform::root().join("a/b"));
    }

    #[test]
    fn guard_lives_until_the_env_is_dropped() {
        let released = Arc::new(AtomicBool::new(false));
        let env = FixtureEnv::new((), FakePlatform::root()).with_guard(Flag(released.clone()));
        assert!(!released.load(Ordering::SeqCst));
        drop(env);
        assert!(released.load(Ordering::SeqCst));
    }

    #[test]
    fn map_platform_keeps_root_and_guard() {
        let released = Arc::new(AtomicBool::new(false));
        let env = FixtureEnv::new(1_u8, FakePlatform::root()).with_guard(Flag(released.clone()));
        let mapped = env.map_platform(|n| u32::from(n) + 1);
        assert!(!released.load(Ordering::SeqCst), "guard moved with the env");
        assert_eq!(*mapped.platform(), 2);
        assert_eq!(mapped.root(), FakePlatform::root());
        drop(mapped);
        assert!(released.load(Ordering::SeqCst));
    }

    #[test]
    fn apply_on_disk_applies_every_variant() {
        let dir = Scratch::new();
        let root = dir.path();

        apply_on_disk(
            root,
            &FixtureChange::CreateDir {
                path: PathBuf::from("a"),
            },
        )
        .expect("CreateDir for the parent");

        apply_on_disk(
            root,
            &FixtureChange::CreateFile {
                path: PathBuf::from("a/f.txt"),
                bytes: b"one".to_vec(),
                hidden: false,
            },
        )
        .expect("CreateFile");
        assert_eq!(fs::read(root.join("a/f.txt")).expect("read"), b"one");

        apply_on_disk(
            root,
            &FixtureChange::Write {
                path: PathBuf::from("a/f.txt"),
                bytes: b"two".to_vec(),
            },
        )
        .expect("Write");
        assert_eq!(fs::read(root.join("a/f.txt")).expect("read"), b"two");

        apply_on_disk(
            root,
            &FixtureChange::CreateDir {
                path: PathBuf::from("a/sub"),
            },
        )
        .expect("CreateDir");
        assert!(root.join("a/sub").is_dir());

        apply_on_disk(
            root,
            &FixtureChange::Rename {
                from: PathBuf::from("a/f.txt"),
                to: PathBuf::from("a/sub/g.txt"),
            },
        )
        .expect("Rename");
        assert!(root.join("a/sub/g.txt").is_file());
        assert!(!root.join("a/f.txt").exists());

        apply_on_disk(
            root,
            &FixtureChange::Remove {
                path: PathBuf::from("a/sub"),
            },
        )
        .expect("Remove");
        assert!(!root.join("a/sub").exists());
    }

    #[test]
    fn a_hidden_file_needs_a_leading_dot_and_is_otherwise_not_created() {
        let dir = Scratch::new();
        let root = dir.path();
        let err = apply_on_disk(
            root,
            &FixtureChange::CreateFile {
                path: PathBuf::from("a/plain.txt"),
                bytes: b"x".to_vec(),
                hidden: true,
            },
        )
        .expect_err("a hidden file without a dot must be rejected");
        assert!(err.contains("CreateFile"), "{err}");
        assert!(err.contains("plain.txt"), "{err}");
        assert!(!root.join("a/plain.txt").exists());

        apply_on_disk(
            root,
            &FixtureChange::CreateDir {
                path: PathBuf::from("a"),
            },
        )
        .expect("CreateDir for the parent");

        apply_on_disk(
            root,
            &FixtureChange::CreateFile {
                path: PathBuf::from("a/.hidden"),
                bytes: b"x".to_vec(),
                hidden: true,
            },
        )
        .expect("a dotted hidden file is accepted");
        assert!(root.join("a/.hidden").is_file());
    }

    #[test]
    fn a_missing_parent_and_a_missing_rename_source_are_reported() {
        let dir = Scratch::new();
        let root = dir.path();
        // A `Write` needs the file to exist; the fixture root itself is the
        // missing "parent" for the rename source.
        let err = apply_on_disk(
            root,
            &FixtureChange::Write {
                path: PathBuf::from("a/missing.txt"),
                bytes: b"x".to_vec(),
            },
        )
        .expect_err("writing a missing file must fail");
        assert!(err.contains("Write"), "{err}");
        assert!(err.contains("missing.txt"), "{err}");

        let err = apply_on_disk(
            root,
            &FixtureChange::Rename {
                from: PathBuf::from("a/gone.txt"),
                to: PathBuf::from("b/other.txt"),
            },
        )
        .expect_err("renaming a missing file must fail");
        assert!(err.contains("Rename"), "{err}");
        assert!(err.contains("gone.txt"), "{err}");
    }

    #[test]
    fn a_create_with_a_missing_parent_fails_like_the_fake() {
        let dir = Scratch::new();
        let root = dir.path();
        let err = apply_on_disk(
            root,
            &FixtureChange::CreateFile {
                path: PathBuf::from("missing/f.txt"),
                bytes: b"x".to_vec(),
                hidden: false,
            },
        )
        .expect_err("a CreateFile with a missing parent must fail");
        assert!(err.contains("CreateFile"), "{err}");
        assert!(err.contains("missing"), "{err}");
        assert!(!root.join("missing").exists(), "no directory was created");

        let err = apply_on_disk(
            root,
            &FixtureChange::CreateDir {
                path: PathBuf::from("missing/sub"),
            },
        )
        .expect_err("a CreateDir with a missing parent must fail");
        assert!(err.contains("CreateDir"), "{err}");
        assert!(!root.join("missing").exists(), "no directory was created");
    }

    #[test]
    fn create_file_does_not_replace_an_existing_file() {
        let dir = Scratch::new();
        let root = dir.path();
        apply_on_disk(
            root,
            &FixtureChange::CreateFile {
                path: PathBuf::from("f.txt"),
                bytes: b"old".to_vec(),
                hidden: false,
            },
        )
        .expect("the first CreateFile");
        let err = apply_on_disk(
            root,
            &FixtureChange::CreateFile {
                path: PathBuf::from("f.txt"),
                bytes: b"new".to_vec(),
                hidden: false,
            },
        )
        .expect_err("a second CreateFile must not replace the file");
        assert!(err.contains("CreateFile"), "{err}");
        assert_eq!(fs::read(root.join("f.txt")).expect("read"), b"old");
    }

    #[test]
    fn the_default_apply_refuses_without_touching_anything() {
        struct Refusing;
        impl FixtureFactory for Refusing {
            type Platform = FakePlatform;

            fn build(&self, _fixture: &Fixture) -> FixtureEnv<FakePlatform> {
                FixtureEnv::new(FakePlatform::builder().build(), FakePlatform::root())
            }

            fn capabilities(&self) -> Capabilities {
                Capabilities::none()
            }
        }

        let env = Refusing.build(&Fixture::new());
        let change = FixtureChange::CreateDir { path: "a".into() };
        let err = Refusing
            .apply(&env, &change)
            .expect_err("the default apply must refuse");
        assert!(err.contains("cannot apply"), "{err}");
        assert!(!FakePlatform::path("a").exists());
    }

    #[test]
    fn report_tracks_passed_and_skipped_cases_separately() {
        let mut report = SuiteReport::new();
        assert!(report.is_complete());
        report.pass("a");
        report.skip("b", "no symlinks");
        assert!(report.did_pass("a") && !report.did_pass("b"));
        assert!(report.was_skipped("b") && !report.was_skipped("a"));
        assert!(!report.is_complete());
        assert_eq!(report.skipped, [("b", "no symlinks".to_owned())]);
    }
}
