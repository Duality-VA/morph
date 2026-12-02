//! `FakePlatform`: an in-memory [`PlatformFs`] that touches no disk.
//!
//! The fake exists so that EFL's portable rules can be tested on every CI
//! target without a real filesystem, and so tests can force situations a real
//! disk makes hard to produce: non-UTF-8 names, permission-denied entries,
//! odd batch sizes, platforms that give no metadata during enumeration, and
//! watches whose notices are scripted.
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
//! # Shared state and scripted changes
//!
//! A `FakePlatform` is a handle on state shared by every clone: clones see one
//! tree, one set of open watches, and one `RenameKey` counter. The tree changes
//! only through [`FakePlatform::apply`], which takes a
//! [`FixtureChange`](crate::testing::FixtureChange) and queues the raw events
//! the OS would report to every watch open on an affected directory.
//! [`FakePlatform::inject`] queues raw events without touching the tree, for
//! cases a real platform produces rarely: overflow, split rename halves, an
//! invalid name, or `WatchedGone`.
//!
//! Builder paths are the only way to set the tree up before it is shared.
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
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{
    Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard, Weak,
};
use std::time::{Duration, Instant, UNIX_EPOCH};

use engine_core::{EntryKind, IoKind, NameRule, RootKind};

use crate::names::portable_rules;
use crate::spi::{
    DirCursor, GoneReason, LinkKind, PlatformDiskSpace, PlatformEntry, PlatformError, PlatformFs,
    PlatformLink, PlatformMeta, PlatformRead, PlatformReader, PlatformResult, PlatformRoot,
    PlatformWatch, PlatformWriter, RawWatchEvent, RenameKey, WatchWaker,
};
use crate::testing::FixtureChange;
use crate::testing::decorators::{Gate, PlatformOp};

/// Seconds after the Unix epoch reported as every entry's modification time.
const MODIFIED_SECS: u64 = 1_700_000_000;

/// Symlink hops allowed in one lookup before reporting a loop.
const MAX_SYMLINK_HOPS: usize = 40;

/// Capacity reported for a volume the builder did not configure.
const DEFAULT_DISK_SPACE: PlatformDiskSpace = PlatformDiskSpace {
    total: 1 << 40,
    available: 1 << 39,
};

/// Locks a mutex, recovering the data if another thread panicked while
/// holding it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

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
    Dir {
        children: Vec<OsString>,
    },
    File {
        bytes: Vec<u8>,
    },
    Symlink {
        target: PathBuf,
        kind: LinkKind,
    },
    /// A FIFO, socket, or device node: `EntryKind::Other`, never opened.
    Special,
}

#[derive(Debug, Clone)]
struct Node {
    kind: NodeKind,
    hidden: bool,
    denied: bool,
    readonly: bool,
}

impl Node {
    fn new(kind: NodeKind) -> Self {
        Self {
            kind,
            hidden: false,
            denied: false,
            readonly: false,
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
            NodeKind::Symlink { target, .. } => (EntryKind::Symlink, None, Some(target.clone())),
            NodeKind::Special => (EntryKind::Other, None, None),
        };
        PlatformMeta {
            kind,
            size,
            modified: Some(UNIX_EPOCH + Duration::from_secs(MODIFIED_SECS)),
            created: None,
            accessed: None,
            readonly: self.readonly,
            hidden: self.hidden,
            link_target,
            // Plausible Unix details, so contract tests and plugins that run
            // over the fake see every part the Linux provider fills.
            details: engine_core::EntryDetails {
                mode: Some(match kind {
                    EntryKind::Directory => 0o755,
                    _ if self.readonly => 0o444,
                    _ => 0o644,
                }),
                owner: Some("fake".to_owned()),
                group: Some("fake".to_owned()),
                system: None,
                archive: None,
            },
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

    fn is_dir(&self) -> bool {
        matches!(self.kind, NodeKind::Dir { .. })
    }
}

/// The mutable part of a fake platform: the tree and its enumeration settings.
#[derive(Debug)]
struct Tree {
    nodes: HashMap<PathBuf, Node>,
    roots: Vec<PlatformRoot>,
    batch_sizes: Vec<usize>,
    with_metadata: bool,
    /// Unread-event limit of one watch. `None` means no limit.
    watch_queue_limit: Option<usize>,
    /// Subtrees marked as their own device, in builder order. Device 0 is the
    /// root; marked subtree `i` is device `i + 1`.
    devices: Vec<PathBuf>,
    /// Capacity of each device, indexed by device id. Unconfigured devices
    /// keep the default so every fake tree answers `disk_space`.
    volumes: Vec<PlatformDiskSpace>,
}

impl Tree {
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
                        Some(NodeKind::Symlink { target, .. }) if follow_final || !is_last => {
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

    /// Resolves the parent directories of `names` and returns the key of the
    /// last name's parent.
    ///
    /// Every parent must be an existing, readable directory; anything else is
    /// an error and changes nothing.
    fn parent_key(&self, names: &[OsString]) -> PlatformResult<PathBuf> {
        let Some((_leaf, parents)) = names.split_last() else {
            return Err(PlatformError::InvalidPath {
                reason: "the fake root cannot be created, removed or renamed".to_owned(),
            });
        };
        let parent = key_of(parents);
        match self.nodes.get(&parent) {
            Some(node) if node.is_dir() && !node.denied => Ok(parent),
            Some(Node {
                kind: NodeKind::Dir { .. },
                ..
            }) => Err(PlatformError::PermissionDenied),
            Some(_) => Err(PlatformError::NotDirectory),
            None => Err(PlatformError::NotFound),
        }
    }

    /// The device a key lives on: the longest marked prefix, or 0.
    fn device(&self, key: &Path) -> u64 {
        let mut best = 0u64;
        let mut best_components = 0usize;
        for (index, path) in self.devices.iter().enumerate() {
            if key.starts_with(path) {
                let components = path.components().count();
                if components >= best_components {
                    best_components = components;
                    best = u64::try_from(index).unwrap_or(u64::MAX).saturating_add(1);
                }
            }
        }
        best
    }

    /// Removes `key` and every node below it.
    fn remove_subtree(&mut self, key: &Path) -> bool {
        let existed = self.nodes.contains_key(key);
        self.nodes.retain(|existing, _| !existing.starts_with(key));
        existed
    }

    /// Lists `name` as a child of the directory at `parent`, once.
    fn attach(&mut self, parent: &Path, name: &OsStr) {
        if let Some(Node {
            kind: NodeKind::Dir { children },
            ..
        }) = self.nodes.get_mut(parent)
            && !children.iter().any(|child| child == name)
        {
            children.push(name.to_owned());
        }
    }

    /// Removes `name` from the child list of the directory at `parent`.
    fn detach(&mut self, parent: &Path, name: &OsStr) {
        if let Some(Node {
            kind: NodeKind::Dir { children },
            ..
        }) = self.nodes.get_mut(parent)
        {
            children.retain(|child| child != name);
        }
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

/// One open watch's queue: the raw events its consumer has not read yet.
#[derive(Debug)]
struct FakeWatchQueue {
    /// The watched directory, as an absolute fake path.
    dir: PathBuf,
    state: Mutex<FakeQueueState>,
    /// Signalled whenever an event is queued or `wake` is called.
    changed: Condvar,
}

#[derive(Debug)]
struct FakeQueueState {
    events: VecDeque<RawWatchEvent>,
    /// Set by `wake`, cleared by the next `next_events` that returns because
    /// of it.
    woken: bool,
    /// Set once `WatchedGone` has been returned: later calls return nothing.
    gone: bool,
}

impl FakeWatchQueue {
    fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            state: Mutex::new(FakeQueueState {
                events: VecDeque::new(),
                woken: false,
                gone: false,
            }),
            changed: Condvar::new(),
        }
    }

    /// Appends events, honouring the configured unread limit.
    ///
    /// Passing the limit replaces every unread event with one `Overflow`, as
    /// the inotify queue does; events that arrive later queue after it.
    fn push(&self, limit: Option<usize>, events: impl IntoIterator<Item = RawWatchEvent>) {
        let mut state = lock(&self.state);
        if state.gone {
            return;
        }
        for event in events {
            state.events.push_back(event);
            if let Some(limit) = limit
                && state.events.len() > limit
            {
                state.events.clear();
                state.events.push_back(RawWatchEvent::Overflow);
            }
        }
        self.changed.notify_all();
    }
}

/// An error the fake returns instead of performing a call.
///
/// A fault names which calls count, an optional path prefix, how many matching
/// calls pass through first, the error to return, and whether it fires once or
/// on every later match. A fired fault changes nothing: the tree, the watch
/// queues, and the counters stay as they were.
#[derive(Debug, Clone)]
pub struct Fault {
    /// Which calls count.
    pub ops: Vec<PlatformOp>,
    /// Only calls on paths under this prefix count.
    pub under: Option<PathBuf>,
    /// How many matching calls pass through before the fault fires.
    pub skip: usize,
    /// The error returned when the fault fires.
    pub error: PlatformError,
    /// `false` fires once; `true` fires on every later match.
    pub repeat: bool,
}

impl Fault {
    /// Every call of `op` that comes next: skip 0, a generic I/O error, once.
    pub fn on(op: PlatformOp) -> Self {
        Self {
            ops: vec![op],
            under: None,
            skip: 0,
            error: PlatformError::Io {
                kind: IoKind::Other,
                message: "injected".to_owned(),
            },
            repeat: false,
        }
    }

    /// Every call of any of `ops`.
    pub fn any_of(ops: &[PlatformOp]) -> Self {
        Self {
            ops: ops.to_vec(),
            under: None,
            skip: 0,
            error: PlatformError::Io {
                kind: IoKind::Other,
                message: "injected".to_owned(),
            },
            repeat: false,
        }
    }

    /// Only calls on paths under `prefix`.
    pub fn under(mut self, prefix: impl AsRef<Path>) -> Self {
        self.under = Some(abs_path(prefix.as_ref()));
        self
    }

    /// Let `skip` matching calls pass through first.
    pub fn after(mut self, skip: usize) -> Self {
        self.skip = skip;
        self
    }

    /// Return `error` when the fault fires.
    pub fn error(mut self, error: PlatformError) -> Self {
        self.error = error;
        self
    }

    /// Fire on every later match instead of once.
    pub fn always(mut self) -> Self {
        self.repeat = true;
        self
    }

    /// Every op that changes or reads data during a copy.
    pub const COPY_OPS: &'static [PlatformOp] = &[
        PlatformOp::CreateDir,
        PlatformOp::CreateNew,
        PlatformOp::WriteChunk,
        PlatformOp::FinishWrite,
        PlatformOp::CreateSymlink,
        PlatformOp::SetCopiedMeta,
        PlatformOp::OpenRead,
        PlatformOp::ReadChunk,
        PlatformOp::ReadLink,
    ];
}

/// One armed fault and how many matching calls it has seen.
#[derive(Debug)]
struct ArmedFault {
    fault: Fault,
    seen: usize,
}

/// One call the fake served, for ordering and counting assertions.
#[derive(Debug, Clone)]
struct FakeCall {
    op: PlatformOp,
    path: PathBuf,
    /// `Some` only for `FinishWrite`.
    durable: Option<bool>,
}

/// The state every clone of a [`FakePlatform`] shares.
#[derive(Debug)]
struct FakeShared {
    tree: RwLock<Tree>,
    /// One entry per open watch. Dead entries are pruned when events are
    /// queued, so the list never grows without bound.
    watches: Mutex<Vec<Weak<FakeWatchQueue>>>,
    /// Key handed to the next `MovedFrom`/`MovedTo` pair.
    next_key: AtomicU64,
    /// Platform watches that have been returned and not yet dropped.
    open_watches: AtomicUsize,
    /// Armed faults, oldest first.
    faults: Mutex<Vec<ArmedFault>>,
    /// Every primitive call the fake served, in order.
    log: Mutex<Vec<FakeCall>>,
    /// Every `open_read` call, including the ones it refused.
    opened_for_read: Mutex<Vec<PathBuf>>,
    /// The original paths of entries moved to the Trash.
    trashed: Mutex<Vec<PathBuf>>,
    /// The chunk write that is held, and its gate.
    hold: Mutex<Option<(usize, Gate)>>,
    /// How many chunk writes have been made.
    writes: AtomicUsize,
}

impl FakeShared {
    /// Queues `events` to every open watch whose directory is `dir`.
    fn queue_to(&self, dir: &Path, events: impl IntoIterator<Item = RawWatchEvent> + Clone) {
        let limit = {
            let tree = self.tree.read().unwrap_or_else(PoisonError::into_inner);
            tree.watch_queue_limit
        };
        let mut watches = lock(&self.watches);
        watches.retain(|weak| {
            let Some(queue) = weak.upgrade() else {
                return false;
            };
            if queue.dir == dir {
                queue.push(limit, events.clone());
            }
            true
        });
    }

    /// Queues `events` to every open watch on `dir` or below it.
    fn queue_to_subtree(
        &self,
        dir: &Path,
        events: impl IntoIterator<Item = RawWatchEvent> + Clone,
    ) {
        let limit = {
            let tree = self.tree.read().unwrap_or_else(PoisonError::into_inner);
            tree.watch_queue_limit
        };
        let mut watches = lock(&self.watches);
        watches.retain(|weak| {
            let Some(queue) = weak.upgrade() else {
                return false;
            };
            if queue.dir.starts_with(dir) {
                queue.push(limit, events.clone());
            }
            true
        });
    }
}

/// An in-memory [`PlatformFs`]. See [`FakePlatformBuilder`] for how paths are
/// resolved and how conflicting additions behave.
///
/// A clone is a handle on the same tree: clones share one tree, one set of open
/// watches and one rename-key counter. The tree changes only through
/// [`apply`](Self::apply). The tree lives under [`FakePlatform::root`], which
/// is `/` on Unix and `C:\` on Windows. Names are case-sensitive on every
/// host. *Hidden* is an explicit per-entry flag, never inferred from a name. A
/// *denied* entry exists and `lstat` works on it, but `open_dir` and `read_at`
/// return [`PlatformError::PermissionDenied`], and so does any lookup that
/// passes through a denied directory. Directory enumeration yields entries in
/// the order they were added.
#[derive(Debug, Clone)]
pub struct FakePlatform {
    shared: Arc<FakeShared>,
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

    fn tree(&self) -> RwLockReadGuard<'_, Tree> {
        self.shared
            .tree
            .read()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn tree_mut(&self) -> RwLockWriteGuard<'_, Tree> {
        self.shared
            .tree
            .write()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Arms `fault`. Faults are consulted oldest first.
    pub fn inject_fault(&self, fault: Fault) {
        lock(&self.shared.faults).push(ArmedFault { fault, seen: 0 });
    }

    /// Disarms every fault.
    pub fn clear_faults(&self) {
        lock(&self.shared.faults).clear();
    }

    /// How many calls of `ops` the fake has served, for sizing a fault.
    pub fn call_count(&self, ops: &[PlatformOp]) -> usize {
        lock(&self.shared.log)
            .iter()
            .filter(|call| ops.contains(&call.op))
            .count()
    }

    /// Holds the `n`-th later chunk write at the returned, initially closed
    /// gate. Releasing the gate lets the write through and disarms the hold.
    pub fn hold_write(&self, n: usize) -> Gate {
        let gate = Gate::new();
        gate.close();
        *lock(&self.shared.hold) = Some((n.max(1), gate.clone()));
        gate
    }

    /// Every primitive call the fake served, in order, as
    /// `(operation, path, durable)`; `durable` is `Some` only for a writer's
    /// `finish`.
    pub fn call_log(&self) -> Vec<(PlatformOp, PathBuf, Option<bool>)> {
        lock(&self.shared.log)
            .iter()
            .map(|call| (call.op, call.path.clone(), call.durable))
            .collect()
    }

    /// Every `open_read` call, including refused ones.
    pub fn opened_for_read(&self) -> Vec<PathBuf> {
        lock(&self.shared.opened_for_read).clone()
    }

    /// The original paths of entries moved to the Trash.
    pub fn trashed(&self) -> Vec<PathBuf> {
        lock(&self.shared.trashed).clone()
    }

    /// Applies `change`: changes the tree and queues the raw events the OS
    /// would report.
    ///
    /// Every change is validated first. A parent directory, `Write`/`Remove`
    /// target, or `Rename` source that does not exist returns `Err`, leaves the
    /// tree unchanged, and queues no event. A rename replaces an existing
    /// destination silently and queues no `Removed` for it, as inotify does.
    /// Renaming a directory queues `MovedFrom` and `MovedTo` around `rename`,
    /// and `WatchedGone { Moved }` to every watch on or below it.
    pub fn apply(&self, change: &FixtureChange) -> PlatformResult<()> {
        match change {
            FixtureChange::CreateFile {
                path,
                bytes,
                hidden,
            } => self.apply_create(
                path,
                NodeKind::File {
                    bytes: bytes.clone(),
                },
                *hidden,
            ),
            FixtureChange::CreateDir { path } => self.apply_create(
                path,
                NodeKind::Dir {
                    children: Vec::new(),
                },
                false,
            ),
            FixtureChange::Write { path, bytes } => self.apply_write(path, bytes),
            FixtureChange::Remove { path } => self.apply_remove(path),
            FixtureChange::Rename { from, to } => self.apply_rename(from, to),
        }
    }

    /// Queues raw events to every open watch on `dir`, without changing the
    /// tree and without validating the names.
    ///
    /// Use it for what a real platform produces rarely or never on a healthy
    /// disk: `Overflow`, split rename halves, an invalid name, or
    /// `WatchedGone`.
    pub fn inject(&self, dir: impl AsRef<Path>, events: impl IntoIterator<Item = RawWatchEvent>) {
        let dir = abs_path(dir.as_ref());
        self.shared
            .queue_to(&dir, events.into_iter().collect::<Vec<_>>());
    }

    /// How many watches [`PlatformFs::watch`] has returned and that have not
    /// been dropped yet.
    pub fn open_watches(&self) -> usize {
        self.shared.open_watches.load(Ordering::SeqCst)
    }

    fn apply_create(&self, path: &Path, kind: NodeKind, hidden: bool) -> PlatformResult<()> {
        let Some(names) = lexical_names(path) else {
            return Err(PlatformError::InvalidPath {
                reason: format!("not a fake-tree path: {}", path.display()),
            });
        };
        let mut tree = self.tree_mut();
        let parent = tree.parent_key(&names)?;
        let Some((leaf, _)) = names.split_last() else {
            return Err(PlatformError::InvalidPath {
                reason: "the fake root cannot be created".to_owned(),
            });
        };
        let key = parent.join(leaf);
        if tree.remove_subtree(&key) {
            tree.detach(&parent, leaf);
        }
        let mut node = Node::new(kind);
        node.hidden = hidden;
        tree.nodes.insert(key, node);
        tree.attach(&parent, leaf);
        drop(tree);

        self.shared
            .queue_to(&parent, [RawWatchEvent::Created { name: leaf.clone() }]);
        Ok(())
    }

    fn apply_write(&self, path: &Path, bytes: &[u8]) -> PlatformResult<()> {
        let Some(names) = lexical_names(path) else {
            return Err(PlatformError::InvalidPath {
                reason: format!("not a fake-tree path: {}", path.display()),
            });
        };
        let mut tree = self.tree_mut();
        let parent = tree.parent_key(&names)?;
        let Some((leaf, _)) = names.split_last() else {
            return Err(PlatformError::NotFound);
        };
        let key = parent.join(leaf);
        match tree.nodes.get_mut(&key).map(|node| &mut node.kind) {
            Some(NodeKind::File { bytes: content }) => *content = bytes.to_vec(),
            Some(_) => {
                return Err(PlatformError::IsDirectory);
            }
            None => return Err(PlatformError::NotFound),
        }
        drop(tree);

        self.shared
            .queue_to(&parent, [RawWatchEvent::Modified { name: leaf.clone() }]);
        Ok(())
    }

    fn apply_remove(&self, path: &Path) -> PlatformResult<()> {
        let Some(names) = lexical_names(path) else {
            return Err(PlatformError::InvalidPath {
                reason: format!("not a fake-tree path: {}", path.display()),
            });
        };
        let mut tree = self.tree_mut();
        let parent = tree.parent_key(&names)?;
        let Some((leaf, _)) = names.split_last() else {
            return Err(PlatformError::NotFound);
        };
        let key = parent.join(leaf);
        let Some(node) = tree.nodes.get(&key) else {
            return Err(PlatformError::NotFound);
        };
        let was_dir = node.is_dir();
        tree.detach(&parent, leaf);
        tree.remove_subtree(&key);
        drop(tree);

        self.shared
            .queue_to(&parent, [RawWatchEvent::Removed { name: leaf.clone() }]);
        if was_dir {
            self.shared.queue_to_subtree(
                &key,
                [RawWatchEvent::WatchedGone {
                    reason: GoneReason::Deleted,
                }],
            );
        }
        Ok(())
    }

    fn apply_rename(&self, from: &Path, to: &Path) -> PlatformResult<()> {
        let (Some(from_names), Some(to_names)) = (lexical_names(from), lexical_names(to)) else {
            return Err(PlatformError::InvalidPath {
                reason: format!(
                    "not fake-tree paths: {} -> {}",
                    from.display(),
                    to.display()
                ),
            });
        };
        let mut tree = self.tree_mut();
        let from_parent = tree.parent_key(&from_names)?;
        let to_parent = tree.parent_key(&to_names)?;
        let (Some((from_leaf, _)), Some((to_leaf, _))) =
            (from_names.split_last(), to_names.split_last())
        else {
            return Err(PlatformError::InvalidPath {
                reason: "the fake root cannot be renamed".to_owned(),
            });
        };
        let from_key = from_parent.join(from_leaf);
        let to_key = to_parent.join(to_leaf);
        let Some(node) = tree.nodes.get(&from_key) else {
            return Err(PlatformError::NotFound);
        };
        let was_dir = node.is_dir();
        if from_key == to_key {
            return Ok(());
        }

        // A rename replaces an existing destination silently (Requirement 21.6).
        if tree.remove_subtree(&to_key) {
            tree.detach(&to_parent, to_leaf);
        }

        let moved: Vec<(PathBuf, Node)> = tree
            .nodes
            .iter()
            .filter(|(key, _)| key.starts_with(&from_key))
            .map(|(key, node)| (key.clone(), node.clone()))
            .collect();
        for (key, _) in &moved {
            tree.nodes.remove(key);
        }
        for (key, node) in moved {
            let rest = key.strip_prefix(&from_key).unwrap_or(Path::new(""));
            tree.nodes.insert(to_key.join(rest), node);
        }
        tree.detach(&from_parent, from_leaf);
        tree.attach(&to_parent, to_leaf);
        drop(tree);

        let key = RenameKey(self.shared.next_key.fetch_add(1, Ordering::SeqCst));
        self.shared.queue_to(
            &from_parent,
            [RawWatchEvent::MovedFrom {
                name: from_leaf.clone(),
                key,
            }],
        );
        self.shared.queue_to(
            &to_parent,
            [RawWatchEvent::MovedTo {
                name: to_leaf.clone(),
                key,
            }],
        );
        if was_dir {
            self.shared.queue_to_subtree(
                &from_key,
                [RawWatchEvent::WatchedGone {
                    reason: GoneReason::Moved,
                }],
            );
        }
        Ok(())
    }
}

/// Records one call for `call_count` and the ordering assertions.
fn record_call(shared: &FakeShared, op: PlatformOp, path: &Path, durable: Option<bool>) {
    lock(&shared.log).push(FakeCall {
        op,
        path: path.to_path_buf(),
        durable,
    });
}

/// Returns the error of the first armed fault that fires for this call.
fn check_fault(shared: &FakeShared, op: PlatformOp, path: &Path) -> PlatformResult<()> {
    let mut faults = lock(&shared.faults);
    let mut fire = None;
    let mut remove = Vec::new();
    for (index, armed) in faults.iter_mut().enumerate() {
        if !armed.fault.ops.contains(&op) {
            continue;
        }
        if let Some(prefix) = &armed.fault.under
            && !path.starts_with(prefix)
        {
            continue;
        }
        armed.seen += 1;
        if armed.seen > armed.fault.skip {
            fire = Some(armed.fault.error.clone());
            if !armed.fault.repeat {
                remove.push(index);
            }
            break;
        }
    }
    for index in remove.into_iter().rev() {
        faults.remove(index);
    }
    match fire {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Resolves the parent of a creating call and returns its key and the leaf
/// name. The parent must exist, be readable, and be a directory.
fn prepare_target(tree: &Tree, path: &Path) -> PlatformResult<(PathBuf, OsString)> {
    let parent = path.parent().ok_or_else(|| PlatformError::InvalidPath {
        reason: "the fake root cannot be created, removed or renamed".to_owned(),
    })?;
    let leaf = path
        .file_name()
        .ok_or_else(|| PlatformError::InvalidPath {
            reason: "a path must name an entry below the root".to_owned(),
        })?
        .to_os_string();
    let parent_key = tree.resolve(parent, true)?;
    match tree.nodes.get(&parent_key) {
        Some(node) if node.is_dir() && !node.denied => Ok((parent_key, leaf)),
        Some(Node {
            kind: NodeKind::Dir { .. },
            ..
        }) => Err(PlatformError::PermissionDenied),
        Some(_) => Err(PlatformError::NotDirectory),
        None => Err(PlatformError::NotFound),
    }
}

/// Splits a resolved key into its parent and its own name.
fn parent_and_name(key: &Path) -> PlatformResult<(PathBuf, OsString)> {
    let parent = key.parent().ok_or_else(|| PlatformError::InvalidPath {
        reason: "the fake root cannot be created, removed or renamed".to_owned(),
    })?;
    let name = key
        .file_name()
        .ok_or_else(|| PlatformError::InvalidPath {
            reason: "a path must name an entry below the root".to_owned(),
        })?
        .to_os_string();
    Ok((parent.to_path_buf(), name))
}

/// The kind of the longest root that contains `key`.
fn root_kind_at(tree: &Tree, key: &Path) -> Option<RootKind> {
    let mut best: Option<(usize, RootKind)> = None;
    for root in &tree.roots {
        if key.starts_with(&root.path) {
            let components = root.path.components().count();
            if best.is_none_or(|(longest, _)| components >= longest) {
                best = Some((components, root.kind));
            }
        }
    }
    best.map(|(_, kind)| kind)
}

/// A sequential reader over a fake file's bytes.
struct FakeReader {
    shared: Arc<FakeShared>,
    path: PathBuf,
    data: Vec<u8>,
    position: usize,
}

impl PlatformReader for FakeReader {
    fn read_chunk(&mut self, buf: &mut [u8]) -> PlatformResult<usize> {
        record_call(&self.shared, PlatformOp::ReadChunk, &self.path, None);
        check_fault(&self.shared, PlatformOp::ReadChunk, &self.path)?;
        let left = self.data.len().saturating_sub(self.position);
        let take = buf.len().min(left);
        buf[..take].copy_from_slice(&self.data[self.position..self.position + take]);
        self.position += take;
        Ok(take)
    }
}

/// A writer over a fake file, writing each chunk into the node so a writer
/// dropped before `finish` leaves what was written.
struct FakeWriter {
    shared: Arc<FakeShared>,
    path: PathBuf,
}

impl FakeWriter {
    fn append(&self, bytes: &[u8]) -> PlatformResult<()> {
        let mut tree = self
            .shared
            .tree
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        let key = tree.resolve(&self.path, false)?;
        match tree.nodes.get_mut(&key).map(|node| &mut node.kind) {
            Some(NodeKind::File { bytes: content }) => {
                content.extend_from_slice(bytes);
                Ok(())
            }
            Some(_) => Err(PlatformError::IsDirectory),
            None => Err(PlatformError::NotFound),
        }
    }
}

impl PlatformWriter for FakeWriter {
    fn write_chunk(&mut self, bytes: &[u8]) -> PlatformResult<()> {
        record_call(&self.shared, PlatformOp::WriteChunk, &self.path, None);
        check_fault(&self.shared, PlatformOp::WriteChunk, &self.path)?;
        self.shared.writes.fetch_add(1, Ordering::SeqCst);
        let gate = {
            let mut hold = lock(&self.shared.hold);
            match hold.as_mut() {
                Some((remaining, gate)) => {
                    *remaining = remaining.saturating_sub(1);
                    if *remaining == 0 {
                        let gate = gate.clone();
                        *hold = None;
                        Some(gate)
                    } else {
                        None
                    }
                }
                None => None,
            }
        };
        if let Some(gate) = gate
            && !gate.pass()
        {
            return Err(PlatformError::Io {
                kind: IoKind::TimedOut,
                message: "the write gate was not released within its time limit".to_owned(),
            });
        }
        self.append(bytes)
    }

    fn finish(self: Box<Self>, durable: bool) -> PlatformResult<()> {
        record_call(
            &self.shared,
            PlatformOp::FinishWrite,
            &self.path,
            Some(durable),
        );
        check_fault(&self.shared, PlatformOp::FinishWrite, &self.path)?;
        let tree = self
            .shared
            .tree
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        let key = tree.resolve(&self.path, false)?;
        if !matches!(
            tree.nodes.get(&key).map(|node| &node.kind),
            Some(NodeKind::File { .. })
        ) {
            return Err(PlatformError::NotFound);
        }
        drop(tree);
        let (parent, name) = parent_and_name(&key)?;
        self.shared
            .queue_to(&parent, [RawWatchEvent::Modified { name }]);
        Ok(())
    }
}

impl PlatformFs for FakePlatform {
    fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
        Ok(self.tree().roots.clone())
    }

    fn open_dir(&self, path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
        let tree = self.tree();
        let key = tree.resolve(path, true)?;
        let node = tree.nodes.get(&key).ok_or(PlatformError::NotFound)?;
        let NodeKind::Dir { children } = &node.kind else {
            return Err(PlatformError::NotDirectory);
        };
        if node.denied {
            return Err(PlatformError::PermissionDenied);
        }
        let entries = children
            .iter()
            .filter_map(|name| {
                let child = tree.nodes.get(&key.join(name))?;
                Some(PlatformEntry {
                    name: name.clone(),
                    meta: tree
                        .with_metadata
                        .then(|| child.meta(Some(name.as_os_str()))),
                })
            })
            .collect();
        Ok(Box::new(FakeCursor {
            entries,
            batch_sizes: tree.batch_sizes.clone(),
            calls: 0,
        }))
    }

    fn lstat(&self, path: &Path) -> PlatformResult<PlatformMeta> {
        let tree = self.tree();
        let key = tree.resolve(path, false)?;
        tree.nodes
            .get(&key)
            .map(|node| node.meta(key.file_name()))
            .ok_or(PlatformError::NotFound)
    }

    fn read_at(&self, path: &Path, offset: u64, max_bytes: u64) -> PlatformResult<PlatformRead> {
        let tree = self.tree();
        let key = tree.resolve(path, true)?;
        let node = tree.nodes.get(&key).ok_or(PlatformError::NotFound)?;
        if node.denied {
            return Err(PlatformError::PermissionDenied);
        }
        let bytes = match &node.kind {
            NodeKind::File { bytes } => bytes,
            NodeKind::Dir { .. } => return Err(PlatformError::IsDirectory),
            NodeKind::Special => {
                return Err(PlatformError::Unsupported {
                    operation: "read_at of a non-regular file".to_owned(),
                });
            }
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
        let tree = self.tree();
        let key = tree.resolve(path, true)?;
        if tree.nodes.contains_key(&key) {
            Ok(key)
        } else {
            Err(PlatformError::NotFound)
        }
    }

    /// Reports the capacity of the volume that holds `path`.
    ///
    /// The volume comes from the device of the resolved key, so a file inside
    /// a marked subtree reports that subtree's capacity. The builder's value
    /// is passed through unchanged: a platform is allowed to report more
    /// available bytes than total bytes, and the provider does the clamping.
    fn disk_space(&self, path: &Path) -> PlatformResult<PlatformDiskSpace> {
        let tree = self.tree();
        let key = tree.resolve(path, true)?;
        if !tree.nodes.contains_key(&key) {
            return Err(PlatformError::NotFound);
        }
        let device = tree.device(&key);
        Ok(tree
            .volumes
            .get(usize::try_from(device).unwrap_or(usize::MAX))
            .copied()
            .unwrap_or(DEFAULT_DISK_SPACE))
    }

    /// Opens a watch on an existing, readable directory of the tree.
    ///
    /// No disk is touched. The returned watch receives the events that
    /// [`apply`](FakePlatform::apply) and [`inject`](FakePlatform::inject)
    /// queue from any clone.
    fn watch(&self, dir: &Path) -> PlatformResult<Box<dyn PlatformWatch>> {
        let key = {
            let tree = self.tree();
            let key = tree.resolve(dir, true)?;
            match tree.nodes.get(&key) {
                Some(node) if node.is_dir() && !node.denied => key,
                Some(Node {
                    kind: NodeKind::Dir { .. },
                    ..
                }) => return Err(PlatformError::PermissionDenied),
                Some(_) => return Err(PlatformError::NotDirectory),
                None => return Err(PlatformError::NotFound),
            }
        };
        let queue = Arc::new(FakeWatchQueue::new(key));
        lock(&self.shared.watches).push(Arc::downgrade(&queue));
        self.shared.open_watches.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(FakeWatch {
            queue,
            shared: Arc::clone(&self.shared),
        }))
    }

    fn create_dir(&self, path: &Path) -> PlatformResult<()> {
        record_call(&self.shared, PlatformOp::CreateDir, path, None);
        check_fault(&self.shared, PlatformOp::CreateDir, path)?;
        let mut tree = self.tree_mut();
        let (parent, leaf) = prepare_target(&tree, path)?;
        let key = parent.join(&leaf);
        if tree.nodes.contains_key(&key) {
            return Err(PlatformError::AlreadyExists);
        }
        tree.nodes.insert(key, Node::empty_dir());
        tree.attach(&parent, &leaf);
        drop(tree);
        self.shared
            .queue_to(&parent, [RawWatchEvent::Created { name: leaf }]);
        Ok(())
    }

    fn rename_noreplace(&self, from: &Path, to: &Path) -> PlatformResult<()> {
        record_call(&self.shared, PlatformOp::RenameNoReplace, to, None);
        check_fault(&self.shared, PlatformOp::RenameNoReplace, to)?;
        let mut tree = self.tree_mut();
        // The source's final component is not followed: a link moves as the
        // link.
        let from_key = tree.resolve(from, false)?;
        if !tree.nodes.contains_key(&from_key) {
            return Err(PlatformError::NotFound);
        }
        let (to_parent, to_leaf) = prepare_target(&tree, to)?;
        let to_key = to_parent.join(&to_leaf);
        // The device check comes before the target check, as on Linux.
        if tree.device(&from_key) != tree.device(&to_key) {
            return Err(PlatformError::CrossDevice);
        }
        if from_key == to_key {
            return Ok(());
        }
        if tree.nodes.contains_key(&to_key) {
            return Err(PlatformError::AlreadyExists);
        }
        let (from_parent, from_leaf) = parent_and_name(&from_key)?;
        let was_dir = tree.nodes.get(&from_key).is_some_and(Node::is_dir);

        let moved: Vec<(PathBuf, Node)> = tree
            .nodes
            .iter()
            .filter(|(key, _)| key.starts_with(&from_key))
            .map(|(key, node)| (key.clone(), node.clone()))
            .collect();
        for (key, _) in &moved {
            tree.nodes.remove(key);
        }
        for (key, node) in moved {
            let rest = key.strip_prefix(&from_key).unwrap_or(Path::new(""));
            tree.nodes.insert(to_key.join(rest), node);
        }
        tree.detach(&from_parent, &from_leaf);
        tree.attach(&to_parent, &to_leaf);
        drop(tree);

        let key = RenameKey(self.shared.next_key.fetch_add(1, Ordering::SeqCst));
        self.shared.queue_to(
            &from_parent,
            [RawWatchEvent::MovedFrom {
                name: from_leaf,
                key,
            }],
        );
        self.shared
            .queue_to(&to_parent, [RawWatchEvent::MovedTo { name: to_leaf, key }]);
        if was_dir {
            self.shared.queue_to_subtree(
                &from_key,
                [RawWatchEvent::WatchedGone {
                    reason: GoneReason::Moved,
                }],
            );
        }
        Ok(())
    }

    fn open_read(&self, path: &Path) -> PlatformResult<Box<dyn PlatformReader>> {
        let absolute = abs_path(path);
        lock(&self.shared.opened_for_read).push(absolute.clone());
        record_call(&self.shared, PlatformOp::OpenRead, path, None);
        check_fault(&self.shared, PlatformOp::OpenRead, path)?;
        let tree = self.tree();
        let key = tree.resolve(path, false)?;
        let node = tree.nodes.get(&key).ok_or(PlatformError::NotFound)?;
        if node.denied {
            return Err(PlatformError::PermissionDenied);
        }
        match &node.kind {
            NodeKind::File { bytes } => Ok(Box::new(FakeReader {
                shared: Arc::clone(&self.shared),
                path: absolute,
                data: bytes.clone(),
                position: 0,
            })),
            NodeKind::Symlink { .. } => Err(PlatformError::Unsupported {
                operation: "open_read of a link".to_owned(),
            }),
            NodeKind::Special => Err(PlatformError::Unsupported {
                operation: "open_read of a non-regular file (fifo)".to_owned(),
            }),
            NodeKind::Dir { .. } => Err(PlatformError::Unsupported {
                operation: "open_read of a non-regular file (directory)".to_owned(),
            }),
        }
    }

    fn create_new(&self, path: &Path) -> PlatformResult<Box<dyn PlatformWriter>> {
        record_call(&self.shared, PlatformOp::CreateNew, path, None);
        check_fault(&self.shared, PlatformOp::CreateNew, path)?;
        let mut tree = self.tree_mut();
        let (parent, leaf) = prepare_target(&tree, path)?;
        let key = parent.join(&leaf);
        if tree.nodes.contains_key(&key) {
            return Err(PlatformError::AlreadyExists);
        }
        tree.nodes
            .insert(key, Node::new(NodeKind::File { bytes: Vec::new() }));
        tree.attach(&parent, &leaf);
        drop(tree);
        self.shared
            .queue_to(&parent, [RawWatchEvent::Created { name: leaf }]);
        Ok(Box::new(FakeWriter {
            shared: Arc::clone(&self.shared),
            path: abs_path(path),
        }))
    }

    fn read_link(&self, path: &Path) -> PlatformResult<PlatformLink> {
        record_call(&self.shared, PlatformOp::ReadLink, path, None);
        check_fault(&self.shared, PlatformOp::ReadLink, path)?;
        let tree = self.tree();
        let key = tree.resolve(path, false)?;
        let node = tree.nodes.get(&key).ok_or(PlatformError::NotFound)?;
        match &node.kind {
            NodeKind::Symlink { target, kind } => Ok(PlatformLink {
                target: target.clone(),
                kind: *kind,
            }),
            _ => Err(PlatformError::InvalidPath {
                reason: "not a symbolic link".to_owned(),
            }),
        }
    }

    fn replace_file(&self, temp: &Path, target: &Path) -> PlatformResult<()> {
        record_call(&self.shared, PlatformOp::ReplaceFile, target, None);
        check_fault(&self.shared, PlatformOp::ReplaceFile, target)?;
        let mut tree = self.tree_mut();
        let temp_key = tree.resolve(temp, false)?;
        let target_key = tree.resolve(target, false)?;
        let replacement = tree
            .nodes
            .get(&temp_key)
            .cloned()
            .ok_or(PlatformError::NotFound)?;
        match &replacement.kind {
            NodeKind::File { .. } => {}
            NodeKind::Dir { .. } => return Err(PlatformError::IsDirectory),
            NodeKind::Symlink { .. } | NodeKind::Special => {
                return Err(PlatformError::Unsupported {
                    operation: "replace_file with a non-regular temporary".to_owned(),
                });
            }
        }
        let (temp_parent, temp_leaf) = parent_and_name(&temp_key)?;
        let (target_parent, target_leaf) = parent_and_name(&target_key)?;
        if temp_parent != target_parent {
            return Err(PlatformError::InvalidPath {
                reason: "the temporary must share the target's directory".to_owned(),
            });
        }
        if tree.device(&temp_key) != tree.device(&target_key) {
            return Err(PlatformError::CrossDevice);
        }
        if temp_key == target_key {
            return Ok(());
        }
        if tree.nodes.get(&target_key).is_some_and(Node::is_dir) {
            return Err(PlatformError::IsDirectory);
        }
        // Replacing a link replaces the link itself, never its target.
        let existed = tree.nodes.remove(&target_key).is_some();
        tree.nodes.remove(&temp_key);
        tree.nodes.insert(target_key, replacement);
        tree.detach(&temp_parent, &temp_leaf);
        if !existed {
            tree.attach(&target_parent, &target_leaf);
        }
        drop(tree);

        let key = RenameKey(self.shared.next_key.fetch_add(1, Ordering::SeqCst));
        self.shared.queue_to(
            &target_parent,
            [
                RawWatchEvent::MovedFrom {
                    name: temp_leaf,
                    key,
                },
                RawWatchEvent::MovedTo {
                    name: target_leaf,
                    key,
                },
            ],
        );
        Ok(())
    }

    fn create_symlink(&self, link: &PlatformLink, path: &Path) -> PlatformResult<()> {
        record_call(&self.shared, PlatformOp::CreateSymlink, path, None);
        check_fault(&self.shared, PlatformOp::CreateSymlink, path)?;
        let mut tree = self.tree_mut();
        let (parent, leaf) = prepare_target(&tree, path)?;
        let key = parent.join(&leaf);
        if tree.nodes.contains_key(&key) {
            return Err(PlatformError::AlreadyExists);
        }
        tree.nodes.insert(
            key,
            Node::new(NodeKind::Symlink {
                target: link.target.clone(),
                kind: link.kind,
            }),
        );
        tree.attach(&parent, &leaf);
        drop(tree);
        self.shared
            .queue_to(&parent, [RawWatchEvent::Created { name: leaf }]);
        Ok(())
    }

    fn set_copied_meta(&self, source: &Path, copy: &Path) -> PlatformResult<()> {
        record_call(&self.shared, PlatformOp::SetCopiedMeta, copy, None);
        check_fault(&self.shared, PlatformOp::SetCopiedMeta, copy)?;
        let mut tree = self.tree_mut();
        let source_key = tree.resolve(source, false)?;
        let Some((readonly, hidden)) = tree
            .nodes
            .get(&source_key)
            .map(|node| (node.readonly, node.hidden))
        else {
            return Err(PlatformError::NotFound);
        };
        let copy_key = tree.resolve(copy, false)?;
        match tree.nodes.get_mut(&copy_key) {
            Some(node) => {
                node.readonly = readonly;
                node.hidden = hidden;
                Ok(())
            }
            None => Err(PlatformError::NotFound),
        }
    }

    fn remove_file(&self, path: &Path) -> PlatformResult<()> {
        record_call(&self.shared, PlatformOp::RemoveFile, path, None);
        check_fault(&self.shared, PlatformOp::RemoveFile, path)?;
        let mut tree = self.tree_mut();
        let key = tree.resolve(path, false)?;
        let Some(node) = tree.nodes.get(&key) else {
            return Err(PlatformError::NotFound);
        };
        if node.is_dir() {
            return Err(PlatformError::IsDirectory);
        }
        let (parent, name) = parent_and_name(&key)?;
        tree.detach(&parent, &name);
        tree.remove_subtree(&key);
        drop(tree);
        self.shared
            .queue_to(&parent, [RawWatchEvent::Removed { name }]);
        Ok(())
    }

    fn remove_dir(&self, path: &Path) -> PlatformResult<()> {
        record_call(&self.shared, PlatformOp::RemoveDir, path, None);
        check_fault(&self.shared, PlatformOp::RemoveDir, path)?;
        let mut tree = self.tree_mut();
        let key = tree.resolve(path, false)?;
        match tree.nodes.get(&key) {
            None => return Err(PlatformError::NotFound),
            Some(Node {
                kind: NodeKind::Dir { children },
                ..
            }) if children.is_empty() => {}
            Some(Node {
                kind: NodeKind::Dir { .. },
                ..
            }) => {
                return Err(PlatformError::Io {
                    kind: IoKind::Other,
                    message: "directory not empty".to_owned(),
                });
            }
            Some(_) => return Err(PlatformError::NotDirectory),
        }
        let (parent, name) = parent_and_name(&key)?;
        tree.detach(&parent, &name);
        tree.remove_subtree(&key);
        drop(tree);
        self.shared
            .queue_to(&parent, [RawWatchEvent::Removed { name }]);
        self.shared.queue_to_subtree(
            &key,
            [RawWatchEvent::WatchedGone {
                reason: GoneReason::Deleted,
            }],
        );
        Ok(())
    }

    fn trash(&self, path: &Path) -> PlatformResult<()> {
        record_call(&self.shared, PlatformOp::Trash, path, None);
        check_fault(&self.shared, PlatformOp::Trash, path)?;
        let absolute = abs_path(path);
        let mut tree = self.tree_mut();
        let key = tree.resolve(path, false)?;
        let Some(node) = tree.nodes.get(&key) else {
            return Err(PlatformError::NotFound);
        };
        let was_dir = node.is_dir();
        if matches!(
            root_kind_at(&tree, &key),
            Some(RootKind::Removable | RootKind::Network)
        ) {
            return Err(PlatformError::Unsupported {
                operation: "trash".to_owned(),
            });
        }
        let (parent, name) = parent_and_name(&key)?;
        tree.detach(&parent, &name);
        tree.remove_subtree(&key);
        drop(tree);
        lock(&self.shared.trashed).push(absolute);
        self.shared
            .queue_to(&parent, [RawWatchEvent::Removed { name }]);
        if was_dir {
            self.shared.queue_to_subtree(
                &key,
                [RawWatchEvent::WatchedGone {
                    reason: GoneReason::Deleted,
                }],
            );
        }
        Ok(())
    }

    /// The fake applies the portable rules plus a 255-byte limit on every
    /// host, so conflict naming has one answer everywhere.
    fn validate_name(&self, name: &OsStr) -> Result<(), NameRule> {
        record_call(
            &self.shared,
            PlatformOp::ValidateName,
            Path::new(name),
            None,
        );
        portable_rules(name)?;
        if name.as_encoded_bytes().len() > 255 {
            return Err(NameRule::TooLong);
        }
        Ok(())
    }
}

/// One platform watch handed out by [`FakePlatform::watch`].
struct FakeWatch {
    queue: Arc<FakeWatchQueue>,
    shared: Arc<FakeShared>,
}

impl PlatformWatch for FakeWatch {
    /// Returns queued events, or an empty vector after the timeout or a
    /// `wake()`, whichever comes first.
    ///
    /// Never waits while an event is queued, and returns within 50 ms of
    /// `wake()` because the waker signals the same condition variable.
    fn next_events(
        &mut self,
        max: usize,
        timeout: Option<Duration>,
    ) -> PlatformResult<Vec<RawWatchEvent>> {
        if max == 0 {
            return Ok(Vec::new());
        }
        // The fake is a reference implementation of the SPI, so it carries the
        // same rule as the real backends: a configured timeout is external
        // input and `Instant + Duration` must not panic on it.
        let started = Instant::now();
        let mut state = lock(&self.queue.state);
        loop {
            if !state.events.is_empty() {
                let take = max.min(state.events.len());
                let events: Vec<RawWatchEvent> = state.events.drain(..take).collect();
                if events
                    .iter()
                    .any(|event| matches!(event, RawWatchEvent::WatchedGone { .. }))
                {
                    // Requirement 2.19: after `WatchedGone`, nothing follows.
                    state.gone = true;
                }
                return Ok(events);
            }
            if state.gone || state.woken {
                state.woken = false;
                return Ok(Vec::new());
            }
            match timeout {
                Some(timeout) => {
                    let left = timeout.saturating_sub(started.elapsed());
                    if left.is_zero() {
                        return Ok(Vec::new());
                    }
                    let (next, _) = self
                        .queue
                        .changed
                        .wait_timeout(state, left)
                        .unwrap_or_else(PoisonError::into_inner);
                    state = next;
                }
                None => {
                    state = self
                        .queue
                        .changed
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            }
        }
    }

    fn waker(&self) -> Arc<dyn WatchWaker> {
        Arc::new(FakeWaker {
            queue: Arc::downgrade(&self.queue),
        })
    }
}

impl Drop for FakeWatch {
    fn drop(&mut self) {
        self.shared.open_watches.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Wakes one fake watch, and stays harmless after the watch is dropped.
struct FakeWaker {
    queue: Weak<FakeWatchQueue>,
}

impl WatchWaker for FakeWaker {
    fn wake(&self) {
        if let Some(queue) = self.queue.upgrade() {
            lock(&queue.state).woken = true;
            queue.changed.notify_all();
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
    readonly: Vec<PathBuf>,
    devices: Vec<PathBuf>,
    volumes: Vec<(PathBuf, PlatformDiskSpace)>,
    roots: Vec<PlatformRoot>,
    batch_sizes: Vec<usize>,
    with_metadata: bool,
    watch_queue_limit: Option<usize>,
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
            readonly: Vec::new(),
            devices: Vec::new(),
            volumes: Vec::new(),
            roots: Vec::new(),
            batch_sizes: Vec::new(),
            with_metadata: true,
            watch_queue_limit: None,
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
            Node::new(NodeKind::Symlink {
                target,
                kind: LinkKind::Unspecified,
            })
        });
        self
    }

    /// Adds a symlink whose kind is reported by `read_link`, creating missing
    /// parents. Use `LinkKind::Junction` to model a Windows junction.
    pub fn symlink_of_kind(
        mut self,
        path: impl AsRef<Path>,
        target: impl AsRef<Path>,
        kind: LinkKind,
    ) -> Self {
        let target = abs_path(target.as_ref());
        self.put(lexical_names(path.as_ref()).as_deref(), |_| {
            Node::new(NodeKind::Symlink { target, kind })
        });
        self
    }

    /// Adds a special file: a FIFO, socket, or device node. `lstat` reports
    /// [`EntryKind::Other`], and `open_read` refuses it.
    pub fn special(mut self, path: impl AsRef<Path>) -> Self {
        self.put(lexical_names(path.as_ref()).as_deref(), |_| {
            Node::new(NodeKind::Special)
        });
        self
    }

    /// Marks the entry at `path` read-only. When nothing exists there at
    /// [`build`](Self::build) time, an empty file is created.
    pub fn readonly(mut self, path: impl AsRef<Path>) -> Self {
        self.readonly.push(abs_path(path.as_ref()));
        self
    }

    /// Marks `path` and everything below it as a separate device, so a rename
    /// across the boundary returns [`PlatformError::CrossDevice`].
    ///
    /// Creates the directory when it is missing.
    pub fn device(mut self, path: impl AsRef<Path>) -> Self {
        if let Some(names) = lexical_names(path.as_ref()) {
            let key = key_of(&names);
            if !names.is_empty() {
                self.put(Some(&names), Self::dir_node);
                self.devices.push(key);
            }
        }
        self
    }

    /// Configures the capacity of the volume that holds `path`.
    ///
    /// The closest enclosing device marked by [`device`](Self::device) owns
    /// the volume; a path in the root tree configures device 0. `path` does
    /// not have to exist, and a path the fake cannot name is ignored. The
    /// last call for a volume wins. `available` is stored as given, even when
    /// it exceeds `total`, so tests can make the provider clamp it.
    pub fn volume(mut self, path: impl AsRef<Path>, total: u64, available: u64) -> Self {
        if let Some(names) = lexical_names(path.as_ref()) {
            let space = PlatformDiskSpace { total, available };
            self.volumes.push((key_of(&names), space));
        }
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

    /// Caps how many unread raw events one watch may hold.
    ///
    /// When a queued event makes the unread count exceed `n`, every unread
    /// event is replaced by exactly one [`RawWatchEvent::Overflow`], and events
    /// that arrive later queue after it. This mirrors the inotify queue.
    /// Without a call here, a watch never overflows.
    pub fn watch_queue_limit(mut self, n: usize) -> Self {
        self.watch_queue_limit = Some(n);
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
        for key in std::mem::take(&mut self.readonly) {
            self.mark_readonly(&key);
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
        let mut tree = Tree {
            nodes: self.nodes,
            roots,
            batch_sizes: self.batch_sizes,
            with_metadata: self.with_metadata,
            watch_queue_limit: self.watch_queue_limit,
            devices: self.devices,
            volumes: vec![DEFAULT_DISK_SPACE],
        };
        // Resolve each configured path against the finished device list, so
        // `volume` and `device` may be called in either order.
        let max_device = tree.devices.len();
        for (path, space) in self.volumes {
            let device = usize::try_from(tree.device(&path))
                .unwrap_or(max_device)
                .min(max_device);
            if tree.volumes.len() <= device {
                tree.volumes.resize(device + 1, DEFAULT_DISK_SPACE);
            }
            tree.volumes[device] = space;
        }
        FakePlatform {
            shared: Arc::new(FakeShared {
                tree: RwLock::new(tree),
                watches: Mutex::new(Vec::new()),
                next_key: AtomicU64::new(1),
                open_watches: AtomicUsize::new(0),
                faults: Mutex::new(Vec::new()),
                log: Mutex::new(Vec::new()),
                opened_for_read: Mutex::new(Vec::new()),
                trashed: Mutex::new(Vec::new()),
                hold: Mutex::new(None),
                writes: AtomicUsize::new(0),
            }),
        }
    }

    /// Creates the node at `key` as an empty file when absent and marks it
    /// read-only.
    fn mark_readonly(&mut self, key: &Path) {
        let names: Vec<OsString> = key
            .strip_prefix(root_path())
            .map(|rest| rest.iter().map(OsStr::to_owned).collect())
            .unwrap_or_default();
        if names.is_empty() {
            return;
        }
        if !self.nodes.contains_key(key) {
            self.put(Some(&names), |_| {
                Node::new(NodeKind::File { bytes: Vec::new() })
            });
        }
        if let Some(node) = self.nodes.get_mut(key) {
            node.readonly = true;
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

    // ---- operations ----

    fn fresh() -> FakePlatform {
        FakePlatform::builder()
            .dir("a")
            .file("a/f.txt", b"hello")
            .file("a/f2.txt", b"x")
            .symlink("a/l", "a/f.txt")
            .symlink("a/sym", "a/f.txt")
            .build()
    }

    #[test]
    fn create_dir_creates_one_directory_and_queues_created() {
        let fs = FakePlatform::builder().dir("a").build();
        let mut watch = watch_on(&fs, "a");
        ok(fs.create_dir(&p("a/new")));
        assert_eq!(ok(fs.lstat(&p("a/new"))).kind, EntryKind::Directory);
        assert_eq!(
            next_events(&mut watch, 8),
            [RawWatchEvent::Created { name: "new".into() }]
        );
    }

    #[test]
    fn create_dir_refuses_a_taken_name_and_a_missing_parent() {
        let fs = fresh();
        assert_eq!(
            err(fs.create_dir(&p("a/f.txt"))),
            PlatformError::AlreadyExists
        );
        assert_eq!(
            err(fs.create_dir(&p("a/l"))),
            PlatformError::AlreadyExists,
            "a dangling link counts as taken"
        );
        assert_eq!(
            err(fs.create_dir(&p("missing/new"))),
            PlatformError::NotFound
        );
        assert_eq!(
            err(fs.create_dir(&p("a/f.txt/new"))),
            PlatformError::NotDirectory
        );
    }

    #[test]
    fn create_new_writes_through_the_writer_and_queues_finish() {
        let fs = fresh();
        let mut watch = watch_on(&fs, "a");
        let mut writer = ok(fs.create_new(&p("a/new.txt")));
        ok(writer.write_chunk(b"abc"));
        ok(writer.write_chunk(b"de"));
        ok(writer.finish(true));
        assert_eq!(ok(fs.lstat(&p("a/new.txt"))).size, Some(5));
        let events = next_events(&mut watch, 8);
        assert_eq!(events.len(), 2, "{events:?}");
        assert_eq!(
            events[0],
            RawWatchEvent::Created {
                name: "new.txt".into()
            }
        );
        assert_eq!(
            events[1],
            RawWatchEvent::Modified {
                name: "new.txt".into()
            }
        );
        assert_eq!(
            err(fs.create_new(&p("a/f.txt"))),
            PlatformError::AlreadyExists
        );
        assert_eq!(err(fs.create_new(&p("missing/x"))), PlatformError::NotFound);
    }

    #[test]
    fn open_read_refuses_a_link_a_special_file_and_a_directory() {
        let fs = FakePlatform::builder()
            .dir("a")
            .file("a/f.txt", b"data")
            .symlink("a/l", "a/f.txt")
            .special("a/fifo")
            .build();
        assert!(fs.open_read(&p("a/f.txt")).is_ok());
        for refused in ["a/l", "a/fifo", "a"] {
            assert!(
                matches!(
                    fs.open_read(&p(refused)),
                    Err(PlatformError::Unsupported { .. })
                ),
                "{refused}"
            );
        }
        assert!(fs.opened_for_read().contains(&p("a/fifo")));
        assert_eq!(err(fs.open_read(&p("missing"))), PlatformError::NotFound);
    }

    #[test]
    fn read_link_reports_the_target_and_kind() {
        let fs = FakePlatform::builder()
            .dir("a")
            .file("a/f.txt", b"x")
            .symlink_of_kind("a/j", "a/f.txt", LinkKind::Junction)
            .build();
        assert_eq!(
            ok(fs.read_link(&p("a/j"))),
            PlatformLink {
                target: p("a/f.txt"),
                kind: LinkKind::Junction
            }
        );
        assert_eq!(
            err(fs.read_link(&p("a/f.txt"))),
            PlatformError::InvalidPath {
                reason: "not a symbolic link".to_owned()
            }
        );
        assert_eq!(err(fs.read_link(&p("missing"))), PlatformError::NotFound);
    }

    #[test]
    fn create_symlink_and_remove_file_never_touch_the_target() {
        let fs = FakePlatform::builder()
            .dir("a")
            .file("a/f.txt", b"x")
            .build();
        let link = PlatformLink {
            target: p("a/f.txt"),
            kind: LinkKind::File,
        };
        ok(fs.create_symlink(&link, &p("a/l")));
        assert_eq!(ok(fs.lstat(&p("a/l"))).kind, EntryKind::Symlink);
        assert_eq!(
            err(fs.create_symlink(&link, &p("a/l"))),
            PlatformError::AlreadyExists
        );
        ok(fs.remove_file(&p("a/l")));
        assert_eq!(ok(fs.lstat(&p("a/f.txt"))).size, Some(1));
        // A directory is not a file.
        assert_eq!(err(fs.remove_file(&p("a"))), PlatformError::IsDirectory);
    }

    #[test]
    fn remove_dir_refuses_a_non_empty_directory() {
        let fs = fresh();
        assert!(matches!(
            err(fs.remove_dir(&p("a"))),
            PlatformError::Io {
                kind: IoKind::Other,
                ..
            }
        ));
        ok(fs.create_dir(&p("a/empty")));
        ok(fs.remove_dir(&p("a/empty")));
        assert_eq!(fs.lstat(&p("a/empty")).err(), Some(PlatformError::NotFound));
    }

    #[test]
    fn set_copied_meta_copies_the_readonly_and_hidden_flags() {
        let fs = FakePlatform::builder()
            .dir("a")
            .file("a/src.txt", b"x")
            .readonly("a/src.txt")
            .hidden("a/src.txt")
            .file("a/copy.txt", b"x")
            .build();
        ok(fs.set_copied_meta(&p("a/src.txt"), &p("a/copy.txt")));
        let meta = ok(fs.lstat(&p("a/copy.txt")));
        assert!(meta.readonly);
        assert!(meta.hidden);
    }

    #[test]
    fn rename_moves_one_entry_and_queues_both_halves() {
        let fs = fresh();
        let mut watch = watch_on(&fs, "a");
        ok(fs.rename_noreplace(&p("a/f.txt"), &p("a/g.txt")));
        assert_eq!(fs.lstat(&p("a/f.txt")).err(), Some(PlatformError::NotFound));
        assert_eq!(ok(fs.lstat(&p("a/g.txt"))).size, Some(5));
        let events = next_events(&mut watch, 8);
        assert!(matches!(events[0], RawWatchEvent::MovedFrom { .. }));
        assert!(matches!(events[1], RawWatchEvent::MovedTo { .. }));
        assert_eq!(
            err(fs.rename_noreplace(&p("a/g.txt"), &p("a/f2.txt"))),
            PlatformError::AlreadyExists
        );
        assert_eq!(
            err(fs.rename_noreplace(&p("a/missing"), &p("a/x"))),
            PlatformError::NotFound
        );
    }

    #[test]
    fn a_rename_across_a_device_is_cross_device_before_the_target_check() {
        let fs = FakePlatform::builder()
            .dir("a")
            .device("other")
            .file("a/f.txt", b"x")
            .file("other/f.txt", b"taken")
            .build();
        assert_eq!(
            err(fs.rename_noreplace(&p("a/f.txt"), &p("other/f.txt"))),
            PlatformError::CrossDevice,
            "the device check comes before the existence check"
        );
        ok(fs.rename_noreplace(&p("a/f.txt"), &p("a/g.txt")));
    }

    #[test]
    fn trash_moves_the_entry_aside_and_records_it() {
        let fs = FakePlatform::builder()
            .dir("a")
            .file("a/f.txt", b"x")
            .symlink("a/l", "a/f.txt")
            .build();
        ok(fs.trash(&p("a/f.txt")));
        ok(fs.trash(&p("a/l")));
        assert_eq!(fs.trashed(), [p("a/f.txt"), p("a/l")]);
        assert_eq!(fs.lstat(&p("a/f.txt")).err(), Some(PlatformError::NotFound));
    }

    #[test]
    fn trash_refuses_a_removable_or_network_root() {
        let fs = FakePlatform::builder()
            .add_root("removable", None, RootKind::Removable)
            .add_root("network", None, RootKind::Network)
            .file("removable/f.txt", b"x")
            .file("network/f.txt", b"x")
            .build();
        for path in ["removable/f.txt", "network/f.txt"] {
            match err(fs.trash(&p(path))) {
                PlatformError::Unsupported { operation } => assert_eq!(operation, "trash"),
                other => panic!("{path}: expected Unsupported(trash), got {other:?}"),
            }
            assert_eq!(ok(fs.lstat(&p(path))).size, Some(1));
        }
        assert!(fs.trashed().is_empty());
    }

    /// Invokes one copy-side primitive on a fresh tree.
    fn invoke(op: PlatformOp, fs: &FakePlatform) -> PlatformResult<()> {
        match op {
            PlatformOp::CreateDir => fs.create_dir(&p("a/new")),
            PlatformOp::CreateNew => fs.create_new(&p("a/new.txt")).map(|_| ()),
            PlatformOp::OpenRead => fs.open_read(&p("a/f.txt")).map(|_| ()),
            PlatformOp::ReadChunk => {
                let mut reader = fs.open_read(&p("a/f.txt"))?;
                let mut buf = [0u8; 2];
                reader.read_chunk(&mut buf).map(|_| ())
            }
            PlatformOp::WriteChunk => {
                let mut writer = fs.create_new(&p("a/new.txt"))?;
                writer.write_chunk(b"x")
            }
            PlatformOp::FinishWrite => fs.create_new(&p("a/new.txt"))?.finish(false),
            PlatformOp::CreateSymlink => fs.create_symlink(
                &PlatformLink {
                    target: p("a/f.txt"),
                    kind: LinkKind::Unspecified,
                },
                &p("a/l2"),
            ),
            PlatformOp::ReadLink => fs.read_link(&p("a/sym")).map(|_| ()),
            PlatformOp::SetCopiedMeta => fs.set_copied_meta(&p("a/f.txt"), &p("a/f2.txt")),
            other => panic!("{other:?} is not a copy-side operation"),
        }
    }

    #[test]
    fn every_copy_op_can_be_failed_once_and_always() {
        for &op in Fault::COPY_OPS {
            let fs = fresh();
            fs.inject_fault(Fault::on(op));
            assert!(invoke(op, &fs).is_err(), "{op:?} must fail once");

            let fs = fresh();
            fs.inject_fault(Fault::on(op).always());
            assert!(invoke(op, &fs).is_err(), "{op:?} must fail every time");
            assert!(invoke(op, &fs).is_err(), "{op:?} must keep failing");

            // A fault under another prefix never fires.
            let fs = fresh();
            fs.inject_fault(Fault::on(op).under("elsewhere"));
            assert!(
                invoke(op, &fs).is_ok(),
                "{op:?} must not fire under another prefix"
            );
        }
    }

    #[test]
    fn a_fired_fault_changes_nothing() {
        let fs = fresh();
        fs.inject_fault(Fault::on(PlatformOp::CreateDir));
        assert!(fs.create_dir(&p("a/new")).is_err());
        assert_eq!(fs.lstat(&p("a/new")).err(), Some(PlatformError::NotFound));
        fs.clear_faults();
        ok(fs.create_dir(&p("a/new")));
    }

    #[test]
    fn skip_lets_the_first_calls_through() {
        let fs = fresh();
        fs.inject_fault(Fault::on(PlatformOp::CreateDir).after(2));
        ok(fs.create_dir(&p("a/one")));
        ok(fs.create_dir(&p("a/two")));
        assert!(fs.create_dir(&p("a/three")).is_err());
        ok(fs.create_dir(&p("a/four")));
    }

    #[test]
    fn hold_write_blocks_the_nth_write_until_released() {
        let fs = fresh();
        let gate = fs.hold_write(2);
        let writer = ok(fs.create_new(&p("a/new.txt")));
        let shared = fs.clone();
        let worker = std::thread::spawn(move || {
            let mut writer = writer;
            ok(writer.write_chunk(b"1"));
            let second = writer.write_chunk(b"2");
            let third = writer.write_chunk(b"3");
            drop(writer);
            (second, third, shared.call_count(&[PlatformOp::WriteChunk]))
        });
        assert!(gate.wait_for_waiter(Duration::from_secs(5)));
        gate.release();
        let (second, third, _) = worker.join().expect("the writer thread must finish");
        assert!(second.is_ok());
        assert!(third.is_ok());
        assert_eq!(fs.call_count(&[PlatformOp::WriteChunk]), 3);
    }

    #[test]
    fn the_fake_applies_the_portable_rules_and_a_byte_limit() {
        let fs = fresh();
        assert_eq!(fs.validate_name(OsStr::new("")), Err(NameRule::Empty));
        assert_eq!(
            fs.validate_name(OsStr::new("a/b")),
            Err(NameRule::Separator)
        );
        assert_eq!(
            fs.validate_name(OsStr::new(&"a".repeat(256))),
            Err(NameRule::TooLong)
        );
        assert_eq!(fs.validate_name(OsStr::new(&"a".repeat(255))), Ok(()));
        assert_eq!(fs.validate_name(OsStr::new("notes.txt")), Ok(()));
    }

    #[test]
    fn a_special_file_is_reported_as_other() {
        let fs = FakePlatform::builder().dir("a").special("a/fifo").build();
        assert_eq!(ok(fs.lstat(&p("a/fifo"))).kind, EntryKind::Other);
        assert_eq!(
            fs.open_dir(&p("a/fifo")).err(),
            Some(PlatformError::NotDirectory)
        );
    }

    // ---- shared state, scripted changes, watches ----

    /// Opens a watch on `dir` and returns it with the platform.
    fn watch_on(fs: &FakePlatform, dir: &str) -> Box<dyn PlatformWatch> {
        ok(fs.watch(&p(dir)))
    }

    /// Reads the next events, waiting briefly so a queued one is returned.
    fn next_events(watch: &mut Box<dyn PlatformWatch>, max: usize) -> Vec<RawWatchEvent> {
        ok(watch.next_events(max, Some(Duration::from_millis(50))))
    }

    #[test]
    fn clones_share_one_tree() {
        let first = FakePlatform::builder().dir("a").build();
        let second = first.clone();
        let watch = watch_on(&first, "a");
        second
            .apply(&FixtureChange::CreateFile {
                path: "a/x.txt".into(),
                bytes: b"x".to_vec(),
                hidden: false,
            })
            .expect("the clone applies the change");
        assert_eq!(ok(first.lstat(&p("a/x.txt"))).size, Some(1));
        let _ = watch;
    }

    #[test]
    fn a_created_file_reaches_the_watch_with_its_hidden_flag() {
        let fs = FakePlatform::builder().dir("a").build();
        let mut watch = watch_on(&fs, "a");
        fs.apply(&FixtureChange::CreateFile {
            path: "a/.h".into(),
            bytes: b"h".to_vec(),
            hidden: true,
        })
        .expect("create");
        assert_eq!(
            next_events(&mut watch, 8),
            [RawWatchEvent::Created { name: ".h".into() }]
        );
        assert!(ok(fs.lstat(&p("a/.h"))).hidden);
    }

    #[test]
    fn create_dir_and_write_queue_created_and_modified() {
        let fs = FakePlatform::builder().dir("a").build();
        let mut parent = watch_on(&fs, "a");
        fs.apply(&FixtureChange::CreateDir {
            path: "a/sub".into(),
        })
        .expect("create dir");
        assert_eq!(
            next_events(&mut parent, 8),
            [RawWatchEvent::Created { name: "sub".into() }]
        );

        // A watch on the new directory sees the file created and written
        // inside it; its parent does not.
        let mut inner = watch_on(&fs, "a/sub");
        fs.apply(&FixtureChange::CreateFile {
            path: "a/sub/f.txt".into(),
            bytes: b"f".to_vec(),
            hidden: false,
        })
        .expect("create file");
        fs.apply(&FixtureChange::Write {
            path: "a/sub/f.txt".into(),
            bytes: b"g".to_vec(),
        })
        .expect("write");
        assert_eq!(
            next_events(&mut inner, 8),
            [
                RawWatchEvent::Created {
                    name: "f.txt".into()
                },
                RawWatchEvent::Modified {
                    name: "f.txt".into()
                },
            ]
        );
        assert!(next_events(&mut parent, 8).is_empty());
    }

    #[test]
    fn write_queues_modified_for_the_parent_watch() {
        let fs = FakePlatform::builder().file("a/f.txt", b"1").build();
        let mut watch = watch_on(&fs, "a");
        fs.apply(&FixtureChange::Write {
            path: "a/f.txt".into(),
            bytes: b"2".to_vec(),
        })
        .expect("write");
        assert_eq!(
            next_events(&mut watch, 8),
            [RawWatchEvent::Modified {
                name: "f.txt".into()
            }]
        );
        assert_eq!(ok(fs.lstat(&p("a/f.txt"))).size, Some(1));
    }

    #[test]
    fn removing_a_directory_queues_removed_and_watched_gone() {
        let fs = FakePlatform::builder().file("a/sub/f.txt", b"f").build();
        let mut parent = watch_on(&fs, "a");
        let mut inner = watch_on(&fs, "a/sub");
        fs.apply(&FixtureChange::Remove {
            path: "a/sub".into(),
        })
        .expect("remove");
        assert_eq!(
            next_events(&mut parent, 8),
            [RawWatchEvent::Removed { name: "sub".into() }]
        );
        assert_eq!(
            next_events(&mut inner, 8),
            [RawWatchEvent::WatchedGone {
                reason: GoneReason::Deleted
            }]
        );
        assert_eq!(
            fs.lstat(&p("a/sub/f.txt")).err(),
            Some(PlatformError::NotFound)
        );
    }

    #[test]
    fn a_rename_queues_both_halves_with_one_key() {
        let fs = FakePlatform::builder().file("a/old.txt", b"x").build();
        let mut watch = watch_on(&fs, "a");
        fs.apply(&FixtureChange::Rename {
            from: "a/old.txt".into(),
            to: "a/new.txt".into(),
        })
        .expect("rename");
        let events = next_events(&mut watch, 8);
        assert_eq!(events.len(), 2);
        let (
            RawWatchEvent::MovedFrom { name: from, key: a },
            RawWatchEvent::MovedTo { name: to, key: b },
        ) = (&events[0], &events[1])
        else {
            panic!("expected a rename pair, got {events:?}");
        };
        assert_eq!(from, "old.txt");
        assert_eq!(to, "new.txt");
        assert_eq!(a, b);
    }

    #[test]
    fn a_rename_over_an_existing_name_queues_no_removal() {
        let fs = FakePlatform::builder()
            .file("a/old.txt", b"x")
            .file("a/target.txt", b"y")
            .build();
        let mut watch = watch_on(&fs, "a");
        fs.apply(&FixtureChange::Rename {
            from: "a/old.txt".into(),
            to: "a/target.txt".into(),
        })
        .expect("rename over");
        let events = next_events(&mut watch, 8);
        assert_eq!(events.len(), 2, "{events:?}");
        assert!(matches!(events[0], RawWatchEvent::MovedFrom { .. }));
        assert!(matches!(events[1], RawWatchEvent::MovedTo { .. }));
        assert_eq!(ok(fs.lstat(&p("a/target.txt"))).size, Some(1));
    }

    #[test]
    fn a_cross_directory_rename_splits_its_halves() {
        let fs = FakePlatform::builder()
            .dir("a")
            .dir("b")
            .file("a/f.txt", b"x")
            .build();
        let mut from = watch_on(&fs, "a");
        let mut to = watch_on(&fs, "b");
        fs.apply(&FixtureChange::Rename {
            from: "a/f.txt".into(),
            to: "b/f.txt".into(),
        })
        .expect("rename");
        assert!(matches!(
            next_events(&mut from, 8).as_slice(),
            [RawWatchEvent::MovedFrom { .. }]
        ));
        assert!(matches!(
            next_events(&mut to, 8).as_slice(),
            [RawWatchEvent::MovedTo { .. }]
        ));
    }

    #[test]
    fn renaming_a_watched_directory_ends_its_watch() {
        let fs = FakePlatform::builder().file("a/sub/f.txt", b"f").build();
        let mut inner = watch_on(&fs, "a/sub");
        fs.apply(&FixtureChange::Rename {
            from: "a/sub".into(),
            to: "a/renamed".into(),
        })
        .expect("rename");
        assert_eq!(
            next_events(&mut inner, 8),
            [RawWatchEvent::WatchedGone {
                reason: GoneReason::Moved
            }]
        );
    }

    #[test]
    fn inject_appends_in_order_without_touching_the_tree() {
        let fs = FakePlatform::builder().dir("a").build();
        let mut watch = watch_on(&fs, "a");
        fs.inject(
            "a",
            [
                RawWatchEvent::Modified { name: "x".into() },
                RawWatchEvent::Removed { name: "y".into() },
            ],
        );
        assert_eq!(
            next_events(&mut watch, 1),
            [RawWatchEvent::Modified { name: "x".into() }]
        );
        assert_eq!(
            next_events(&mut watch, 8),
            [RawWatchEvent::Removed { name: "y".into() }]
        );
        assert_eq!(fs.lstat(&p("a/x")).err(), Some(PlatformError::NotFound));
    }

    #[test]
    fn open_watches_counts_live_watches() {
        let fs = FakePlatform::builder().dir("a").build();
        assert_eq!(fs.open_watches(), 0);
        let first = watch_on(&fs, "a");
        let second = watch_on(&fs, "a");
        assert_eq!(fs.open_watches(), 2);
        drop(first);
        assert_eq!(fs.open_watches(), 1);
        drop(second);
        assert_eq!(fs.open_watches(), 0);
    }

    #[test]
    fn watch_queue_limit_collapses_unread_events_to_one_overflow() {
        let fs = FakePlatform::builder()
            .dir("a")
            .watch_queue_limit(2)
            .build();
        let mut watch = watch_on(&fs, "a");
        // Two events fit the limit; the third makes it overflow, replacing
        // every unread event with exactly one `Overflow`.
        for name in ["a", "b", "c"] {
            fs.inject("a", [RawWatchEvent::Created { name: name.into() }]);
        }
        assert_eq!(next_events(&mut watch, 8), [RawWatchEvent::Overflow]);
        // Events queued after the overflow arrive after it.
        for name in ["d", "e"] {
            fs.inject("a", [RawWatchEvent::Created { name: name.into() }]);
        }
        assert_eq!(
            next_events(&mut watch, 8),
            [
                RawWatchEvent::Created { name: "d".into() },
                RawWatchEvent::Created { name: "e".into() },
            ]
        );
    }

    #[test]
    fn a_rejected_change_leaves_the_tree_and_queues_untouched() {
        let fs = FakePlatform::builder().file("a/f.txt", b"x").build();
        let mut watch = watch_on(&fs, "a");
        for change in [
            FixtureChange::CreateFile {
                path: "missing/f.txt".into(),
                bytes: b"x".to_vec(),
                hidden: false,
            },
            FixtureChange::Write {
                path: "a/gone.txt".into(),
                bytes: b"x".to_vec(),
            },
            FixtureChange::Remove {
                path: "a/gone.txt".into(),
            },
            FixtureChange::Rename {
                from: "a/gone.txt".into(),
                to: "a/other.txt".into(),
            },
        ] {
            assert!(fs.apply(&change).is_err(), "{change:?} must be rejected");
        }
        assert!(next_events(&mut watch, 8).is_empty());
        assert_eq!(ok(fs.lstat(&p("a/f.txt"))).size, Some(1));
        assert_eq!(
            fs.lstat(&p("a/gone.txt")).err(),
            Some(PlatformError::NotFound)
        );
    }

    #[test]
    fn an_event_wakes_a_blocked_next_events_within_fifty_milliseconds() {
        let fs = FakePlatform::builder().dir("a").build();
        let mut watch = watch_on(&fs, "a");
        let shared = fs.clone();
        let worker = std::thread::spawn(move || {
            let started = std::time::Instant::now();
            let events = ok(watch.next_events(8, None));
            (started.elapsed(), events)
        });
        std::thread::sleep(Duration::from_millis(50));
        shared.inject("a", [RawWatchEvent::Created { name: "x".into() }]);
        let (elapsed, events) = worker.join().expect("the worker did not panic");
        assert_eq!(events.len(), 1);
        assert!(
            elapsed < Duration::from_millis(500),
            "next_events took {elapsed:?}"
        );
    }

    #[test]
    fn wake_returns_a_blocked_next_events_within_fifty_milliseconds() {
        let fs = FakePlatform::builder().dir("a").build();
        let watch = watch_on(&fs, "a");
        let waker = watch.waker();
        let handle = std::thread::spawn(move || {
            let started = std::time::Instant::now();
            let mut watch = watch;
            let events = ok(watch.next_events(8, None));
            (started.elapsed(), events)
        });
        std::thread::sleep(Duration::from_millis(50));
        let started = std::time::Instant::now();
        waker.wake();
        let (elapsed, events) = handle.join().expect("the worker did not panic");
        assert!(events.is_empty());
        assert!(
            elapsed < Duration::from_millis(500) && started.elapsed() < Duration::from_millis(500),
            "wake took {elapsed:?}"
        );
    }

    #[test]
    fn a_poisoned_lock_is_recovered() {
        let fs = FakePlatform::builder().dir("a").build();
        let other = fs.clone();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = other.shared.tree.write().expect("clean lock");
            panic!("poison the tree lock on purpose");
        }));
        // The panic happened while the write lock was held.
        assert_eq!(ok(fs.lstat(&p("a"))).kind, EntryKind::Directory);
        assert_eq!(fs.open_watches(), 0);
        fs.apply(&FixtureChange::CreateDir { path: "a/b".into() })
            .expect("apply still works");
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
    fn disk_space_reports_the_volume_that_holds_the_path() {
        let fs = FakePlatform::builder()
            .file("a/x.txt", b"x")
            .symlink("a/l", "a/x.txt")
            .device("other")
            .file("other/child", b"y")
            .volume("a/x.txt", 1_000, 400)
            .volume("other", 2_000, 1_500)
            .build();

        let root = PlatformDiskSpace {
            total: 1_000,
            available: 400,
        };
        let other = PlatformDiskSpace {
            total: 2_000,
            available: 1_500,
        };
        assert_eq!(ok(fs.disk_space(&FakePlatform::root())), root);
        assert_eq!(ok(fs.disk_space(&p("a"))), root);
        assert_eq!(ok(fs.disk_space(&p("a/x.txt"))), root);
        assert_eq!(
            ok(fs.disk_space(&p("a/l"))),
            root,
            "a link follows its target"
        );
        assert_eq!(ok(fs.disk_space(&p("other"))), other);
        assert_eq!(ok(fs.disk_space(&p("other/child"))), other);
    }

    #[test]
    fn disk_space_passes_through_an_available_above_total_and_missing_paths() {
        let fs = FakePlatform::builder()
            .dir("a")
            .volume("a", 1_000, 5_000)
            .build();
        assert_eq!(
            ok(fs.disk_space(&p("a"))),
            PlatformDiskSpace {
                total: 1_000,
                available: 5_000,
            },
            "the provider, not the platform, clamps the free figure"
        );
        assert_eq!(err(fs.disk_space(&p("missing"))), PlatformError::NotFound);
        assert_eq!(
            err(fs.disk_space(Path::new("relative"))),
            PlatformError::InvalidPath {
                reason: "path is not absolute: relative".to_owned(),
            }
        );
    }

    #[test]
    fn disk_space_defaults_for_an_unconfigured_volume() {
        let fs = FakePlatform::builder().device("other").build();
        assert_eq!(ok(fs.disk_space(&p("other"))), DEFAULT_DISK_SPACE);
        const { assert!(DEFAULT_DISK_SPACE.available <= DEFAULT_DISK_SPACE.total) };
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
