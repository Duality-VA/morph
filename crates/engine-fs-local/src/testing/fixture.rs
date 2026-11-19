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
use std::path::{Path, PathBuf};

use crate::spi::PlatformFs;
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
        }
    }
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
    type Platform: PlatformFs;

    /// Materialises `fixture` and returns the environment that holds it.
    ///
    /// A factory is test infrastructure, so it may panic when it cannot set
    /// the fixture up (for example when the disk is full). It should still
    /// skip nodes that need a capability it does not report.
    fn build(&self, fixture: &Fixture) -> FixtureEnv<Self::Platform>;

    /// What this factory's environment can express.
    fn capabilities(&self) -> Capabilities;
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
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::spi::{PlatformError, PlatformFs};
    use crate::testing::FakePlatform;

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
                    FixtureNode::RawName { dir, stem, bytes } => {
                        builder.file(dir.join(Fixture::raw_name(stem)), bytes)
                    }
                };
            }
            FixtureEnv::new(builder.build(), FakePlatform::root())
        }

        fn capabilities(&self) -> Capabilities {
            Capabilities::all()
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
