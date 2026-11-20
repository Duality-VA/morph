//! Integration tests for the Windows acceptance criteria the shared contract
//! suite does not reach: hidden-attribute filtering, junctions, long paths,
//! identity across spellings, non-Unicode names, and ACL denials.
//!
//! Everything here goes through `LocalFs` and the public `Vfs` contract, so a
//! pass means the platform works through the same path the application uses.

#![cfg(windows)]

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use engine_core::{EntryKind, ListOptions, ProviderId, ReadOptions, Vfs, VfsPath};
use engine_fs_local::provider::LocalFs;
use engine_platform_windows::WindowsPlatform;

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
// AC 2 and AC 3: hidden and system attributes
// ---------------------------------------------------------------------------

#[test]
fn hidden_and_system_entries_are_filtered_and_dotfiles_are_not() {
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
    assert!(!listed.contains(&"system.txt".to_owned()), "got {listed:?}");
    assert!(
        listed.contains(&".dotfile".to_owned()),
        "a leading dot is not hidden on Windows: {listed:?}"
    );

    let dotfile = page
        .entries
        .iter()
        .find(|entry| entry.display_name == ".dotfile")
        .expect("dotfile entry");
    assert!(!dotfile.hidden);

    // The same listing with hidden entries included sees all four.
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
fn five_thousand_entries_page_to_exhaustion() {
    let (fs, runtime) = provider();
    let dir = tempfile::tempdir().expect("temp dir");
    let mut expected = Vec::new();
    for index in 0..5_000 {
        let name = format!("e{index:05}");
        fs::write(dir.path().join(&name), b"").expect("write");
        expected.push(name);
    }
    expected.sort();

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
        collected.extend(page.entries.iter().map(|entry| entry.display_name.clone()));
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }

    collected.sort();
    assert_eq!(pages, 10, "5000 entries at 500 per page");
    assert_eq!(collected, expected);
}

// ---------------------------------------------------------------------------
// AC 5: junctions are reported, not followed
// ---------------------------------------------------------------------------

#[test]
fn a_junction_is_reported_as_a_link_and_can_be_entered() {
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
    assert!(status.success(), "mklink /J does not need elevation");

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
        "a junction reports where it points"
    );

    // Opening the junction is navigation, so its contents are visible.
    let inside = runtime
        .block_on(fs.list(&vfs_path(&link), default_listing()))
        .expect("list through the junction");
    assert!(
        inside
            .entries
            .iter()
            .any(|entry| entry.display_name == "inside.txt"),
        "got {:?}",
        names(&inside.entries)
    );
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
    if !denied.status.success() {
        eprintln!("cannot deny access in this environment; skipping the ACL case");
        return;
    }

    let result = runtime.block_on(fs.list(&vfs_path(&locked), default_listing()));

    // Lift the deny so the temp directory can be removed regardless of outcome.
    let _ = Command::new("icacls")
        .arg(&locked)
        .arg("/remove:d")
        .arg(&user)
        .output();

    match result {
        Err(engine_core::EngineError::PermissionDenied { .. }) => {}
        other => panic!("expected PermissionDenied, got {other:?}"),
    }
}
