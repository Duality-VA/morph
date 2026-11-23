//! `FakePlatform`: an in-memory [`PlatformFs`] that touches no disk.
//!
//! The fake exists so that EFL's portable rules can be tested on every CI
//! target without a real filesystem, and so tests can force situations a real
//! disk makes hard to produce: non-UTF-8 names, permission-denied entries,
//! odd batch sizes, and platforms that give no metadata during enumeration.
//!
//! # Model
//!
//! - The tree lives under [`FakePlatform::root`], which is `/` on Unix and
//!   `C:\` on Windows.
//! - Names are case-sensitive on every host.
//! - An entry is a directory, a file, or a symlink. A symlink stores an
//!   absolute target and may dangle or form a loop.
//! - *Hidden* is an explicit per-entry flag. The fake never infers it from a
//!   name (SPI obligation 6).
//! - *Denied* is an explicit flag on a file or directory. A denied entry still
//!   exists and `lstat` works on it, but `open_dir` and `read_at` return
//!   [`PlatformError::PermissionDenied`], and so does any lookup that has to
//!   pass through a denied directory. This mirrors a directory with mode 000.
//! - Directory enumeration yields entries in the order they were added.
//!
//! # Builder paths
//!
//! Builder methods take paths relative to [`FakePlatform::root`]. They are
//! resolved lexically: `.` is dropped, `..` removes the previous component
//! (and stops at the root), and the fake's own root or drive prefix resets to
//! the root. A path that names a root the fake does not have — another drive,
//! or a UNC (`\\server\share`) prefix — is not a spelling of anything in
//! the tree, so the builder ignores it and platform lookups report it
//! missing.
//! Builder methods never fail:
//!
//! - Missing parent directories are created.
//! - A parent that exists as a file or symlink is replaced by a directory.
//! - Adding an entry at an existing path replaces that entry and everything
//!   below it, except that [`dir`](FakePlatformBuilder::dir) on an existing
//!   directory changes nothing.
//! - An empty path names the root, which cannot be replaced, so it is ignored.
//!
//! # Example
//!
//! ```
//! use engine_fs_local::spi::PlatformFs;
//! use engine_fs_local::testing::FakePlatform;
//!
//! let fs = FakePlatform::builder()
//!     .dir("a")
//!     .file("a/x.txt", b"12345678")
//!     .symlink("a/l", "a/x.txt")
//!     .hidden("a/.h")
//!     .deny("secret")
//!     .build();
//! let meta = fs.lstat(&FakePlatform::path("a/x.txt"));
//! assert_eq!(meta.map(|m| m.size), Ok(Some(8)));
//! ```

use std::collections::{HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use engine_core::{EntryKind, IoKind, RootKind};

use crate::spi::{
    DirCursor, PlatformEntry, PlatformError, PlatformFs, PlatformMeta, PlatformRead,
    PlatformResult, PlatformRoot,
};

/// Seconds after the Unix epoch reported as every entry's modification time.
const MODIFIED_SECS: u64 = 1_700_000_000;

/// Symlink hops allowed in one lookup before reporting a loop.
const MAX_SYMLINK_HOPS: usize = 40;

/// The root path of every fake tree: `/` on Unix, `C:\` on Windows.
///
/// The assertion is the tripwire that keeps every fixture in this crate
/// absolute: `C:` without the separator is *drive-relative* — "the current
/// directory on drive C" — and every path joined to it would be rejected by
/// `VfsPath` as relative. A future edit that breaks this fails here, on any
/// platform, without a Windows run.
fn root_path() -> PathBuf {
    let root = if cfg!(windows) {
        PathBuf::from(r"C:\")
    } else {
        PathBuf::from("/")
    };
    assert!(root.is_absolute(), "the fake's root must be absolute");
    root
}

/// Joins `names` under the root.
fn key_of(names: &[OsString]) -> PathBuf {
    let mut key = root_path();
    for name in names {
        key.push(name);
    }
    key
}

/// Whether `prefix` names the fake's only drive.
fn is_fake_drive(prefix: &OsStr) -> bool {
    prefix.eq_ignore_ascii_case("C:")
}

/// Splits `path` into lexically normalised names below the root.
///
/// Returns `None` when `path` names a root the fake does not have: another
/// drive, or a UNC (`\\server\share`) prefix. Such a path is not a
/// spelling of anything in the tree, so it is never silently re-rooted; the
/// builder ignores it and platform lookups report it missing, exactly as
/// [`Part::OtherDrive`] does during resolution.
fn lexical_names(path: &Path) -> Option<Vec<OsString>> {
    let mut names: Vec<OsString> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::RootDir => names.clear(),
            Component::Prefix(prefix) if is_fake_drive(prefix.as_os_str()) => names.clear(),
            Component::Prefix(_) => return None,
            Component::ParentDir => {
                names.pop();
            }
            Component::Normal(name) => names.push(name.to_owned()),
        }
    }
    Some(names)
}

/// The absolute fake path that `path` names, resolved lexically.
///
/// A path that names a foreign root is returned unchanged: it names nothing
/// in the tree, and the platform layer reports it missing.
fn abs_path(path: &Path) -> PathBuf {
    match lexical_names(path) {
        Some(names) => key_of(&names),
        None => path.to_path_buf(),
    }
}

#[derive(Debug, Clone)]
enum NodeKind {
    Dir { children: Vec<OsString> },
    File { bytes: Vec<u8> },
    Symlink { target: PathBuf },
}

#[derive(Debug, Clone)]
struct Node {
    kind: NodeKind,
    hidden: bool,
    denied: bool,
}

impl Node {
    fn new(kind: NodeKind) -> Self {
        Self {
            kind,
            hidden: false,
            denied: false,
        }
    }

    fn empty_dir() -> Self {
        Self::new(NodeKind::Dir {
            children: Vec::new(),
        })
    }

    fn meta(&self, on_disk_name: Option<&OsStr>) -> PlatformMeta {
        let (kind, size, link_target) = match &self.kind {
            NodeKind::Dir { .. } => (EntryKind::Directory, None, None),
            NodeKind::File { bytes } => (
                EntryKind::File,
                Some(u64::try_from(bytes.len()).unwrap_or(u64::MAX)),
                None,
            ),
            NodeKind::Symlink { target } => (EntryKind::Symlink, None, Some(target.clone())),
        };
        PlatformMeta {
            kind,
            size,
            modified: Some(UNIX_EPOCH + Duration::from_secs(MODIFIED_SECS)),
            created: None,
            accessed: None,
            readonly: false,
            hidden: self.hidden,
            link_target,
            // The fake's names are case-sensitive, so the stored spelling is
            // whatever the node is keyed by. Only a link needs the claim; the
            // engine canonicalises files and directories instead.
            on_disk_name: if kind == EntryKind::Symlink {
                on_disk_name.map(ToOwned::to_owned)
            } else {
                None
            },
        }
    }
}

/// An in-memory [`PlatformFs`]. See [`FakePlatformBuilder`] for how paths are
/// resolved and how conflicting additions behave.
///
/// The tree lives under [`FakePlatform::root`], which is `/` on Unix and
/// `C:\` on Windows. Names are case-sensitive on every host. *Hidden* is an
/// explicit per-entry flag, never inferred from a name. A *denied* entry
/// exists and `lstat` works on it, but `open_dir` and `read_at` return
/// [`PlatformError::PermissionDenied`], and so does any lookup that passes
/// through a denied directory. Directory enumeration yields entries in the
/// order they were added.
///
/// A `FakePlatform` is immutable once built, so it is trivially `Send + Sync`
/// and every call is repeatable.
#[derive(Debug, Clone)]
pub struct FakePlatform {
    nodes: HashMap<PathBuf, Node>,
    roots: Vec<PlatformRoot>,
    batch_sizes: Vec<usize>,
    with_metadata: bool,
}

impl FakePlatform {
    /// Starts a builder for a fake tree.
    pub fn builder() -> FakePlatformBuilder {
        FakePlatformBuilder::new()
    }

    /// The root of every fake tree: `/` on Unix and `C:\` on Windows.
    pub fn root() -> PathBuf {
        root_path()
    }

    /// The absolute path that the builder would use for `relative`.
    ///
    /// The path is resolved lexically against [`FakePlatform::root`], so
    /// `FakePlatform::path("a/x.txt")` is the path of the file created by
    /// `.file("a/x.txt", ..)`. A path that names a root the fake does not
    /// have — another drive, or a UNC (`\\server\share`) prefix — is
    /// returned unchanged: it names nothing in the tree, and any platform
    /// call on it reports the path missing.
    pub fn path(relative: impl AsRef<Path>) -> PathBuf {
        abs_path(relative.as_ref())
    }

    /// A file name that is not valid Unicode on this host, starting with `stem`.
    ///
    /// On Unix the name ends in the byte `0xFF`, which is never valid UTF-8.
    /// On Windows it ends in the unpaired UTF-16 surrogate `0xD800`. Use it to
    /// build paths such as `Path::new("a").join(FakePlatform::non_utf8_name("x"))`.
    pub fn non_utf8_name(stem: &str) -> OsString {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let mut bytes = stem.as_bytes().to_vec();
            bytes.push(0xFF);
            OsString::from_vec(bytes)
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            let mut units: Vec<u16> = stem.encode_utf16().collect();
            units.push(0xD800);
            OsString::from_wide(&units)
        }
        #[cfg(not(any(unix, windows)))]
        {
            OsString::from(stem)
        }
    }

    /// Resolves `path` to the absolute key of a node, following symlinks.
    ///
    /// Every symlink in a non-final position is followed. The final component
    /// is followed only when `follow_final` is true. Resolution never panics:
    /// a relative path is `InvalidPath`, a missing component is `NotFound`, a
    /// file used as a directory is `NotDirectory`, a lookup through a denied
    /// directory is `PermissionDenied`, and too many symlink hops is `Io`.
    fn resolve(&self, path: &Path, follow_final: bool) -> PlatformResult<PathBuf> {
        if !path.is_absolute() {
            return Err(PlatformError::InvalidPath {
                reason: format!("path is not absolute: {}", path.display()),
            });
        }
        let mut resolved: Vec<OsString> = Vec::new();
        let mut pending: VecDeque<Part> = path.components().filter_map(Part::from).collect();
        let mut hops = 0usize;
        while let Some(part) = pending.pop_front() {
            match part {
                Part::Reset => resolved.clear(),
                Part::OtherDrive => return Err(PlatformError::NotFound),
                Part::Parent => {
                    resolved.pop();
                }
                Part::Name(name) => {
                    let dir_key = key_of(&resolved);
                    match self.nodes.get(&dir_key) {
                        Some(Node {
                            kind: NodeKind::Dir { .. },
                            denied: false,
                            ..
                        }) => {}
                        Some(Node {
                            kind: NodeKind::Dir { .. },
                            denied: true,
                            ..
                        }) => return Err(PlatformError::PermissionDenied),
                        _ => return Err(PlatformError::NotDirectory),
                    }
                    let child_key = dir_key.join(&name);
                    let is_last = pending.is_empty();
                    match self.nodes.get(&child_key).map(|node| &node.kind) {
                        None => return Err(PlatformError::NotFound),
                        Some(NodeKind::Symlink { target }) if follow_final || !is_last => {
                            hops += 1;
                            if hops > MAX_SYMLINK_HOPS {
                                return Err(PlatformError::Io {
                                    kind: IoKind::Other,
                                    message: "too many levels of symbolic links".to_owned(),
                                });
                            }
                            for component in target.components().rev() {
                                if let Some(part) = Part::from(component) {
                                    pending.push_front(part);
                                }
                            }
                        }
                        Some(_) => resolved.push(name),
                    }
                }
            }
        }
        Ok(key_of(&resolved))
    }
}

/// One step of a path walk.
enum Part {
    /// A root or the fake drive prefix: restart from the root.
    Reset,
    /// A drive prefix other than the fake drive.
    OtherDrive,
    /// `..`
    Parent,
    /// An ordinary name.
    Name(OsString),
}

impl Part {
    fn from(component: Component<'_>) -> Option<Self> {
        match component {
            Component::CurDir => None,
            Component::RootDir => Some(Self::Reset),
            Component::Prefix(prefix) if is_fake_drive(prefix.as_os_str()) => Some(Self::Reset),
            Component::Prefix(_) => Some(Self::OtherDrive),
            Component::ParentDir => Some(Self::Parent),
            Component::Normal(name) => Some(Self::Name(name.to_owned())),
        }
    }
}

impl PlatformFs for FakePlatform {
    fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
        Ok(self.roots.clone())
    }

    fn open_dir(&self, path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
        let key = self.resolve(path, true)?;
        let node = self.nodes.get(&key).ok_or(PlatformError::NotFound)?;
        let NodeKind::Dir { children } = &node.kind else {
            return Err(PlatformError::NotDirectory);
        };
        if node.denied {
            return Err(PlatformError::PermissionDenied);
        }
        let entries = children
            .iter()
            .filter_map(|name| {
                let child = self.nodes.get(&key.join(name))?;
                Some(PlatformEntry {
                    name: name.clone(),
                    meta: self.with_metadata.then(|| child.meta(Some(name))),
                })
            })
            .collect();
        Ok(Box::new(FakeCursor {
            entries,
            batch_sizes: self.batch_sizes.clone(),
            calls: 0,
        }))
    }

    fn lstat(&self, path: &Path) -> PlatformResult<PlatformMeta> {
        let key = self.resolve(path, false)?;
        self.nodes
            .get(&key)
            .map(|node| node.meta(key.file_name()))
            .ok_or(PlatformError::NotFound)
    }

    fn read_at(&self, path: &Path, offset: u64, max_bytes: u64) -> PlatformResult<PlatformRead> {
        let key = self.resolve(path, true)?;
        let node = self.nodes.get(&key).ok_or(PlatformError::NotFound)?;
        if node.denied {
            return Err(PlatformError::PermissionDenied);
        }
        let bytes = match &node.kind {
            NodeKind::File { bytes } => bytes,
            NodeKind::Dir { .. } => return Err(PlatformError::IsDirectory),
            // `resolve` follows the final symlink, so this is unreachable in
            // practice. Report it as missing rather than panic.
            NodeKind::Symlink { .. } => return Err(PlatformError::NotFound),
        };
        let len = bytes.len();
        let file_size = u64::try_from(len).unwrap_or(u64::MAX);
        let start = usize::try_from(offset.min(file_size)).unwrap_or(len);
        let wanted = usize::try_from(max_bytes).unwrap_or(usize::MAX);
        let end = start.saturating_add(wanted).min(len);
        Ok(PlatformRead {
            bytes: bytes
                .get(start..end)
                .map(<[u8]>::to_vec)
                .unwrap_or_default(),
            file_size,
        })
    }

    fn canonicalize(&self, path: &Path) -> PlatformResult<PathBuf> {
        let key = self.resolve(path, true)?;
        if self.nodes.contains_key(&key) {
            Ok(key)
        } else {
            Err(PlatformError::NotFound)
        }
    }
}

/// A snapshot of one directory, served in batches.
struct FakeCursor {
    entries: VecDeque<PlatformEntry>,
    batch_sizes: Vec<usize>,
    calls: usize,
}

impl DirCursor for FakeCursor {
    /// Returns the next batch.
    ///
    /// The batch size is the next value of the configured pattern, capped at
    /// `max` and at the entries left. `max == 0` returns an empty vector
    /// without consuming anything, because no entry fits. The cursor does not
    /// count that call as exhaustion.
    fn next_batch(&mut self, max: usize) -> PlatformResult<Vec<PlatformEntry>> {
        if max == 0 || self.entries.is_empty() {
            return Ok(Vec::new());
        }
        let planned = self
            .calls
            .checked_rem(self.batch_sizes.len())
            .and_then(|index| self.batch_sizes.get(index))
            .copied()
            .unwrap_or(max);
        let take = planned.min(max).min(self.entries.len());
        self.calls = self.calls.wrapping_add(1);
        Ok(self.entries.drain(..take).collect())
    }
}

/// Builds a [`FakePlatform`]. Start with [`FakePlatform::builder`].
///
/// Builder methods take paths relative to [`FakePlatform::root`]. They are
/// resolved lexically: `.` is dropped, `..` removes the previous component
/// (and stops at the root), and a root or drive prefix resets to the root.
/// No method fails or panics:
///
/// - Missing parent directories are created.
/// - A parent that exists as a file or symlink is replaced by a directory.
/// - Adding an entry at an existing path replaces that entry and everything
///   below it, except that [`dir`](FakePlatformBuilder::dir) on an existing
///   directory changes nothing.
/// - An empty path names the root, which cannot be replaced, so it is ignored.
#[derive(Debug, Clone)]
pub struct FakePlatformBuilder {
    nodes: HashMap<PathBuf, Node>,
    hidden: Vec<PathBuf>,
    denied: Vec<PathBuf>,
    roots: Vec<PlatformRoot>,
    batch_sizes: Vec<usize>,
    with_metadata: bool,
}

impl Default for FakePlatformBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl FakePlatformBuilder {
    fn new() -> Self {
        let mut nodes = HashMap::new();
        nodes.insert(root_path(), Node::empty_dir());
        Self {
            nodes,
            hidden: Vec::new(),
            denied: Vec::new(),
            roots: Vec::new(),
            batch_sizes: Vec::new(),
            with_metadata: true,
        }
    }

    /// Adds a directory, creating missing parents. Does nothing when the
    /// directory already exists.
    pub fn dir(mut self, path: impl AsRef<Path>) -> Self {
        self.put(lexical_names(path.as_ref()).as_deref(), Self::dir_node);
        self
    }

    /// Adds a file with the given content, creating missing parents.
    pub fn file(mut self, path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> Self {
        let bytes = bytes.as_ref().to_vec();
        self.put(lexical_names(path.as_ref()).as_deref(), |_| {
            Node::new(NodeKind::File { bytes })
        });
        self
    }

    /// Adds a symlink at `path` pointing at `target`, creating missing
    /// parents.
    ///
    /// `target` is resolved against [`FakePlatform::root`], like every builder
    /// path, and is stored as an absolute path. It does not have to exist, and
    /// two symlinks may point at each other.
    pub fn symlink(mut self, path: impl AsRef<Path>, target: impl AsRef<Path>) -> Self {
        let target = abs_path(target.as_ref());
        self.put(lexical_names(path.as_ref()).as_deref(), |_| {
            Node::new(NodeKind::Symlink { target })
        });
        self
    }

    /// Marks the entry at `path` hidden. When nothing exists there at
    /// [`build`](Self::build) time, an empty file is created.
    ///
    /// The flag is applied at build time, so it does not matter whether this
    /// call comes before or after the call that adds the entry.
    pub fn hidden(mut self, path: impl AsRef<Path>) -> Self {
        self.hidden.push(abs_path(path.as_ref()));
        self
    }

    /// Marks the file or directory at `path` as permission-denied. When
    /// nothing exists there at [`build`](Self::build) time, an empty
    /// directory is created.
    ///
    /// The flag has no effect on a symlink. It is applied at build time, so
    /// call order does not matter.
    pub fn deny(mut self, path: impl AsRef<Path>) -> Self {
        self.denied.push(abs_path(path.as_ref()));
        self
    }

    /// Adds empty files to `dir`, each with its own hidden flag, in iteration
    /// order. Creates `dir` when it is missing.
    ///
    /// Names are used as given, so an [`OsString`] from
    /// [`FakePlatform::non_utf8_name`] works.
    pub fn files<N, I>(mut self, dir: impl AsRef<Path>, entries: I) -> Self
    where
        N: AsRef<OsStr>,
        I: IntoIterator<Item = (N, bool)>,
    {
        let Some(dir) = lexical_names(dir.as_ref()) else {
            return self;
        };
        self.put(Some(&dir), Self::dir_node);
        for (name, hidden) in entries {
            let mut names = dir.clone();
            names.push(name.as_ref().to_owned());
            self.put(Some(&names), |_| {
                Node::new(NodeKind::File { bytes: Vec::new() })
            });
            if hidden {
                self.hidden.push(key_of(&names));
            }
        }
        self
    }

    /// Adds `count` empty files named `e00000`, `e00001`, and so on to `dir`,
    /// and marks file `i` hidden when `hidden(i)` is true.
    ///
    /// Use it to build the large directories that pagination tests need.
    pub fn bulk(self, dir: impl AsRef<Path>, count: usize, hidden: impl Fn(usize) -> bool) -> Self {
        self.files(dir, (0..count).map(|i| (format!("e{i:05}"), hidden(i))))
    }

    /// Adds a root that `roots()` reports, creating its directory.
    ///
    /// The first call replaces the default single root (the tree root, kind
    /// [`RootKind::Filesystem`]). Reporting the same path twice is allowed,
    /// so tests can check de-duplication.
    pub fn add_root(mut self, path: impl AsRef<Path>, label: Option<&str>, kind: RootKind) -> Self {
        if let Some(names) = lexical_names(path.as_ref()) {
            self.put(Some(&names), Self::dir_node);
            self.roots.push(PlatformRoot {
                path: key_of(&names),
                label: label.map(str::to_owned),
                kind,
            });
        }
        self
    }

    /// Adds a root exactly as given, without creating anything in the tree.
    ///
    /// Use it to make `roots()` report a value that a real platform must not,
    /// such as a relative path.
    pub fn platform_root(mut self, root: PlatformRoot) -> Self {
        self.roots.push(root);
        self
    }

    /// Sets how many entries each `next_batch` call returns, cycling through
    /// `sizes`. Every size is capped at the `max` of the call, and a size of
    /// 0 counts as 1 because an empty batch would signal exhaustion.
    ///
    /// An empty pattern, the default, returns as many entries as `max` allows.
    pub fn batch_sizes(mut self, sizes: impl IntoIterator<Item = usize>) -> Self {
        self.batch_sizes = sizes.into_iter().map(|size| size.max(1)).collect();
        self
    }

    /// Chooses whether enumerated entries carry metadata. With `false`, every
    /// [`PlatformEntry::meta`] is `None`, so callers must `lstat` each entry.
    /// The default is `true`.
    pub fn with_metadata(mut self, enabled: bool) -> Self {
        self.with_metadata = enabled;
        self
    }

    /// Finishes the tree. Applies the hidden and denied flags, creating the
    /// entries that do not exist yet.
    pub fn build(mut self) -> FakePlatform {
        for key in std::mem::take(&mut self.hidden) {
            self.flag(&key, true, false);
        }
        for key in std::mem::take(&mut self.denied) {
            self.flag(&key, false, true);
        }
        let roots = if self.roots.is_empty() {
            vec![PlatformRoot {
                path: root_path(),
                label: None,
                kind: RootKind::Filesystem,
            }]
        } else {
            self.roots
        };
        FakePlatform {
            nodes: self.nodes,
            roots,
            batch_sizes: self.batch_sizes,
            with_metadata: self.with_metadata,
        }
    }

    fn dir_node(_existing: Option<&Node>) -> Node {
        Node::empty_dir()
    }

    /// Sets a flag on the node at `key`, first creating it when absent: an
    /// empty file for `hidden`, an empty directory for `denied`.
    fn flag(&mut self, key: &Path, hidden: bool, denied: bool) {
        let names: Vec<OsString> = key
            .strip_prefix(root_path())
            .map(|rest| rest.iter().map(OsStr::to_owned).collect())
            .unwrap_or_default();
        if names.is_empty() {
            return;
        }
        if !self.nodes.contains_key(key) {
            if denied {
                self.put(Some(&names), Self::dir_node);
            } else {
                self.put(Some(&names), |_| {
                    Node::new(NodeKind::File { bytes: Vec::new() })
                });
            }
        }
        if let Some(node) = self.nodes.get_mut(key) {
            node.hidden |= hidden;
            node.denied |= denied && !matches!(node.kind, NodeKind::Symlink { .. });
        }
    }

    /// Inserts the node made by `make` at `names`, creating or replacing
    /// parents as the module documentation describes. `None` names a root the
    /// fake does not have, so nothing is inserted.
    fn put(&mut self, names: Option<&[OsString]>, make: impl FnOnce(Option<&Node>) -> Node) {
        let Some(names) = names else {
            return;
        };
        let Some((leaf, parents)) = names.split_last() else {
            return;
        };
        let mut dir_key = root_path();
        for name in parents {
            dir_key = self.ensure_dir(&dir_key, name);
        }
        let key = dir_key.join(leaf);
        let node = make(self.nodes.get(&key));
        let both_dirs = matches!(node.kind, NodeKind::Dir { .. })
            && matches!(
                self.nodes.get(&key).map(|n| &n.kind),
                Some(NodeKind::Dir { .. })
            );
        if both_dirs {
            return;
        }
        let existed = self.nodes.contains_key(&key);
        if existed {
            self.remove_subtree(&key);
        }
        self.nodes.insert(key, node);
        if !existed {
            self.attach(&dir_key, leaf);
        }
    }

    /// Makes sure `parent/name` is a directory, replacing anything else.
    fn ensure_dir(&mut self, parent: &Path, name: &OsStr) -> PathBuf {
        let key = parent.join(name);
        if matches!(
            self.nodes.get(&key).map(|n| &n.kind),
            Some(NodeKind::Dir { .. })
        ) {
            return key;
        }
        let existed = self.nodes.contains_key(&key);
        if existed {
            self.remove_subtree(&key);
        }
        self.nodes.insert(key.clone(), Node::empty_dir());
        if !existed {
            self.attach(parent, name);
        }
        key
    }

    /// Removes `key` and every node below it. Leaves the parent's child list
    /// alone, because callers reinsert `key`.
    fn remove_subtree(&mut self, key: &Path) {
        self.nodes.retain(|existing, _| !existing.starts_with(key));
    }

    /// Lists `name` as a child of the directory at `parent`.
    fn attach(&mut self, parent: &Path, name: &OsStr) {
        if let Some(Node {
            kind: NodeKind::Dir { children },
            ..
        }) = self.nodes.get_mut(parent)
        {
            children.push(name.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok<T>(result: PlatformResult<T>) -> T {
        match result {
            Ok(value) => value,
            Err(e) => panic!("expected Ok, got {e}"),
        }
    }

    fn err<T>(result: PlatformResult<T>) -> PlatformError {
        match result {
            Ok(_) => panic!("expected an error"),
            Err(e) => e,
        }
    }

    fn p(relative: &str) -> PathBuf {
        FakePlatform::path(relative)
    }

    /// Drains a directory through a cursor, asserting the cursor obligations.
    fn list(fs: &FakePlatform, dir: &str) -> Vec<PlatformEntry> {
        let mut cursor = ok(fs.open_dir(&p(dir)));
        let mut all = Vec::new();
        loop {
            let batch = ok(cursor.next_batch(64));
            if batch.is_empty() {
                break;
            }
            assert!(batch.len() <= 64);
            all.extend(batch);
        }
        assert!(ok(cursor.next_batch(64)).is_empty(), "stays exhausted");
        all
    }

    fn names(entries: &[PlatformEntry]) -> Vec<String> {
        entries
            .iter()
            .map(|e| e.name.to_string_lossy().into_owned())
            .collect()
    }

    fn example() -> FakePlatform {
        FakePlatform::builder()
            .dir("a")
            .file("a/x.txt", b"12345678")
            .symlink("a/l", "a/x.txt")
            .hidden("a/.h")
            .deny("secret")
            .build()
    }

    #[test]
    fn root_is_the_platform_root() {
        let root = FakePlatform::root();
        assert!(root.is_absolute());
        if cfg!(windows) {
            assert_eq!(root, PathBuf::from(r"C:\"));
        } else {
            assert_eq!(root, PathBuf::from("/"));
        }
        assert_eq!(FakePlatform::path(""), root);
        assert_eq!(FakePlatform::path("a/./b/../c"), root.join("a").join("c"));
        assert_eq!(FakePlatform::path("../../a"), root.join("a"));
    }

    /// A path that names a root the fake does not have is never silently
    /// re-rooted: on Windows a doubled leading separator parses as a UNC
    /// (`\\server\share`) prefix, which is a different root and not a
    /// spelling of anything in the tree.
    #[cfg(windows)]
    #[test]
    fn foreign_roots_name_nothing_and_are_not_re_rooted() {
        let foreign = Path::new(r"\\srv\share\x");
        assert!(foreign.is_absolute());

        // The path helper returns it unchanged instead of folding it into the
        // fake's own root, so an accidental UNC path is visible in the error.
        assert_eq!(FakePlatform::path(foreign), foreign);

        // Lookups report it missing, never a location in the tree.
        let fs = FakePlatform::builder().dir("a").build();
        assert_eq!(fs.lstat(foreign), Err(PlatformError::NotFound));
        assert_eq!(
            fs.open_dir(foreign).map(|_| ()),
            Err(PlatformError::NotFound)
        );

        // The builder ignores it, exactly as it ignores an empty path.
        let ignored = FakePlatform::builder()
            .dir("a")
            .dir(r"\\srv\share\x")
            .build();
        assert!(ignored.lstat(&FakePlatform::path("a")).is_ok());
        assert!(ignored.lstat(foreign).is_err());
    }

    #[test]
    fn the_design_example_builds_the_expected_tree() {
        let fs = example();
        assert_eq!(
            names(&list(&fs, "")),
            ["a", "secret"],
            "root lists the directory then the denied one"
        );
        assert_eq!(names(&list(&fs, "a")), ["x.txt", "l", ".h"]);

        let file = ok(fs.lstat(&p("a/x.txt")));
        assert_eq!(file.kind, EntryKind::File);
        assert_eq!(file.size, Some(8));
        assert!(!file.hidden);
        assert!(file.modified.is_some());

        let link = ok(fs.lstat(&p("a/l")));
        assert_eq!(link.kind, EntryKind::Symlink);
        assert_eq!(link.size, None);
        assert_eq!(link.link_target, Some(p("a/x.txt")));

        let hidden = ok(fs.lstat(&p("a/.h")));
        assert_eq!(hidden.kind, EntryKind::File);
        assert!(hidden.hidden);

        assert_eq!(ok(fs.lstat(&p("secret"))).kind, EntryKind::Directory);
        assert_eq!(ok(fs.lstat(&p("a"))).kind, EntryKind::Directory);
    }

    #[test]
    fn hidden_is_a_flag_not_a_name_rule() {
        let fs = FakePlatform::builder()
            .file(".dot", b"")
            .file("plain", b"")
            .hidden("plain")
            .build();
        assert!(!ok(fs.lstat(&p(".dot"))).hidden);
        assert!(ok(fs.lstat(&p("plain"))).hidden);
    }

    #[test]
    fn flags_apply_regardless_of_call_order() {
        let fs = FakePlatform::builder()
            .hidden("h")
            .deny("d")
            .file("h", b"x")
            .dir("d")
            .build();
        assert!(ok(fs.lstat(&p("h"))).hidden);
        assert_eq!(ok(fs.read_at(&p("h"), 0, 10)).bytes, b"x");
        assert_eq!(err(fs.open_dir(&p("d"))), PlatformError::PermissionDenied);
    }

    #[test]
    fn missing_parents_are_created_and_conflicts_replace() {
        let fs = FakePlatform::builder()
            .file("a/b/c.txt", b"1")
            .file("a", b"now a file")
            .file("a/b/d.txt", b"2")
            .build();
        // `a/b/d.txt` turned the file `a` back into a directory.
        assert_eq!(names(&list(&fs, "a")), ["b"]);
        assert_eq!(names(&list(&fs, "a/b")), ["d.txt"]);
        assert_eq!(err(fs.lstat(&p("a/b/c.txt"))), PlatformError::NotFound);
    }

    #[test]
    fn dir_on_an_existing_directory_keeps_its_content() {
        let fs = FakePlatform::builder().file("a/x", b"1").dir("a").build();
        assert_eq!(names(&list(&fs, "a")), ["x"]);
    }

    #[test]
    fn replacing_an_entry_keeps_one_listing_slot() {
        let fs = FakePlatform::builder()
            .file("x", b"1")
            .file("y", b"2")
            .file("x", b"333")
            .build();
        assert_eq!(names(&list(&fs, "")), ["x", "y"]);
        assert_eq!(ok(fs.lstat(&p("x"))).size, Some(3));
    }

    #[test]
    fn empty_builder_paths_are_ignored() {
        let fs = FakePlatform::builder()
            .file("", b"x")
            .hidden("")
            .deny("")
            .build();
        assert_eq!(
            ok(fs.lstat(&FakePlatform::root())).kind,
            EntryKind::Directory
        );
        assert!(!ok(fs.lstat(&FakePlatform::root())).hidden);
        assert!(fs.open_dir(&FakePlatform::root()).is_ok());
    }

    #[test]
    fn lstat_does_not_follow_the_final_symlink_but_resolves_parents() {
        let fs = FakePlatform::builder()
            .file("real/x.txt", b"hi")
            .symlink("alias", "real")
            .symlink("real/self", "real/x.txt")
            .build();
        assert_eq!(ok(fs.lstat(&p("alias"))).kind, EntryKind::Symlink);
        assert_eq!(ok(fs.lstat(&p("alias/x.txt"))).kind, EntryKind::File);
        assert_eq!(ok(fs.lstat(&p("alias/self"))).kind, EntryKind::Symlink);
    }

    #[test]
    fn dangling_symlink_has_metadata_but_no_target() {
        let fs = FakePlatform::builder()
            .symlink("dangling", "nowhere")
            .build();
        let meta = ok(fs.lstat(&p("dangling")));
        assert_eq!(meta.kind, EntryKind::Symlink);
        assert_eq!(meta.link_target, Some(p("nowhere")));
        assert_eq!(
            err(fs.canonicalize(&p("dangling"))),
            PlatformError::NotFound
        );
        assert_eq!(
            err(fs.read_at(&p("dangling"), 0, 1)),
            PlatformError::NotFound
        );
    }

    #[test]
    fn symlink_loops_report_an_error_without_hanging() {
        let fs = FakePlatform::builder()
            .symlink("one", "two")
            .symlink("two", "one")
            .build();
        for result in [
            fs.canonicalize(&p("one")).map(|_| ()),
            fs.read_at(&p("one"), 0, 1).map(|_| ()),
            fs.lstat(&p("one/x")).map(|_| ()),
        ] {
            assert!(
                matches!(result, Err(PlatformError::Io { .. })),
                "{result:?}"
            );
        }
        // The loop itself still has metadata, because `lstat` stops at it.
        assert_eq!(ok(fs.lstat(&p("one"))).kind, EntryKind::Symlink);
    }

    #[test]
    fn canonicalize_resolves_every_symlink() {
        let fs = FakePlatform::builder()
            .file("a/x.txt", b"hi")
            .symlink("link", "a")
            .symlink("a/l", "a/x.txt")
            .build();
        assert_eq!(ok(fs.canonicalize(&p("link/x.txt"))), p("a/x.txt"));
        assert_eq!(ok(fs.canonicalize(&p("link/l"))), p("a/x.txt"));
        assert_eq!(ok(fs.canonicalize(&p("link"))), p("a"));
        assert_eq!(
            ok(fs.canonicalize(&FakePlatform::root())),
            FakePlatform::root()
        );
        assert_eq!(err(fs.canonicalize(&p("missing"))), PlatformError::NotFound);
    }

    #[test]
    fn dot_and_dotdot_in_platform_paths_are_resolved() {
        let fs = FakePlatform::builder().file("a/x.txt", b"hi").build();
        let root = FakePlatform::root();
        assert_eq!(
            ok(fs.canonicalize(&root.join("a").join(".").join("..").join("a"))),
            p("a")
        );
        assert_eq!(
            ok(fs.canonicalize(&root.join("..").join(".."))),
            root,
            "`..` at the root stays at the root"
        );
    }

    #[test]
    fn relative_and_empty_paths_are_invalid() {
        let fs = example();
        for bad in ["", "a/x.txt", "."] {
            let path = Path::new(bad);
            assert!(matches!(
                fs.lstat(path),
                Err(PlatformError::InvalidPath { .. })
            ));
            assert!(matches!(
                fs.canonicalize(path),
                Err(PlatformError::InvalidPath { .. })
            ));
            assert!(matches!(
                fs.read_at(path, 0, 1),
                Err(PlatformError::InvalidPath { .. })
            ));
            assert!(matches!(
                fs.open_dir(path),
                Err(PlatformError::InvalidPath { .. })
            ));
        }
    }

    #[test]
    fn read_respects_offset_and_max_bytes() {
        let fs = example();
        let x = p("a/x.txt");
        let read = ok(fs.read_at(&x, 4, 2));
        assert_eq!((read.bytes.as_slice(), read.file_size), (&b"56"[..], 8));
        assert_eq!(ok(fs.read_at(&x, 6, 100)).bytes, b"78");
        assert_eq!(ok(fs.read_at(&x, 0, 100)).bytes, b"12345678");
    }

    #[test]
    fn read_at_or_past_the_end_is_empty_not_an_error() {
        let fs = example();
        let x = p("a/x.txt");
        for offset in [8, 9, u64::MAX] {
            let read = ok(fs.read_at(&x, offset, 4));
            assert!(read.bytes.is_empty());
            assert_eq!(read.file_size, 8);
        }
    }

    #[test]
    fn read_with_zero_or_huge_max_does_not_panic() {
        let fs = example();
        let x = p("a/x.txt");
        let zero = ok(fs.read_at(&x, 3, 0));
        assert!(zero.bytes.is_empty());
        assert_eq!(zero.file_size, 8);
        assert_eq!(ok(fs.read_at(&x, 2, u64::MAX)).bytes, b"345678");
        assert!(ok(fs.read_at(&x, u64::MAX, u64::MAX)).bytes.is_empty());
    }

    #[test]
    fn read_follows_symlinks_and_reports_the_target_size() {
        let fs = example();
        let read = ok(fs.read_at(&p("a/l"), 0, 3));
        assert_eq!(read.bytes, b"123");
        assert_eq!(read.file_size, 8);
    }

    #[test]
    fn read_error_cases() {
        let fs = example();
        assert_eq!(err(fs.read_at(&p("a"), 0, 1)), PlatformError::IsDirectory);
        assert_eq!(err(fs.read_at(&p("a"), 0, 0)), PlatformError::IsDirectory);
        assert_eq!(err(fs.read_at(&p("nope"), 0, 1)), PlatformError::NotFound);
        assert_eq!(err(fs.read_at(&p("nope"), 0, 0)), PlatformError::NotFound);
        assert_eq!(
            err(fs.read_at(&p("a/x.txt/deeper"), 0, 1)),
            PlatformError::NotDirectory
        );
    }

    #[test]
    fn denied_entries_exist_but_cannot_be_opened_or_traversed() {
        let fs = FakePlatform::builder()
            .file("vault/inner.txt", b"s")
            .file("locked.txt", b"s")
            .deny("vault")
            .deny("locked.txt")
            .build();
        // The entries are visible to their parent and to `lstat`.
        assert_eq!(names(&list(&fs, "")), ["vault", "locked.txt"]);
        assert_eq!(ok(fs.lstat(&p("vault"))).kind, EntryKind::Directory);
        assert_eq!(ok(fs.canonicalize(&p("vault"))), p("vault"));
        // Opening, reading, and looking through them is refused.
        assert_eq!(
            err(fs.open_dir(&p("vault"))),
            PlatformError::PermissionDenied
        );
        assert_eq!(
            err(fs.lstat(&p("vault/inner.txt"))),
            PlatformError::PermissionDenied
        );
        assert_eq!(
            err(fs.canonicalize(&p("vault/inner.txt"))),
            PlatformError::PermissionDenied
        );
        assert_eq!(
            err(fs.read_at(&p("vault/inner.txt"), 0, 1)),
            PlatformError::PermissionDenied
        );
        assert_eq!(
            err(fs.read_at(&p("locked.txt"), 0, 0)),
            PlatformError::PermissionDenied
        );
    }

    #[test]
    fn open_dir_error_cases_and_symlinked_directories() {
        let fs = FakePlatform::builder()
            .file("d/x", b"")
            .symlink("alias", "d")
            .symlink("to_file", "d/x")
            .build();
        assert_eq!(err(fs.open_dir(&p("d/x"))), PlatformError::NotDirectory);
        assert_eq!(err(fs.open_dir(&p("to_file"))), PlatformError::NotDirectory);
        assert_eq!(err(fs.open_dir(&p("missing"))), PlatformError::NotFound);
        assert_eq!(names(&list(&fs, "alias")), ["x"]);
    }

    #[test]
    fn enumeration_follows_insertion_order_and_never_yields_dot_entries() {
        let fs = FakePlatform::builder()
            .file("d/zeta", b"")
            .file("d/alpha", b"")
            .dir("d/mid")
            .build();
        let entries = list(&fs, "d");
        assert_eq!(names(&entries), ["zeta", "alpha", "mid"]);
        assert!(entries.iter().all(|e| e.name != "." && e.name != ".."));
    }

    #[test]
    fn entries_carry_metadata_by_default_and_not_when_disabled() {
        let with = example();
        let entries = list(&with, "a");
        assert!(entries.iter().all(|e| e.meta.is_some()));
        let x = entries.iter().find(|e| e.name == "x.txt");
        assert_eq!(
            x.and_then(|e| e.meta.as_ref()).map(|m| m.size),
            Some(Some(8))
        );
        let h = entries.iter().find(|e| e.name == ".h");
        assert_eq!(
            h.and_then(|e| e.meta.as_ref()).map(|m| m.hidden),
            Some(true)
        );

        let without = FakePlatform::builder()
            .file("a/x.txt", b"12345678")
            .with_metadata(false)
            .build();
        let entries = list(&without, "a");
        assert!(entries.iter().all(|e| e.meta.is_none()));
        // `lstat` still answers, which is what the caller falls back on.
        assert_eq!(ok(without.lstat(&p("a/x.txt"))).size, Some(8));
    }

    #[test]
    fn batch_sizes_cycle_and_are_capped_at_max() {
        let fs = FakePlatform::builder()
            .bulk("d", 7, |_| false)
            .batch_sizes([1, 3])
            .build();
        let mut cursor = ok(fs.open_dir(&p("d")));
        let mut sizes = Vec::new();
        for _ in 0..5 {
            sizes.push(ok(cursor.next_batch(2)).len());
        }
        // Pattern 1, 3, 1, 3, 1 capped at max 2 gives 1, 2, 1, 2, 1.
        assert_eq!(sizes, [1, 2, 1, 2, 1]);
        assert!(ok(cursor.next_batch(2)).is_empty());
        assert!(ok(cursor.next_batch(2)).is_empty());
    }

    #[test]
    fn zero_in_a_batch_pattern_counts_as_one() {
        let fs = FakePlatform::builder()
            .bulk("d", 3, |_| false)
            .batch_sizes([0])
            .build();
        let mut cursor = ok(fs.open_dir(&p("d")));
        assert_eq!(ok(cursor.next_batch(10)).len(), 1);
        assert_eq!(ok(cursor.next_batch(10)).len(), 1);
        assert_eq!(ok(cursor.next_batch(10)).len(), 1);
        assert!(ok(cursor.next_batch(10)).is_empty());
    }

    #[test]
    fn default_batches_return_as_many_as_allowed() {
        let fs = FakePlatform::builder().bulk("d", 10, |_| false).build();
        let mut cursor = ok(fs.open_dir(&p("d")));
        assert_eq!(ok(cursor.next_batch(4)).len(), 4);
        assert_eq!(ok(cursor.next_batch(100)).len(), 6);
        assert!(ok(cursor.next_batch(100)).is_empty());
    }

    #[test]
    fn next_batch_with_max_zero_consumes_nothing() {
        let fs = FakePlatform::builder().bulk("d", 2, |_| false).build();
        let mut cursor = ok(fs.open_dir(&p("d")));
        assert!(ok(cursor.next_batch(0)).is_empty());
        assert_eq!(ok(cursor.next_batch(5)).len(), 2);
    }

    #[test]
    fn each_open_gets_an_independent_cursor() {
        let fs = FakePlatform::builder().bulk("d", 3, |_| false).build();
        let mut first = ok(fs.open_dir(&p("d")));
        let mut second = ok(fs.open_dir(&p("d")));
        assert_eq!(ok(first.next_batch(3)).len(), 3);
        assert_eq!(ok(second.next_batch(3)).len(), 3);
    }

    #[test]
    fn bulk_names_entries_in_order_and_flags_hidden_by_index() {
        let fs = FakePlatform::builder()
            .bulk("d", 150, |i| i % 2 == 1)
            .build();
        let entries = list(&fs, "d");
        assert_eq!(entries.len(), 150);
        assert_eq!(entries[0].name, "e00000");
        assert_eq!(entries[149].name, "e00149");
        for (i, entry) in entries.iter().enumerate() {
            let hidden = entry.meta.as_ref().map(|m| m.hidden);
            assert_eq!(hidden, Some(i % 2 == 1), "entry {i}");
        }
    }

    #[test]
    fn files_accepts_arbitrary_names_with_hidden_flags() {
        let raw = FakePlatform::non_utf8_name("raw");
        let fs = FakePlatform::builder()
            .files("d", [(OsString::from("a"), true), (raw.clone(), false)])
            .build();
        let entries = list(&fs, "d");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].meta.as_ref().map(|m| m.hidden), Some(true));
        assert_eq!(entries[1].name, raw);
        assert_eq!(entries[1].meta.as_ref().map(|m| m.hidden), Some(false));
    }

    #[test]
    fn non_utf8_names_are_preserved_through_listing_and_lookup() {
        let raw = FakePlatform::non_utf8_name("cafe");
        assert!(raw.to_str().is_none(), "the name must not be valid Unicode");
        let path = Path::new("d").join(&raw);
        let fs = FakePlatform::builder().file(&path, b"raw").build();
        let entries = list(&fs, "d");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, raw);
        assert_eq!(ok(fs.read_at(&p("d").join(&raw), 0, 10)).bytes, b"raw");
        assert_eq!(ok(fs.canonicalize(&p("d").join(&raw))), p("d").join(&raw));
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_name_ends_in_the_invalid_byte_on_unix() {
        use std::os::unix::ffi::OsStrExt;
        assert_eq!(FakePlatform::non_utf8_name("ab").as_bytes(), b"ab\xFF");
    }

    #[cfg(windows)]
    #[test]
    fn non_utf8_name_ends_in_an_unpaired_surrogate_on_windows() {
        use std::os::windows::ffi::OsStrExt;
        let units: Vec<u16> = FakePlatform::non_utf8_name("ab").encode_wide().collect();
        assert_eq!(units, [u16::from(b'a'), u16::from(b'b'), 0xD800]);
    }

    #[test]
    fn roots_default_to_the_tree_root() {
        let roots = ok(example().roots());
        assert_eq!(
            roots,
            [PlatformRoot {
                path: FakePlatform::root(),
                label: None,
                kind: RootKind::Filesystem,
            }]
        );
    }

    #[test]
    fn configured_roots_replace_the_default_and_are_absolute_directories() {
        let fs = FakePlatform::builder()
            .add_root("home/me", None, RootKind::Home)
            .add_root("mnt/usb", Some("USB"), RootKind::Removable)
            .add_root("home/me", None, RootKind::Home)
            .build();
        let roots = ok(fs.roots());
        assert_eq!(roots.len(), 3, "the fake does not de-duplicate");
        assert_eq!(roots[0].path, p("home/me"));
        assert_eq!(roots[0].kind, RootKind::Home);
        assert_eq!(roots[1].label.as_deref(), Some("USB"));
        assert!(roots.iter().all(|r| r.path.is_absolute()));
        assert_eq!(ok(fs.lstat(&roots[1].path)).kind, EntryKind::Directory);
    }

    #[test]
    fn platform_root_is_reported_exactly_as_given() {
        let odd = PlatformRoot {
            path: PathBuf::from("relative"),
            label: None,
            kind: RootKind::Drive,
        };
        let fs = FakePlatform::builder().platform_root(odd.clone()).build();
        assert_eq!(ok(fs.roots()), [odd]);
    }

    #[test]
    fn works_as_a_shared_trait_object() {
        let fs: std::sync::Arc<dyn PlatformFs> = std::sync::Arc::new(example());
        assert_eq!(ok(fs.lstat(&p("a/x.txt"))).size, Some(8));
        fn is_send_sync<T: Send + Sync + 'static>() {}
        is_send_sync::<FakePlatform>();
    }
}
