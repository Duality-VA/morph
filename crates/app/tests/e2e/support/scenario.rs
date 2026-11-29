//! The scenario harness of the end-to-end suite.
//!
//! Every scenario runs twice: once over the Fake_Provider, wrapped in the
//! Recording_Vfs, and once over a real temporary directory (Requirement 26.2).
//! Both use a temporary Config_Directory. A scenario that needs an OS feature
//! the real directory cannot express skips that variant with a reason
//! (Requirement 26.14); every assertion sorts its names first
//! (Requirement 26.13).

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use engine_core::{
    DirectoryPage, Entry, FileReadResult, ListOptions, OperationHandle, OperationRequest,
    ProviderId, ReadOptions, Result, Root, RootId, RootKind, Vfs, VfsPath, WatchHandle,
    WatchOptions,
};
use engine_fs_local::testing::{FakePlatform, FixtureChange, apply_on_disk};
use morph::message::Msg;
use tempfile::TempDir;
use view_host::FrameMessage;
use view_host::frame::keymap::{KeyChord, KeyName, Mods};
use view_model::action::{Action, SessionId as StoreSessionId};

use super::driver::HeadlessDriver;
use super::{fixtures, store_id};

/// A file or folder of a scenario tree, relative to the provider root.
enum Node {
    Dir(String),
    File(String, Vec<u8>),
    Hidden(String, Vec<u8>),
}

/// A directory tree described once and materialised for both providers.
///
/// Every scenario tree holds a `home` folder, which is the Shell's startup
/// Location on the Fake_Provider and the folder a real scenario opens.
pub struct Tree {
    nodes: Vec<Node>,
}

impl Tree {
    /// An empty tree.
    #[must_use]
    pub fn new() -> Self {
        Self { nodes: Vec::new() }
    }

    /// Adds a folder.
    #[must_use]
    pub fn dir(mut self, path: &str) -> Self {
        self.nodes.push(Node::Dir(path.to_owned()));
        self
    }

    /// Adds a visible file.
    #[must_use]
    pub fn file(mut self, path: &str, bytes: &[u8]) -> Self {
        self.nodes.push(Node::File(path.to_owned(), bytes.to_vec()));
        self
    }

    /// Adds a file the platform reports as hidden. The name must start with a
    /// dot, which is what Linux needs and what the disk helper accepts.
    #[must_use]
    pub fn hidden(mut self, path: &str, bytes: &[u8]) -> Self {
        self.nodes
            .push(Node::Hidden(path.to_owned(), bytes.to_vec()));
        self
    }
}

impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}

/// One scenario's Shell over one provider.
pub struct Scenario {
    driver: HeadlessDriver,
    root: VfsPath,
    directory: Option<TempDir>,
    label: &'static str,
}

impl Scenario {
    /// A Shell over the Fake_Provider, which reports `home` as the Home root so
    /// startup lands there.
    #[must_use]
    pub fn fake(tree: &Tree, plugin_dirs: Vec<PathBuf>) -> Self {
        let mut builder = FakePlatform::builder();
        for node in &tree.nodes {
            builder = match node {
                Node::Dir(path) => builder.dir(path),
                Node::File(path, bytes) => builder.file(path, bytes),
                Node::Hidden(path, bytes) => builder.file(path, bytes).hidden(path),
            };
        }
        let platform = builder.add_root("home", None, RootKind::Home).build();
        let mut driver =
            HeadlessDriver::over_platform(platform, plugin_dirs).expect("a Fake_Provider driver");
        driver.boot();

        let root = VfsPath::new(
            ProviderId::new(morph::engine::PROVIDER_ID),
            FakePlatform::path("home"),
        )
        .expect("an absolute Fake_Provider path");

        Self {
            driver,
            root,
            directory: None,
            label: "fake",
        }
    }

    /// A Shell over a real temporary directory. The provider reports the tree's
    /// `home` as the only Home root, so startup lands on the fixture exactly as
    /// it does on the Fake_Provider; every other call is the real local engine.
    #[must_use]
    pub fn real(tree: &Tree, plugin_dirs: Vec<PathBuf>) -> Self {
        let directory = TempDir::new().expect("a temporary directory");
        materialise(directory.path(), tree);
        let root = VfsPath::new(
            ProviderId::new(morph::engine::PROVIDER_ID),
            directory.path().join("home"),
        )
        .expect("an absolute path under the temporary directory");
        let vfs: std::sync::Arc<dyn Vfs> =
            std::sync::Arc::new(FixedRoots::new(morph::engine::local_vfs(), root.clone()));
        let mut driver = HeadlessDriver::over_vfs(vfs, plugin_dirs).expect("a local driver");
        driver.boot();

        Self {
            driver,
            root,
            directory: Some(directory),
            label: "real",
        }
    }

    /// Runs `scenario` against both providers (Requirement 26.2).
    pub fn run(tree: Tree, plugin_dirs: Vec<PathBuf>, mut scenario: impl FnMut(&mut Scenario)) {
        scenario(&mut Self::fake(&tree, plugin_dirs.clone()));
        scenario(&mut Self::real(&tree, plugin_dirs));
    }

    /// The provider under test, for assertion messages.
    #[must_use]
    pub fn provider(&self) -> &'static str {
        self.label
    }

    /// Whether this is the real-directory variant.
    #[must_use]
    pub fn is_real(&self) -> bool {
        self.directory.is_some()
    }

    /// The scenario tree's root folder, the `home` the Shell opened.
    #[must_use]
    pub fn root(&self) -> &VfsPath {
        &self.root
    }

    /// A path relative to the scenario root.
    ///
    /// # Panics
    ///
    /// Panics when `relative` escapes the root, which is a test bug.
    #[must_use]
    pub fn path(&self, relative: &str) -> VfsPath {
        self.root.join(relative).expect("a path under the root")
    }

    /// The Shell, for reads and `wait_until`.
    #[must_use]
    pub fn driver(&self) -> &HeadlessDriver {
        &self.driver
    }

    /// The Shell, for messages and messages the harness does not wrap.
    pub fn driver_mut(&mut self) -> &mut HeadlessDriver {
        &mut self.driver
    }

    /// Skips this provider's variant with a reason (Requirement 26.14).
    ///
    /// Returns `true`, so a scenario writes `if scenario.skip(..) { return; }`.
    /// No scenario skips this way today: the OS-gated variants are omitted
    /// from their test instead.
    #[allow(dead_code)]
    #[must_use]
    pub fn skip(&self, reason: &str) -> bool {
        println!("skipped ({}): {reason}", self.label);
        true
    }

    /// The visible entry names, sorted (Requirement 26.13).
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        sorted(
            self.driver
                .state()
                .store
                .entries()
                .iter()
                .map(|entry| entry.name.clone())
                .collect(),
        )
    }

    /// Every listed display name, hidden entries included, sorted.
    #[must_use]
    pub fn listed_names(&self) -> Vec<String> {
        sorted(
            self.driver
                .state()
                .entries
                .location
                .iter()
                .map(|(_, entry)| entry.display_name.clone())
                .collect(),
        )
    }

    /// Waits until the store holds an entry with this display name.
    pub fn wait_for_name(&mut self, name: &str) {
        self.driver
            .wait_until(|state| state.store.entries().iter().any(|entry| entry.name == name));
    }

    /// Waits until the active view rendered a Template_Node, so a test can
    /// select through the view.
    pub fn wait_for_template(&mut self) {
        self.driver.wait_until(|state| state.template.is_some());
    }

    /// Waits until the Shell's entry list no longer holds this display name.
    pub fn wait_until_gone(&mut self, name: &str) {
        let name = name.to_owned();
        self.driver.wait_until(move |state| {
            state
                .entries
                .location
                .iter()
                .all(|(_, entry)| entry.display_name != name)
        });
    }

    /// The store's Session_Id of the entry with this display name.
    ///
    /// # Panics
    ///
    /// Panics when the entry is not visible.
    #[must_use]
    pub fn id(&self, name: &str) -> StoreSessionId {
        store_id(&self.driver, name).unwrap_or_else(|| panic!("no visible entry named {name}"))
    }

    /// Applies one change from outside Morph, the way another program would.
    ///
    /// # Panics
    ///
    /// Panics when the change is invalid for the tree.
    pub fn apply(&self, change: &FixtureChange) {
        match &self.directory {
            None => self.driver.apply(change),
            Some(directory) => apply_on_disk(directory.path(), change)
                .unwrap_or_else(|error| panic!("the fixture change failed: {error}")),
        }
    }

    /// Whether `relative` exists under the scenario root.
    ///
    /// Only the real variant can look past the Shell's model; the fake variant
    /// asserts on the store instead.
    #[must_use]
    pub fn exists(&self, relative: &str) -> bool {
        match &self.directory {
            None => panic!("the fake variant asserts on the model, not the disk"),
            Some(directory) => directory.path().join("home").join(relative).exists(),
        }
    }

    /// The whole scenario ends with no engine call on the driving thread
    /// (Requirement 25.2).
    pub fn assert_vfs_idle(&self) {
        self.driver.assert_vfs_idle_on_driving_thread();
    }

    /// Selects exactly the entries with these display names.
    pub fn select(&mut self, names: &[&str]) {
        let ids: Vec<StoreSessionId> = names.iter().map(|name| self.id(name)).collect();
        let commands = morph::update::deliver_action(self.driver.state_mut(), Action::select(ids));
        self.driver.run_commands(commands);
    }
}

/// Sorts names before an assertion, so no test depends on the provider's
/// enumeration order (Requirement 26.13).
#[must_use]
pub fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names
}

/// Runs `scenario` over the Fake_Provider only. The Trash scenario uses it for
/// its always-on in-memory variant.
pub fn run_fake(tree: Tree, plugin_dirs: Vec<PathBuf>, scenario: impl FnOnce(&mut Scenario)) {
    let mut fake = Scenario::fake(&tree, plugin_dirs);
    scenario(&mut fake);
}

/// Runs `scenario` over a real temporary directory only.
pub fn run_real(tree: Tree, plugin_dirs: Vec<PathBuf>, scenario: impl FnOnce(&mut Scenario)) {
    let mut real = Scenario::real(&tree, plugin_dirs);
    scenario(&mut real);
}

/// Writes `tree` under `root` with `std::fs`, hidden files through
/// `apply_on_disk` so they carry the platform's hidden bit.
fn materialise(root: &Path, tree: &Tree) {
    for node in &tree.nodes {
        match node {
            Node::Dir(path) => {
                std::fs::create_dir_all(root.join(path)).expect("a fixture directory");
            }
            Node::File(path, bytes) => {
                if let Some(parent) = Path::new(path).parent() {
                    std::fs::create_dir_all(root.join(parent)).expect("a fixture directory");
                }
                apply_on_disk(
                    root,
                    &FixtureChange::CreateFile {
                        path: PathBuf::from(path),
                        bytes: bytes.clone(),
                        hidden: false,
                    },
                )
                .expect("a fixture file");
            }
            Node::Hidden(path, bytes) => {
                if let Some(parent) = Path::new(path).parent() {
                    std::fs::create_dir_all(root.join(parent)).expect("a fixture directory");
                }
                apply_on_disk(
                    root,
                    &FixtureChange::CreateFile {
                        path: PathBuf::from(path),
                        bytes: bytes.clone(),
                        hidden: true,
                    },
                )
                .expect("a hidden fixture file");
            }
        }
    }
}

/// Sends a chord the way a TextWins binding arrives.
pub fn text_chord(scenario: &mut Scenario, key: KeyName, mods: Mods) {
    scenario
        .driver_mut()
        .send(Msg::Frame(FrameMessage::TextFocusResolved {
            chord: KeyChord { key, mods },
            focused: false,
        }));
}

/// Sends a chord through the general key message, for the `Fires` bindings
/// such as Ctrl+Shift+N.
pub fn key_chord(scenario: &mut Scenario, key: KeyName, mods: Mods) {
    scenario.driver_mut().send(Msg::Frame(FrameMessage::Key {
        chord: KeyChord { key, mods },
        repeat: false,
        captured: false,
    }));
}

/// Sends a chord with Ctrl held.
pub fn ctrl(scenario: &mut Scenario, key: char) {
    text_chord(
        scenario,
        KeyName::Char(key),
        Mods {
            ctrl: true,
            ..Mods::default()
        },
    );
}

/// The plugin root of the `tree` Fixture_Plugin.
#[must_use]
pub fn tree_plugin() -> Vec<PathBuf> {
    vec![fixtures::tree_root()]
}

/// A real engine whose `roots()` reports the scenario's `home` as the only
/// Home root, so the real-directory variant starts exactly where the fake one
/// does. Every other call reaches the real provider unchanged.
struct FixedRoots<V: Vfs + ?Sized> {
    inner: std::sync::Arc<V>,
    root: VfsPath,
}

impl<V: Vfs + ?Sized> FixedRoots<V> {
    fn new(inner: std::sync::Arc<V>, root: VfsPath) -> Self {
        Self { inner, root }
    }
}

#[async_trait]
impl<V: Vfs + ?Sized> Vfs for FixedRoots<V> {
    fn provider_id(&self) -> &ProviderId {
        self.inner.provider_id()
    }

    async fn roots(&self) -> Result<Vec<Root>> {
        Ok(vec![Root {
            id: RootId::new(self.root.display()),
            display_name: "Home".to_owned(),
            path: self.root.clone(),
            kind: RootKind::Home,
        }])
    }

    async fn list(&self, path: &VfsPath, options: ListOptions) -> Result<DirectoryPage> {
        self.inner.list(path, options).await
    }

    async fn stat(&self, path: &VfsPath) -> Result<Entry> {
        self.inner.stat(path).await
    }

    async fn read(&self, path: &VfsPath, options: ReadOptions) -> Result<FileReadResult> {
        self.inner.read(path, options).await
    }

    async fn watch(&self, path: &VfsPath, options: WatchOptions) -> Result<WatchHandle> {
        self.inner.watch(path, options).await
    }

    async fn create_dir(&self, parent: &VfsPath, name: &str) -> Result<Entry> {
        self.inner.create_dir(parent, name).await
    }

    async fn rename(&self, path: &VfsPath, new_name: &str) -> Result<Entry> {
        self.inner.rename(path, new_name).await
    }

    async fn start(&self, request: OperationRequest) -> Result<OperationHandle> {
        self.inner.start(request).await
    }
}
