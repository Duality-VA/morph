//! Integration tests for the Windows acceptance criteria the shared contract
//! suite does not reach: hidden-attribute filtering, junctions, long paths,
//! identity across spellings, non-Unicode names, and ACL denials.
//!
//! Everything here goes through `LocalFs` and the public `Vfs` contract, so a
//! pass means the platform works through the same path the application uses.

#![cfg(windows)]

mod support;

use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use engine_core::{EngineError, EntryKind, ListOptions, ProviderId, ReadOptions, Vfs, VfsPath};
use engine_fs_local::provider::LocalFs;
use engine_fs_local::testing::FixtureFactory;
use engine_platform_windows::WindowsPlatform;
use support::windows_fixture::WindowsFixtureFactory;

const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;

type Provider = LocalFs<WindowsPlatform>;

fn provider() -> (Provider, tokio::runtime::Runtime) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime");
    (
        LocalFs::new(ProviderId::new("windows"), Arc::new(WindowsPlatform::new())),
        runtime,
    )
}

fn vfs_path(path: &Path) -> VfsPath {
    VfsPath::new(ProviderId::new("windows"), path).expect("absolute fixture path")
}

fn default_listing() -> ListOptions {
    ListOptions {
        include_hidden: false,
        follow_symlinks: false,
        cursor: None,
        limit: Some(1000),
    }
}

fn write_with_attributes(path: &Path, attributes: u32) {
    OpenOptions::new()
        .create(true)
        .write(true)
        .attributes(attributes)
        .open(path)
        .expect("create attributed file");
}

fn names(entries: &[engine_core::Entry]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| entry.display_name.clone())
        .collect()
}

// ---------------------------------------------------------------------------
// AC 1: roots
// ---------------------------------------------------------------------------

#[test]
fn roots_start_with_the_profile_and_include_the_boot_drive() {
    let (fs, runtime) = provider();
    let started = std::time::Instant::now();
    let roots = runtime.block_on(fs.roots()).expect("roots");
    let elapsed = started.elapsed();

    assert!(
        elapsed < std::time::Duration::from_secs(1),
        "roots() must stay responsive; took {elapsed:?}"
    );
    let first = roots.first().expect("a Windows host always has roots");
    assert_eq!(first.kind, engine_core::RootKind::Home);
    assert_eq!(
        first.path.as_path(),
        Path::new(&std::env::var("USERPROFILE").expect("USERPROFILE"))
    );

    assert!(
        roots
            .iter()
            .any(|root| root.kind == engine_core::RootKind::Drive),
        "the boot drive must be offered: {roots:?}"
    );
    assert!(
        roots.iter().all(|root| root.path.as_path().is_absolute()),
        "every root path must be absolute: {roots:?}"
    );
}

// ---------------------------------------------------------------------------
// AC 2 and AC 3: hidden and system attributes
// ---------------------------------------------------------------------------

#[test]
fn hidden_entries_are_filtered_and_system_entries_stay_visible() {
    let (fs, runtime) = provider();
    let dir = tempfile::tempdir().expect("temp dir");

    write_with_attributes(&dir.path().join("hidden.txt"), FILE_ATTRIBUTE_HIDDEN);
    write_with_attributes(&dir.path().join("system.txt"), FILE_ATTRIBUTE_SYSTEM);
    fs::write(dir.path().join(".dotfile"), b"x").expect("write dotfile");
    fs::write(dir.path().join("visible.txt"), b"x").expect("write visible");

    let page = runtime
        .block_on(fs.list(&vfs_path(dir.path()), default_listing()))
        .expect("list");
    let listed = names(&page.entries);

    assert!(!listed.contains(&"hidden.txt".to_owned()), "got {listed:?}");
    assert!(
        listed.contains(&"system.txt".to_owned()),
        "SYSTEM alone must not hide an entry: Explorer shows C:\\Windows\\Fonts. got {listed:?}"
    );
    assert!(
        listed.contains(&".dotfile".to_owned()),
        "a leading dot is not hidden on Windows: {listed:?}"
    );

    let system = page
        .entries
        .iter()
        .find(|entry| entry.display_name == "system.txt")
        .expect("system entry");
    assert!(!system.hidden, "SYSTEM is metadata, not hiddenness");

    // The same listing with hidden entries included still sees all four.
    let all = runtime
        .block_on(fs.list(
            &vfs_path(dir.path()),
            ListOptions {
                include_hidden: true,
                ..default_listing()
            },
        ))
        .expect("list all");
    assert_eq!(all.entries.len(), 4, "got {:?}", names(&all.entries));
}

#[test]
fn a_volume_root_is_never_reported_hidden() {
    let (fs, runtime) = provider();
    let entry = runtime
        .block_on(fs.stat(&vfs_path(Path::new(r"C:\"))))
        .expect("stat C:\\");

    assert_eq!(entry.kind, EntryKind::Directory);
    assert!(
        !entry.hidden,
        "NTFS marks C:\\ HIDDEN|SYSTEM; hiding a whole drive is never right"
    );
}

// ---------------------------------------------------------------------------
// AC 4: paging through a large directory
// ---------------------------------------------------------------------------

#[test]
fn ten_thousand_entries_page_to_exhaustion() {
    let (fs, runtime) = provider();
    let dir = tempfile::tempdir().expect("temp dir");
    let expected: Vec<String> = {
        let names: Vec<String> = (0..10_000).map(|index| format!("e{index:05}")).collect();
        // Real-disk creation, eight chunks in parallel: 10,000 serial `create`
        // syscalls dominate this test's wall time otherwise.
        std::thread::scope(|scope| {
            let dir = dir.path();
            for chunk in names.chunks(1_250) {
                scope.spawn(move || {
                    for name in chunk {
                        fs::write(dir.join(name), b"").expect("write");
                    }
                });
            }
        });
        let mut names = names;
        names.sort();
        names
    };

    let mut collected = Vec::new();
    let mut pages = 0;
    let mut cursor: Option<String> = None;
    loop {
        let page = runtime
            .block_on(fs.list(
                &vfs_path(dir.path()),
                ListOptions {
                    cursor: cursor.clone(),
                    limit: Some(500),
                    ..default_listing()
                },
            ))
            .expect("list page");
        pages += 1;
        assert!(
            page.entries.len() <= 500,
            "page {pages} held {} entries",
            page.entries.len()
        );
        collected.extend(page.entries.iter().map(|entry| entry.display_name.clone()));
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }

    collected.sort();
    assert_eq!(pages, 20, "10,000 entries at 500 per page");
    assert_eq!(collected, expected);
}

// ---------------------------------------------------------------------------
// AC 5 and AC 6: junctions are reported, not followed; traversal follows policy
// ---------------------------------------------------------------------------

#[test]
fn a_junction_is_reported_as_a_link_and_its_traversal_follows_windows_policy() {
    let (fs, runtime) = provider();
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("target");
    fs::create_dir(&target).expect("create target");
    fs::write(target.join("inside.txt"), b"content").expect("write inside");
    let link = dir.path().join("link");
    let status = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(&target)
        .status()
        .expect("run mklink");
    assert!(
        status.success(),
        "a standard user can create a junction; traversal is the separate question"
    );

    // Creating a junction and being allowed to walk through it are different
    // policies. A standard user on Windows 11 24H2+ can create one and the OS
    // then refuses traversal with ERROR_UNTRUSTED_MOUNT_POINT (os error 448).
    // Probe the machine instead of assuming either answer.
    let traversal_allowed = fs::read_dir(&link).is_ok();

    let page = runtime
        .block_on(fs.list(&vfs_path(dir.path()), default_listing()))
        .expect("list");
    let junction = page
        .entries
        .iter()
        .find(|entry| entry.display_name == "link")
        .expect("junction listed");
    assert_eq!(junction.kind, EntryKind::Symlink);
    assert!(
        junction.symlink_target.is_some(),
        "a junction reports where it points, whether or not it can be entered"
    );

    // Whatever the policy, the engine must agree with the OS: contents when
    // traversal is allowed, PermissionDenied when it is refused.
    match runtime.block_on(fs.list(&vfs_path(&link), default_listing())) {
        Ok(inside) => {
            assert!(
                traversal_allowed,
                "the OS refused traversal but the engine listed through it"
            );
            assert!(
                inside
                    .entries
                    .iter()
                    .any(|entry| entry.display_name == "inside.txt"),
                "got {:?}",
                names(&inside.entries)
            );
        }
        Err(EngineError::PermissionDenied { .. }) => {
            assert!(
                !traversal_allowed,
                "the OS allowed traversal but the engine reported PermissionDenied"
            );
            eprintln!(
                "junction traversal refused by Windows policy (ERROR_UNTRUSTED_MOUNT_POINT); \
                 the engine reported PermissionDenied as required"
            );
        }
        Err(other) => panic!("expected contents or PermissionDenied, got {other:?}"),
    }
}

/// MOR-14 B: a link's identity uses the stored final component, so the same
/// link reached through another case spelling still matches `list`.
#[test]
fn a_link_id_uses_the_stored_name_not_the_typed_spelling() {
    let (fs, runtime) = provider();
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("target");
    fs::create_dir(&target).expect("create target");

    let link = dir.path().join("MyLink");
    let status = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(&target)
        .status()
        .expect("run mklink");
    assert!(status.success(), "a standard user can create a junction");

    let page = runtime
        .block_on(fs.list(&vfs_path(dir.path()), default_listing()))
        .expect("list");
    let listed = page
        .entries
        .iter()
        .find(|entry| entry.display_name == "MyLink")
        .expect("the junction is listed under its stored name");
    assert_eq!(listed.kind, EntryKind::Symlink);

    // `mylink` is the same entry to Windows, but a different string to the
    // engine unless the platform supplies the stored spelling.
    let typed = vfs_path(&dir.path().join("mylink"));
    let stat = runtime
        .block_on(fs.stat(&typed))
        .expect("stat the link through another spelling");

    assert_eq!(
        stat.id, listed.id,
        "one link must have one id whatever the spelling"
    );
    assert_eq!(
        stat.display_name, "MyLink",
        "the stored spelling is what stat reports"
    );
    assert!(
        stat.symlink_target.is_some(),
        "the link still reports its target without being followed"
    );
}

/// Creates a junction, returning whether the OS accepted it.
fn make_junction(link: &Path, target: &Path) -> bool {
    Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Creates a junction whose own name is kept exactly as written.
///
/// `mklink` strips a trailing dot or space from its argument before the
/// filesystem sees it, so it cannot create such a name. PowerShell passes the
/// verbatim path through unchanged.
fn make_junction_exact(link: &Path, target: &Path) -> bool {
    let script = format!(
        "New-Item -ItemType Junction -Path '{}' -Target '{}' -ErrorAction Stop | Out-Null",
        link.display(),
        target.display()
    );
    Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// MOR-14 B + C: a link whose own name is one Win32 would rewrite still has a
/// stable identity, because the stored name is read through the verbatim form.
#[test]
fn a_link_named_with_a_trailing_dot_is_listed_and_stat_ed() {
    let (fs, runtime) = provider();
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("target");
    fs::create_dir(&target).expect("create target");

    let odd = dir.path().join("Link.");
    assert!(
        make_junction_exact(&verbatim(&odd), &target),
        "the fixture needs the verbatim form to keep the trailing dot"
    );

    let page = runtime
        .block_on(fs.list(&vfs_path(dir.path()), default_listing()))
        .expect("list");
    let listed = page
        .entries
        .iter()
        .find(|entry| entry.display_name == "Link.")
        .expect("the link is listed under its stored name");
    assert_eq!(listed.kind, EntryKind::Symlink);

    let stat = runtime
        .block_on(fs.stat(&vfs_path(&odd)))
        .expect("stat the trailing-dot link");
    assert_eq!(stat.id, listed.id, "list and stat must agree");
    assert_eq!(stat.display_name, "Link.");
    assert!(stat.symlink_target.is_some());
}

/// MOR-14 B: in a case-sensitive directory two links may differ only by case.
/// The stored-name lookup must keep them apart rather than collapse them.
#[test]
fn two_links_differing_only_in_case_stay_distinct() {
    let (fs, runtime) = provider();
    let dir = tempfile::tempdir().expect("temp dir");

    // Per-directory case sensitivity is opt-in, so enable it on the empty
    // temp dir. A host that cannot do this reports it instead of passing.
    let enabled = Command::new("fsutil")
        .args(["file", "setCaseSensitiveInfo"])
        .arg(dir.path())
        .arg("enable")
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if !enabled {
        eprintln!(
            "SKIP two_links_differing_only_in_case_stay_distinct: this host cannot enable \
             per-directory case sensitivity, so the case-sensitive claim has nothing to assert"
        );
        return;
    }

    let target = dir.path().join("target");
    fs::create_dir(&target).expect("create target");
    for name in ["MyLink", "mylink"] {
        assert!(
            make_junction(&dir.path().join(name), &target),
            "a case-sensitive directory must accept both spellings"
        );
    }

    let page = runtime
        .block_on(fs.list(&vfs_path(dir.path()), default_listing()))
        .expect("list");
    let my = page
        .entries
        .iter()
        .find(|entry| entry.display_name == "MyLink")
        .expect("MyLink is listed");
    let lower = page
        .entries
        .iter()
        .find(|entry| entry.display_name == "mylink")
        .expect("mylink is listed");
    assert_ne!(
        my.id, lower.id,
        "two real entries that differ only by case must not share an id"
    );

    for entry in [my, lower] {
        let stat = runtime
            .block_on(fs.stat(&entry.path))
            .expect("stat each link");
        assert_eq!(stat.id, entry.id, "list and stat must agree");
        assert_eq!(
            stat.display_name, entry.display_name,
            "each link keeps its own spelling"
        );
    }
}

// ---------------------------------------------------------------------------
// AC 7: long paths
// ---------------------------------------------------------------------------

#[test]
fn paths_longer_than_three_hundred_characters_are_usable() {
    let (fs, runtime) = provider();
    let dir = tempfile::tempdir().expect("temp dir");

    // 6 x 50 characters of nesting, then a file: comfortably past 300.
    let segment = "d".repeat(50);
    let mut deep = dir.path().to_path_buf();
    for _ in 0..6 {
        deep.push(&segment);
    }
    fs::create_dir_all(&deep).expect("create the deep directory");
    let file = deep.join("payload.bin");
    fs::write(&file, b"01234567").expect("write payload");
    assert!(
        file.as_os_str().len() > 300,
        "fixture is only {} chars",
        file.as_os_str().len()
    );

    let parent = file.parent().expect("parent");
    let page = runtime
        .block_on(fs.list(&vfs_path(parent), default_listing()))
        .expect("list the deep directory");
    assert!(
        page.entries
            .iter()
            .any(|entry| entry.display_name == "payload.bin"),
        "got {:?}",
        names(&page.entries)
    );

    let entry = runtime
        .block_on(fs.stat(&vfs_path(&file)))
        .expect("stat the long path");
    assert_eq!(entry.size, Some(8));

    let read = runtime
        .block_on(fs.read(
            &vfs_path(&file),
            ReadOptions {
                offset: 0,
                max_bytes: 8,
            },
        ))
        .expect("read the long path");
    assert_eq!(read.bytes, b"01234567");
}

// ---------------------------------------------------------------------------
// AC 10: read bounds, eof, and locked files
// ---------------------------------------------------------------------------

#[test]
fn read_bounds_report_eof_through_the_provider() {
    let (fs, runtime) = provider();
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("eight.bin");
    fs::write(&file, b"01234567").expect("write");

    let read = |offset: u64, max_bytes: u64| {
        runtime
            .block_on(fs.read(&vfs_path(&file), ReadOptions { offset, max_bytes }))
            .expect("read")
    };

    let middle = read(4, 2);
    assert_eq!(middle.bytes, b"45");
    assert!(!middle.eof, "two bytes are left after offset 4");

    let tail = read(6, 100);
    assert_eq!(tail.bytes, b"67");
    assert!(tail.eof, "the read reached the end");

    let past_end = read(8, 1);
    assert!(past_end.bytes.is_empty());
    assert!(past_end.eof, "an offset at the end is eof, not an error");

    // A zero-byte request is a probe: it reports the size position without
    // reading, and still resolves the path.
    let probe_start = read(0, 0);
    assert!(probe_start.bytes.is_empty());
    assert!(!probe_start.eof);
    let probe_end = read(8, 0);
    assert!(probe_end.bytes.is_empty());
    assert!(probe_end.eof, "a probe at the end reports eof");

    // Past the end, with a non-zero request.
    let beyond_end = read(9, 4);
    assert!(beyond_end.bytes.is_empty());
    assert!(beyond_end.eof);

    // A directory is refused before any open, so it never looks like a denial.
    match runtime.block_on(fs.read(
        &vfs_path(dir.path()),
        ReadOptions {
            offset: 0,
            max_bytes: 1,
        },
    )) {
        Err(EngineError::IsDirectory { .. }) => {}
        other => panic!("expected IsDirectory, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// AC 8: identity across case and verbatim spellings
// ---------------------------------------------------------------------------

#[test]
fn identity_survives_case_and_verbatim_spellings() {
    let (fs, runtime) = provider();
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = dir.path().join("Fixture");
    fs::create_dir(&fixture).expect("create Fixture");
    let file = fixture.join("Report.TXT");
    fs::write(&file, b"x").expect("write Report.TXT");

    let exact = runtime
        .block_on(fs.stat(&vfs_path(&file)))
        .expect("stat exact");

    let lowercased = PathBuf::from(file.to_string_lossy().to_lowercase());
    let lower = runtime
        .block_on(fs.stat(&vfs_path(&lowercased)))
        .expect("stat lowercased");

    let verbatim = PathBuf::from(format!(r"\\?\{}", file.display()));
    let verbatim_entry = runtime
        .block_on(fs.stat(&vfs_path(&verbatim)))
        .expect("stat verbatim");

    assert_eq!(exact.id, lower.id, "case must not change identity on NTFS");
    assert_eq!(
        lower.display_name, "Report.TXT",
        "the display name is the on-disk spelling, not what the caller typed"
    );
    assert_eq!(
        exact.id, verbatim_entry.id,
        "a verbatim spelling is the same file"
    );
}

// ---------------------------------------------------------------------------
// AC 9: names that are not valid Unicode
// ---------------------------------------------------------------------------

#[test]
fn an_unpaired_surrogate_name_survives_listing_stat_and_read() {
    let (fs, runtime) = provider();
    let dir = tempfile::tempdir().expect("temp dir");

    // 'a', unpaired high surrogate, 'b' — legal in NTFS, not valid UTF-16.
    let name = OsString::from_wide(&[0x61, 0xD800, 0x62]);
    let path = dir.path().join(&name);
    fs::write(&path, b"bytes").expect("write a surrogate-named file");

    let page = runtime
        .block_on(fs.list(&vfs_path(dir.path()), default_listing()))
        .expect("list");
    let entry = page
        .entries
        .iter()
        .find(|entry| entry.path.file_name() == Some(name.as_os_str()))
        .expect("the entry is listed with its native name");

    assert!(
        entry.display_name.contains('\u{FFFD}'),
        "the display name is lossy on purpose: {:?}",
        entry.display_name
    );

    let stat = runtime
        .block_on(fs.stat(&entry.path))
        .expect("stat by native path");
    assert_eq!(stat.size, Some(5));

    let read = runtime
        .block_on(fs.read(
            &entry.path,
            ReadOptions {
                offset: 0,
                max_bytes: 5,
            },
        ))
        .expect("read by native path");
    assert_eq!(read.bytes, b"bytes");
}

// ---------------------------------------------------------------------------
// AC 11: permission denied
// ---------------------------------------------------------------------------

#[test]
fn a_denied_directory_returns_permission_denied() {
    // Ask the same probe the contract suite uses, so a host that cannot express
    // a denial reports that explicitly instead of passing without testing.
    let capabilities = WindowsFixtureFactory::new().capabilities();
    if !capabilities.permission_denied {
        eprintln!(
            "SKIP a_denied_directory_returns_permission_denied: this host cannot deny access \
             (an elevated shell can read any directory), so the ACL case has nothing to assert"
        );
        return;
    }

    let (fs, runtime) = provider();
    let dir = tempfile::tempdir().expect("temp dir");
    let locked = dir.path().join("locked");
    fs::create_dir(&locked).expect("create locked");

    let user = std::env::var("USERNAME").expect("USERNAME");
    let denied = Command::new("icacls")
        .arg(&locked)
        .arg("/deny")
        .arg(format!("{user}:(OI)(CI)(F)"))
        .output()
        .expect("run icacls");
    assert!(
        denied.status.success(),
        "the probe says this host can deny access, so icacls must succeed: {}",
        String::from_utf8_lossy(&denied.stderr)
    );

    let result = runtime.block_on(fs.list(&vfs_path(&locked), default_listing()));

    // Lift the deny so the temp directory can be removed regardless of outcome.
    let _ = Command::new("icacls")
        .arg(&locked)
        .arg("/remove:d")
        .arg(&user)
        .output();

    match result {
        Err(EngineError::PermissionDenied { .. }) => {}
        other => panic!("expected PermissionDenied, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// AC 8 and 1.2: one file, one identity, including over MAX_PATH
// ---------------------------------------------------------------------------

#[test]
fn stat_and_list_agree_on_an_entry_whose_path_exceeds_max_path() {
    let (fs, runtime) = provider();
    let dir = tempfile::tempdir().expect("temp dir");

    // The folder fits comfortably in MAX_PATH; the file name does not. This is
    // the shape that used to produce two ids, because `list` and `stat`
    // canonicalised different prefixes.
    let name = format!("{}.bin", "n".repeat(220));
    let file = dir.path().join(&name);
    fs::write(&file, b"x").expect("write");
    assert!(
        file.as_os_str().len() > 260,
        "fixture is only {} characters",
        file.as_os_str().len()
    );

    let page = runtime
        .block_on(fs.list(&vfs_path(dir.path()), default_listing()))
        .expect("list");
    let listed = page
        .entries
        .iter()
        .find(|entry| entry.display_name == name)
        .expect("the long entry is listed");

    let stat = runtime
        .block_on(fs.stat(&listed.path))
        .expect("stat the long path");

    assert_eq!(
        stat.id, listed.id,
        "one file must have one EntryId, whatever the path length"
    );
    assert_eq!(stat.display_name, name);
}

// ---------------------------------------------------------------------------
// MOR-14 D: real-NTFS fixtures from engine.md §9.2
// ---------------------------------------------------------------------------

#[test]
fn a_broken_junction_is_reported_and_its_target_is_missing() {
    let (fs, runtime) = provider();
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("gone");
    fs::create_dir(&target).expect("create target");
    let link = dir.path().join("broken");
    assert!(make_junction(&link, &target), "create the junction");

    // Creating a junction and being allowed to walk through it are different
    // policies. Probe while the target still exists: `read_dir` on a broken
    // junction cannot tell "traversal refused" apart from "target gone".
    let traversal_allowed = fs::read_dir(&link).is_ok();

    fs::remove_dir(&target).expect("delete the target");

    // The parent still lists the link, and it still reports where it pointed.
    let page = runtime
        .block_on(fs.list(&vfs_path(dir.path()), default_listing()))
        .expect("list the parent");
    let listed = page
        .entries
        .iter()
        .find(|entry| entry.display_name == "broken")
        .expect("a broken link is still listed");
    assert_eq!(listed.kind, EntryKind::Symlink);
    assert!(
        listed.symlink_target.is_some(),
        "the target hint survives the target's removal"
    );

    // `stat` reports the link itself, not an error.
    let stat = runtime
        .block_on(fs.stat(&vfs_path(&link)))
        .expect("stat a broken link");
    assert_eq!(stat.kind, EntryKind::Symlink);
    assert_eq!(stat.id, listed.id, "list and stat agree on a broken link");

    // Following it is `NotFound` when traversal is allowed and the target is
    // gone, or `PermissionDenied` when the OS refuses traversal. The probe
    // above decides which policy this host enforces; never assume either.
    let read = runtime.block_on(fs.read(
        &vfs_path(&link),
        ReadOptions {
            offset: 0,
            max_bytes: 8,
        },
    ));
    match (traversal_allowed, read) {
        (true, Err(EngineError::NotFound { .. })) => {}
        (false, Err(EngineError::PermissionDenied { .. })) => {}
        (_, other) => panic!(
            "traversal_allowed={traversal_allowed}, expected NotFound or \
             PermissionDenied from read, got {other:?}"
        ),
    }
    let list = runtime.block_on(fs.list(&vfs_path(&link), default_listing()));
    match (traversal_allowed, list) {
        (true, Err(EngineError::NotFound { .. })) => {}
        (false, Err(EngineError::PermissionDenied { .. })) => {}
        (_, other) => panic!(
            "traversal_allowed={traversal_allowed}, expected NotFound or \
             PermissionDenied from list, got {other:?}"
        ),
    }

    // The listing of the parent is unaffected.
    let again = runtime
        .block_on(fs.list(&vfs_path(dir.path()), default_listing()))
        .expect("list the parent again");
    assert!(
        again
            .entries
            .iter()
            .any(|entry| entry.display_name == "broken"),
        "the parent's listing survives a broken link"
    );
}

#[test]
fn unicode_names_with_spaces_survive_listing_stat_and_read() {
    let (fs, runtime) = provider();
    let dir = tempfile::tempdir().expect("temp dir");

    let file_name = "naïve ünïcode 日本語.txt";
    let dir_name = "spaced フォルダ";
    fs::create_dir(dir.path().join(dir_name)).expect("create the unicode directory");
    fs::write(dir.path().join(file_name), b"unicode bytes").expect("write the unicode file");

    let page = runtime
        .block_on(fs.list(&vfs_path(dir.path()), default_listing()))
        .expect("list");
    let entry = page
        .entries
        .iter()
        .find(|entry| entry.display_name == file_name)
        .expect("the unicode file is listed");
    assert_eq!(entry.kind, EntryKind::File);
    assert_eq!(entry.size, Some(13));
    assert_eq!(
        entry.path.file_name(),
        Some(OsStr::new(file_name)),
        "the native name is preserved, not only the display string"
    );

    let stat = runtime
        .block_on(fs.stat(&entry.path))
        .expect("stat the unicode file");
    assert_eq!(stat.id, entry.id, "list and stat agree");
    assert_eq!(stat.display_name, file_name);

    let read = runtime
        .block_on(fs.read(
            &entry.path,
            ReadOptions {
                offset: 0,
                max_bytes: 100,
            },
        ))
        .expect("read the unicode file");
    assert_eq!(read.bytes, b"unicode bytes");
    assert!(read.eof);

    let sub = page
        .entries
        .iter()
        .find(|entry| entry.display_name == dir_name)
        .expect("the unicode directory is listed");
    assert_eq!(sub.kind, EntryKind::Directory);
    let sub_stat = runtime
        .block_on(fs.stat(&vfs_path(&dir.path().join(dir_name))))
        .expect("stat the unicode directory");
    assert_eq!(sub_stat.display_name, dir_name);
}

// ---------------------------------------------------------------------------
// MOR-14 C: names Win32 rewrites before the filesystem sees them
// ---------------------------------------------------------------------------

/// The verbatim spelling of `path`, built from native components so nothing is
/// converted lossily.
fn verbatim(path: &Path) -> PathBuf {
    let mut prefixed = OsString::from(r"\\?\");
    prefixed.push(path.as_os_str());
    PathBuf::from(prefixed)
}

#[test]
fn names_win32_rewrites_are_listed_stat_ed_and_read() {
    let (fs, runtime) = provider();
    let dir = tempfile::tempdir().expect("temp dir");

    // Win32 strips a trailing dot or space, and parses `nul.txt` as the NUL
    // device, before the filesystem is consulted. Only a verbatim path creates
    // the real entry, so the fixture must be built that way.
    let fixtures: [(&str, &[u8]); 3] = [
        ("trail.", b"trailing dot"),
        ("name ", b"trailing space"),
        ("nul.txt", b"device name"),
    ];
    for (name, contents) in fixtures {
        fs::write(verbatim(&dir.path().join(name)), contents).expect("create fixture");
    }

    // Prove the fixtures are only reachable through the verbatim spelling. Win32
    // rewrites a trailing dot or space before the filesystem sees it, so a plain
    // read must not return the contents. (`nul.txt` is excluded: whether a
    // directory-qualified device name reaches the device is build-dependent, so
    // the test asserts only that the provider can reach the real file.)
    for (name, contents) in &fixtures[..2] {
        let plain = fs::read(dir.path().join(name));
        assert!(
            !matches!(&plain, Ok(bytes) if bytes == *contents),
            "plain {name:?} already returns the fixture; the test proves nothing"
        );
    }

    let page = runtime
        .block_on(fs.list(&vfs_path(dir.path()), default_listing()))
        .expect("list");
    let listed: Vec<String> = names(&page.entries);

    for (name, contents) in fixtures {
        let entry = page
            .entries
            .iter()
            .find(|entry| entry.display_name == name)
            .unwrap_or_else(|| panic!("{name:?} missing from the listing: {listed:?}"));
        assert_eq!(entry.kind, EntryKind::File);
        assert_eq!(entry.size, Some(contents.len() as u64));

        let stat = runtime
            .block_on(fs.stat(&entry.path))
            .expect("stat the rewritten name");
        assert_eq!(stat.display_name, name, "the on-disk spelling is preserved");
        assert_eq!(
            stat.id, entry.id,
            "list and stat must agree on the id of {name:?}"
        );

        let read = runtime
            .block_on(fs.read(
                &entry.path,
                ReadOptions {
                    offset: 0,
                    max_bytes: 1024,
                },
            ))
            .expect("read the rewritten name");
        assert_eq!(read.bytes, contents);
        assert!(read.eof);
    }

    // A directory name is rewritten the same way, and `open_dir` and
    // `canonicalize` must both reach it.
    let awkward_dir = dir.path().join("folder.");
    fs::create_dir(verbatim(&awkward_dir)).expect("create folder.");
    fs::write(verbatim(&awkward_dir.join("inside.txt")), b"inside").expect("write inside");

    let inside = runtime
        .block_on(fs.list(&vfs_path(&awkward_dir), default_listing()))
        .expect("list folder.");
    assert!(
        inside
            .entries
            .iter()
            .any(|entry| entry.display_name == "inside.txt"),
        "got {:?}",
        names(&inside.entries)
    );

    let stat = runtime
        .block_on(fs.stat(&vfs_path(&awkward_dir)))
        .expect("stat folder.");
    assert_eq!(stat.kind, EntryKind::Directory);
    assert_eq!(stat.display_name, "folder.");
}
