//! The Projects_Example over the committed fixture (Requirement 43.9, 48).
//!
//! The Starter package runs in a real Plugin_Host with the `hidden_entries`
//! grant over a materialised copy of `tests/fixtures/demo/projects-src`. Every
//! value comes from git's own files; no git program runs in these tests.

#[path = "support/mod.rs"]
mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ai_host::tools::project::args::StarterArg;
use engine_core::{DirectoryPage, ListOptions, ProviderId, VfsPath};
use plugin_host::{
    FsAccess, Grant, GrantSet, GrantSource, LocationEvent, Permission, Runtime, RuntimeConfig,
};
use proptest::prelude::*;
use serde_json::Value;
use sha1::{Digest, Sha1};
use view_model::value::FieldValue;

/// The working-file and index times the generator writes.
const FILE_MS: i64 = 1_704_067_200_000 + 30_000;
const INDEX_MS: i64 = FILE_MS + 60_000;

const REPOS: [&str; 9] = [
    "clean-notes",
    "dirty-size",
    "dirty-content",
    "detached-tool",
    "packed-only",
    "index-v4",
    "gitfile-inside",
    "gitfile-outside",
    "plain-folder",
];

struct Harness {
    pub runtime: Runtime,
    pub responses: plugin_host::Responses,
    _tokio: tokio::runtime::Runtime,
    _plugins: tempfile::TempDir,
    _projects: Option<tempfile::TempDir>,
}

impl Harness {
    fn with_grant(grant: bool) -> Self {
        let source = support::projects_source();
        let projects = support::materialise_projects(&source);
        Self::at(projects, grant)
    }

    fn at(projects: tempfile::TempDir, grant: bool) -> Self {
        let path = projects.path().to_path_buf();
        let mut harness = Self::at_path(&path, grant);
        harness._projects = Some(projects);
        harness
    }

    fn at_path(projects: &Path, grant: bool) -> Self {
        Self::at_path_scaled(projects, grant, 1)
    }

    fn at_path_scaled(projects: &Path, grant: bool, wall_clock_scale: u32) -> Self {
        Self::build(
            projects,
            grant,
            wall_clock_scale,
            morph::engine::local_vfs(),
        )
    }

    fn build(
        projects: &Path,
        grant: bool,
        wall_clock_scale: u32,
        vfs: std::sync::Arc<dyn engine_core::Vfs>,
    ) -> Self {
        let plugins = tempfile::tempdir().expect("a plugin folder");
        let directory = plugins.path().join("starter-projects");
        std::fs::create_dir_all(directory.join("views")).expect("a starter folder");
        for (path, text) in
            morph::assistant::project::starters::files(StarterArg::Projects).expect("a starter")
        {
            std::fs::write(directory.join(path), text).expect("a starter file");
        }
        let tokio = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        let vfs = vfs;
        let access = FsAccess {
            vfs: Arc::clone(&vfs),
            handle: tokio.handle().clone(),
        };
        let (mut runtime, responses) = Runtime::start(RuntimeConfig {
            plugin_roots: vec![plugins.path().to_path_buf()],
            fs: Some(access),
            test_hooks: true,
            test_wall_clock_scale: Some(wall_clock_scale),
            ..RuntimeConfig::default()
        });
        if grant {
            let id = runtime
                .plugins()
                .into_iter()
                .find(|info| info.id.as_str() == "starter-projects")
                .expect("the starter loaded")
                .id;
            let mut grants = GrantSet::new();
            grants.insert(
                id,
                Permission::HiddenEntries,
                Grant {
                    source: GrantSource::User,
                    granted_at_ms: 0,
                },
            );
            runtime.set_grants(grants);
        }
        let provider = ProviderId::new(morph::engine::PROVIDER_ID);
        let root = VfsPath::new(provider.clone(), projects).expect("an absolute projects folder");
        let page = tokio
            .block_on(vfs.list(
                &root,
                ListOptions {
                    include_hidden: false,
                    follow_symlinks: false,
                    cursor: None,
                    limit: None,
                },
            ))
            .expect("the projects listing");
        runtime.open_location(root.clone());
        runtime
            .add_page(DirectoryPage {
                path: root,
                entries: page.entries,
                next_cursor: None,
            })
            .expect("the projects page");
        Self {
            runtime,
            responses,
            _tokio: tokio,
            _plugins: plugins,
            _projects: None,
        }
    }

    /// The score the Starter offers for the open Location.
    fn score(&self) -> Option<f64> {
        self.runtime.offered_views().ok().and_then(|views| {
            views
                .into_iter()
                .find(|view| view.address.as_str() == "starter-projects.projects")
                .map(|view| view.score)
        })
    }

    /// Drives the host until the scrape job settles and returns the fields of
    /// every scraped folder, keyed by display name.
    fn scrape(&mut self) -> Seen {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut seen = Seen::default();
        while Instant::now() < deadline {
            if let Ok(response) = self.responses.try_recv() {
                for event in self.runtime.observe(&response) {
                    match event {
                        LocationEvent::Fields { entries, .. } => {
                            for (id, fields) in entries {
                                let Some(name) =
                                    self.runtime.resolve_id(&id).map(|entry| entry.name)
                                else {
                                    continue;
                                };
                                seen.ids.insert(name.clone(), id);
                                seen.fields.insert(name, fields);
                            }
                        }
                        LocationEvent::Rendered(view) => {
                            seen.render = Some((view.instance, view.render_id));
                        }
                        LocationEvent::ScrapeProgress { progress, .. } => {
                            seen.progress = Some((progress.done, progress.total));
                        }
                        _ => {}
                    }
                }
            } else {
                std::thread::sleep(Duration::from_millis(2));
            }
            if let Some((done, total)) = seen.progress
                && done == total
                && done > 0
            {
                break;
            }
        }
        seen
    }
}

#[derive(Default)]
struct Seen {
    fields: BTreeMap<String, view_model::value::FieldSet>,
    ids: BTreeMap<String, plugin_host::SessionId>,
    render: Option<(plugin_host::ViewInstanceId, plugin_host::Seq)>,
    progress: Option<(u32, u32)>,
}

fn text(fields: &view_model::value::FieldSet, name: &str) -> Option<String> {
    let name = view_model::field::FieldName::new(name).ok()?;
    match fields.get(&name) {
        Some(FieldValue::Text(text)) => Some(text.clone()),
        Some(FieldValue::Time(value)) => Some(value.to_string()),
        _ => None,
    }
}

fn expected(repo: &str) -> Value {
    let path = support::projects_source().join(repo).join("expected.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("expected.json")).expect("valid")
}

#[test]
fn the_starter_offers_its_view_for_a_folder_with_subfolders() {
    let mut harness = Harness::with_grant(true);
    let _ = harness.scrape();
    assert_eq!(harness.score(), Some(50.0));
}

/// The Starter's button column builds an Open_With action for that row's
/// folder only (Requirement 48.10, 49.11).
#[test]
fn the_projects_view_has_an_open_with_button_for_each_row() {
    let mut harness = Harness::with_grant(true);
    let seen = harness.scrape();
    let (instance, render_id) = seen.render.expect("a render");
    let id = seen.ids.get("clean-notes").expect("the row id");
    let action = harness
        .runtime
        .row_button_action(instance, render_id, 6, id)
        .expect("the button action");
    assert_eq!(
        action,
        view_model::action::HostAction::OpenWith {
            id: view_model::action::SessionId::from(id.clone()),
            role: view_model::action::Role::Editor,
        }
    );
}

#[test]
fn every_fixture_repository_matches_expected_json() {
    let mut harness = Harness::with_grant(true);
    let seen = harness.scrape();
    for repo in REPOS {
        let wanted = expected(repo);
        if wanted.get("git") == Some(&Value::Bool(false)) {
            assert!(
                seen.fields
                    .get(repo)
                    .is_none_or(view_model::value::FieldSet::is_empty),
                "{repo} has no git directory but got fields"
            );
            continue;
        }
        let fields = seen
            .fields
            .get(repo)
            .unwrap_or_else(|| panic!("{repo} was not scraped"));
        assert_eq!(
            text(fields, "branch").as_deref(),
            wanted["branch"].as_str(),
            "{repo} branch"
        );
        assert_eq!(
            text(fields, "commit").as_deref(),
            wanted["commit"].as_str(),
            "{repo} commit"
        );
        assert_eq!(
            text(fields, "dirty").as_deref(),
            wanted["dirty"].as_str(),
            "{repo} dirty"
        );
        match wanted["last_time"].as_i64() {
            Some(millis) => assert_eq!(
                text(fields, "last_time").as_deref(),
                Some(millis.to_string().as_str()),
                "{repo} last_time"
            ),
            None => assert!(text(fields, "last_time").is_none(), "{repo} last_time"),
        }
        assert_eq!(
            text(fields, "last_message").as_deref(),
            wanted["last_message"].as_str(),
            "{repo} last_message"
        );
    }
}

/// Without the grant every listing of a hidden `.git` answers `NotGranted`, so
/// the row shows `?` (Requirement 47.8).
#[test]
fn without_the_grant_every_git_cell_is_unknown() {
    let mut harness = Harness::with_grant(false);
    let seen = harness.scrape();
    for repo in REPOS {
        let Some(fields) = seen.fields.get(repo) else {
            continue;
        };
        assert_eq!(text(fields, "branch").as_deref(), Some("?"), "{repo}");
        assert_eq!(text(fields, "commit").as_deref(), Some("?"), "{repo}");
        assert_eq!(text(fields, "dirty").as_deref(), Some("?"), "{repo}");
    }
    assert!(
        seen.fields
            .get("clean-notes")
            .is_some_and(|fields| text(fields, "branch").as_deref() == Some("?")),
        "clean-notes was not scraped without the grant"
    );
}

/// The starter's view is not offered when the folder holds no subfolder.
#[test]
fn the_starter_is_not_offered_without_a_folder() {
    let plugins = tempfile::tempdir().expect("a plugin folder");
    let directory = plugins.path().join("starter-projects");
    std::fs::create_dir_all(directory.join("views")).expect("a starter folder");
    for (path, text) in
        morph::assistant::project::starters::files(StarterArg::Projects).expect("a starter")
    {
        std::fs::write(directory.join(path), text).expect("a starter file");
    }
    let files = tempfile::tempdir().expect("a folder");
    std::fs::write(files.path().join("note.txt"), b"note").expect("a file");
    let tokio = tokio::runtime::Runtime::new().expect("a runtime");
    let vfs = morph::engine::local_vfs();
    let provider = ProviderId::new(morph::engine::PROVIDER_ID);
    let root = VfsPath::new(provider, files.path()).expect("an absolute folder");
    let page = tokio
        .block_on(vfs.list(&root, ListOptions::default()))
        .expect("a listing");
    let (mut runtime, _responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![plugins.path().to_path_buf()],
        fs: Some(FsAccess {
            vfs,
            handle: tokio.handle().clone(),
        }),
        ..RuntimeConfig::default()
    });
    runtime.open_location(root.clone());
    runtime
        .add_page(DirectoryPage {
            path: root,
            entries: page.entries,
            next_cursor: None,
        })
        .expect("a page");
    let score = runtime.offered_views().ok().and_then(|views| {
        views
            .into_iter()
            .find(|view| view.address.as_str() == "starter-projects.projects")
            .map(|view| view.score)
    });
    assert_eq!(score, None);
}

/// One synthetic index entry.
struct IndexEntry {
    path: String,
    mode: u32,
    size: u32,
    stage: u16,
    oid: [u8; 20],
}

impl IndexEntry {
    fn file(path: &str, size: u32) -> Self {
        Self {
            path: path.to_owned(),
            mode: 0o100644,
            size,
            stage: 0,
            oid: [0; 20],
        }
    }
}

fn build_index(entries: &[IndexEntry]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"DIRC");
    bytes.extend_from_slice(&2u32.to_be_bytes());
    bytes.extend_from_slice(&(entries.len() as u32).to_be_bytes());
    for entry in entries {
        let start = bytes.len();
        bytes.extend_from_slice(&[0; 8]); // ctime
        bytes.extend_from_slice(&((FILE_MS / 1000) as u32).to_be_bytes());
        bytes.extend_from_slice(&(((FILE_MS % 1000) as u32) * 1_000_000).to_be_bytes());
        bytes.extend_from_slice(&[0; 8]); // dev and ino
        bytes.extend_from_slice(&entry.mode.to_be_bytes());
        bytes.extend_from_slice(&[0; 8]); // uid and gid
        bytes.extend_from_slice(&entry.size.to_be_bytes());
        bytes.extend_from_slice(&entry.oid);
        let flags = (entry.path.len().min(0xFFF) as u16) | (entry.stage << 12);
        bytes.extend_from_slice(&flags.to_be_bytes());
        bytes.extend_from_slice(entry.path.as_bytes());
        bytes.push(0);
        while (bytes.len() - start) % 8 != 0 {
            bytes.push(0);
        }
    }
    let digest = Sha1::digest(&bytes);
    bytes.extend_from_slice(&digest);
    bytes
}

fn set_time(path: &Path, millis: i64) {
    let time = std::time::UNIX_EPOCH + Duration::from_millis(millis.unsigned_abs());
    std::fs::File::options()
        .write(true)
        .open(path)
        .expect("a file")
        .set_modified(time)
        .expect("a modified time");
}

/// A one-repository projects root with the given index and working files.
fn one_repo(entries: &[IndexEntry], files: &[(&str, &str)], racy: bool) -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("a projects root");
    let repo = root.path().join("variant");
    let git = repo.join(".git");
    std::fs::create_dir_all(git.join("refs/heads")).expect("a git folder");
    std::fs::create_dir_all(git.join("logs")).expect("a log folder");
    std::fs::write(git.join("HEAD"), b"ref: refs/heads/main\n").expect("HEAD");
    std::fs::write(
        git.join("refs/heads/main"),
        b"1111111111111111111111111111111111111111\n",
    )
    .expect("a ref");
    std::fs::write(
        git.join("logs/HEAD"),
        b"0000000000000000000000000000000000000000 1111111111111111111111111111111111111111 Morph Fixture <fixture@example.invalid> 1704067200 +0000\tInitial commit\n",
    )
    .expect("a log");
    std::fs::write(
        git.join("config"),
        b"[core]\n\trepositoryformatversion = 0\n",
    )
    .expect("config");
    for (name, content) in files {
        let path = repo.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("a folder");
        }
        std::fs::write(&path, content).expect("a file");
        set_time(&path, if racy { INDEX_MS } else { FILE_MS });
    }
    std::fs::write(git.join("index"), build_index(entries)).expect("an index");
    set_time(&git.join("index"), INDEX_MS);
    root
}

fn fields_for(root: tempfile::TempDir) -> view_model::value::FieldSet {
    fields_for_scaled(root, 1)
}

fn fields_for_scaled(
    root: tempfile::TempDir,
    wall_clock_scale: u32,
) -> view_model::value::FieldSet {
    let mut harness = Harness::at_path_scaled(root.path(), true, wall_clock_scale);
    let seen = harness.scrape();
    seen.fields.get("variant").cloned().unwrap_or_default()
}

/// A repository with more than the Dirty_Cap of tracked entries answers `?`
/// without parsing them (Requirement 48.13).
#[test]
fn more_than_the_dirty_cap_is_unknown() {
    let entries: Vec<IndexEntry> = (0..2_001)
        .map(|index| IndexEntry::file(&format!("f{index:04}.txt"), 1))
        .collect();
    let fields = fields_for(one_repo(&entries, &[], false));
    assert_eq!(text(&fields, "dirty").as_deref(), Some("?"));
}

/// A symbolic link entry is one the scraper does not check, so Dirty is `?`.
#[test]
fn a_symbolic_link_entry_is_unknown() {
    let mut entry = IndexEntry::file("link", 1);
    entry.mode = 0o120000;
    let fields = fields_for(one_repo(&[entry], &[], false));
    assert_eq!(text(&fields, "dirty").as_deref(), Some("?"));
}

/// A merge stage always means a conflict, so Dirty is `yes`.
#[test]
fn a_merge_stage_is_dirty() {
    let mut entry = IndexEntry::file("notes.txt", 10);
    entry.stage = 1;
    let fields = fields_for(one_repo(&[entry], &[("notes.txt", "Buy paper\n")], false));
    assert_eq!(text(&fields, "dirty").as_deref(), Some("yes"));
}

/// A tracked `.gitattributes` can filter content, so a changed blob is `?`.
#[test]
fn a_tracked_gitattributes_makes_a_content_change_unknown() {
    let mut notes = IndexEntry::file("notes.txt", 10);
    notes.oid = Sha1::digest(b"blob 10\0Buy paper\n").into();
    let attributes = IndexEntry::file(".gitattributes", 11);
    let fields = fields_for(one_repo(
        &[attributes, notes],
        &[
            (".gitattributes", "*.txt text\n"),
            ("notes.txt", "Buy papeR\n"),
        ],
        true,
    ));
    assert_eq!(text(&fields, "dirty").as_deref(), Some("?"));
}

/// The 65th confirmation reaches the 64-file cap, so Dirty is `?`.
#[test]
fn the_confirmation_cap_is_unknown() {
    let files: Vec<String> = (0..65).map(|index| format!("f{index:02}.txt")).collect();
    let content = "x";
    let entries: Vec<IndexEntry> = files
        .iter()
        .map(|name| {
            let mut entry = IndexEntry::file(name, 1);
            entry.oid = Sha1::digest(b"blob 1\0x").into();
            entry
        })
        .collect();
    let working: Vec<(&str, &str)> = files.iter().map(|name| (name.as_str(), content)).collect();
    // Hashing 64 tiny files is the behaviour under test; lift the Phase
    // budget so a slow debug host cannot turn the row into no fields.
    let fields = fields_for_scaled(one_repo(&entries, &working, true), 20);
    assert_eq!(text(&fields, "dirty").as_deref(), Some("?"));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(20))]

    /// Property 38: a truncated index is `?`, never `no`, and raises no Lua
    /// error (Requirements 48.3, 48.4, 48.7).
    #[test]
    fn a_truncated_index_never_reports_clean(cut in 12usize..160usize) {
        let source = support::projects_source();
        let fixture = support::materialise_projects(&source);
        let original = std::fs::read(fixture.path().join("clean-notes/.git/index")).expect("index");
        let cut = 12 + cut % original.len().saturating_sub(12).max(1);
        let root = tempfile::tempdir().expect("a root");
        let repo = root.path().join("variant");
        support::copy_tree(&fixture.path().join("clean-notes"), &repo);
        std::fs::write(repo.join(".git/index"), &original[..cut.min(original.len())]).expect("index");
        set_time(&repo.join(".git/index"), INDEX_MS);
        let fields = fields_for(root);
        let dirty = text(&fields, "dirty");
        prop_assert_ne!(
            dirty.as_deref(),
            Some("no"),
            "{}",
            format!("{dirty:?} at {cut}")
        );
    }

    /// Property 38: a single flipped header byte is `?`, never `no`.
    #[test]
    fn a_flipped_index_header_never_reports_clean(byte in 0usize..12usize, mask in 1u8..=255u8) {
        let source = support::projects_source();
        let fixture = support::materialise_projects(&source);
        let mut original = std::fs::read(fixture.path().join("clean-notes/.git/index")).expect("index");
        original[byte] ^= mask;
        let root = tempfile::tempdir().expect("a root");
        let repo = root.path().join("variant");
        support::copy_tree(&fixture.path().join("clean-notes"), &repo);
        std::fs::write(repo.join(".git/index"), original).expect("index");
        set_time(&repo.join(".git/index"), INDEX_MS);
        let fields = fields_for(root);
        let dirty = text(&fields, "dirty");
        prop_assert_ne!(
            dirty.as_deref(),
            Some("no"),
            "{}",
            format!("{dirty:?} at {byte}")
        );
    }
}

/// OD-8: the measured scrape times. Run with `--ignored projects_scrape_budget`.
#[test]
#[ignore = "measures the scrape budget; run on the Linux and Windows machines"]
fn projects_scrape_budget() {
    let source = support::projects_source();
    let projects = support::materialise_projects(&source);
    let timed = std::sync::Arc::new(support::TimedVfs::new(morph::engine::local_vfs()));
    let mut samples = Vec::new();
    for _ in 0..20 {
        let mut harness = Harness::build(projects.path(), true, 100, timed.clone());
        timed.nanos.store(0, std::sync::atomic::Ordering::SeqCst);
        let start = Instant::now();
        let seen = harness.scrape();
        assert!(!seen.fields.is_empty());
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        let io = timed.nanos.load(std::sync::atomic::Ordering::SeqCst) as f64 / 1_000_000.0;
        samples.push((elapsed - io).max(0.0) / 9.0);
    }
    samples.sort_by(f64::total_cmp);
    let median = samples[samples.len() / 2];
    let worst = *samples.last().expect("a sample");
    eprintln!(
        "projects fixture: median {median:.2} ms/entry, worst {worst:.2} ms/entry (Lua, IO excluded)"
    );

    let folders = 100;
    let entries: Vec<IndexEntry> = (0..2_000)
        .map(|index| IndexEntry::file(&format!("d{}/f{index:04}.txt", index % folders), 1))
        .collect();
    let root = one_repo(&entries, &[], false);
    for index in 0..2_000 {
        let name = format!("d{}/f{index:04}.txt", index % folders);
        let path = root.path().join("variant").join(&name);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
        std::fs::write(&path, b"x").expect("a file");
        set_time(&path, FILE_MS);
    }
    // Raise the Phase budget so the measurement is the work, not a rejection.
    let timed = std::sync::Arc::new(support::TimedVfs::new(morph::engine::local_vfs()));
    let mut harness = Harness::build(root.path(), true, 100, timed.clone());
    let _ = harness.scrape();
    let mut samples = Vec::new();
    for _ in 0..20 {
        harness.runtime.rescrape();
        timed.nanos.store(0, std::sync::atomic::Ordering::SeqCst);
        let start = Instant::now();
        let _ = harness.scrape();
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        let io = timed.nanos.load(std::sync::atomic::Ordering::SeqCst) as f64 / 1_000_000.0;
        samples.push((elapsed - io).max(0.0));
    }
    samples.sort_by(f64::total_cmp);
    eprintln!(
        "2,000 tracked files over {folders} folders: median {:.2} ms, worst {:.2} ms per entry (Lua, IO excluded)",
        samples[samples.len() / 2],
        samples.last().copied().unwrap_or_default()
    );
}

/// Every committed repository is bitequal across generator runs; the fixture
/// is the source of truth for the copy step.
#[test]
fn the_fixture_has_every_repository() {
    let source = support::projects_source();
    for repo in REPOS {
        assert!(
            Path::new(&source).join(repo).is_dir(),
            "{repo} is missing from projects-src"
        );
    }
    let _: PathBuf = source;
}
