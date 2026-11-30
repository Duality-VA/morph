//! Requirements 5.4, 5.5, 5.6, 7.8, 9.7, 19.2, 19.6, 21.1, 21.3, 21.5,
//! 21.6, 21.7: the operation engine on real NTFS.
//!
//! Every case goes through `LocalFs` and the public `Vfs` contract, so a pass
//! means the shell's own path works. A case that needs a privilege or a second
//! volume this host lacks skips with a printed reason.

#![cfg(windows)]

use std::fs::{self, OpenOptions};
use std::os::windows::fs::MetadataExt;
use std::os::windows::fs::{OpenOptionsExt, symlink_dir, symlink_file};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use engine_core::{
    EngineError, IoKind, ListOptions, NameRule, OperationEvent, OperationKind, OperationRequest,
    OperationSummary, ProviderId, Vfs, VfsPath,
};
use engine_fs_local::provider::LocalFs;
use engine_platform_windows::WindowsPlatform;
use tempfile::TempDir;

const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;

/// The provider id every test uses.
fn local() -> ProviderId {
    ProviderId::new("windows-ops")
}

/// A provider over the real filesystem.
fn provider() -> LocalFs<WindowsPlatform> {
    LocalFs::new(local(), Arc::new(WindowsPlatform::new()))
}

/// The `VfsPath` of an absolute path.
fn vpath(path: &Path) -> VfsPath {
    VfsPath::new(local(), path).unwrap_or_else(|err| {
        panic!(
            "test setup: cannot build a path for {}: {err}",
            path.display()
        )
    })
}

/// A multi-thread runtime, like the shell's.
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("test setup: tokio runtime")
}

/// Starts `request` and drains the stream to `Finished`.
fn run(fs: &LocalFs<WindowsPlatform>, request: OperationRequest) -> Vec<OperationEvent> {
    runtime().block_on(async {
        let mut handle = fs
            .start(request)
            .await
            .unwrap_or_else(|err| panic!("start failed: {err}"));
        let mut events = Vec::new();
        loop {
            match tokio::time::timeout(Duration::from_secs(60), handle.next()).await {
                Ok(Some(event)) => {
                    let finished = matches!(event, OperationEvent::Finished(_));
                    events.push(event);
                    if finished {
                        return events;
                    }
                }
                Ok(None) => return events,
                Err(_) => panic!("the operation did not finish; events: {events:?}"),
            }
        }
    })
}

/// The single `Finished` summary, which must be last.
fn summary_of(events: &[OperationEvent]) -> OperationSummary {
    let mut found = None;
    for event in events {
        if let OperationEvent::Finished(value) = event {
            assert!(found.is_none(), "two Finished events: {events:?}");
            found = Some(value.clone());
        }
    }
    assert!(
        matches!(events.last(), Some(OperationEvent::Finished(_))),
        "Finished is not last: {events:?}"
    );
    found.unwrap_or_else(|| panic!("no Finished event: {events:?}"))
}

/// A copy request into `dest`.
fn copy_into(source: VfsPath, dest: VfsPath) -> OperationRequest {
    OperationRequest {
        kind: OperationKind::Copy,
        sources: vec![source],
        destination: Some(dest),
    }
}

/// A move request into `dest`.
fn move_into(source: VfsPath, dest: VfsPath) -> OperationRequest {
    OperationRequest {
        kind: OperationKind::Move,
        sources: vec![source],
        destination: Some(dest),
    }
}

/// A permanent delete of `source`.
fn delete_of(source: VfsPath) -> OperationRequest {
    OperationRequest {
        kind: OperationKind::DeletePermanently,
        sources: vec![source],
        destination: None,
    }
}

/// Creates a junction at `link` pointing at `target`, which needs no privilege.
fn make_junction(link: &Path, target: &Path) {
    let status = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .status()
        .expect("test setup: run cmd /C mklink /J");
    assert!(status.success(), "test setup: cannot create a junction");
}

/// Creates a file with the given attributes.
fn write_with_attributes(path: &Path, attributes: u32) {
    OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .attributes(attributes)
        .open(path)
        .unwrap_or_else(|err| panic!("test setup: create {}: {err}", path.display()));
}

#[test]
fn rename_changes_only_the_case() {
    let temp = TempDir::new().expect("test setup: temp dir");
    let file = temp.path().join("notes.txt");
    fs::write(&file, b"notes").expect("test setup: file");

    let fs = provider();
    let runtime = runtime();
    let entry = runtime
        .block_on(fs.rename(&vpath(&file), "Notes.txt"))
        .expect("a case-only rename must succeed");
    assert_eq!(entry.display_name, "Notes.txt");

    let page = runtime
        .block_on(fs.list(
            &vpath(temp.path()),
            ListOptions {
                include_hidden: true,
                follow_symlinks: false,
                cursor: None,
                limit: None,
            },
        ))
        .expect("list the folder");
    assert_eq!(
        page.entries.len(),
        1,
        "the case-only rename left a second entry"
    );
    assert_eq!(page.entries[0].display_name, "Notes.txt");
}

#[test]
fn create_dir_refuses_windows_names() {
    let temp = TempDir::new().expect("test setup: temp dir");
    let fs = provider();
    let runtime = runtime();
    let parent = vpath(temp.path());

    for (name, expected) in [
        ("con", NameRule::ReservedName),
        ("lpt1.txt", NameRule::ReservedName),
        ("a:b", NameRule::ForbiddenCharacter(':')),
        ("a?b", NameRule::ForbiddenCharacter('?')),
        ("trailing.", NameRule::TrailingDotOrSpace),
        ("trailing ", NameRule::TrailingDotOrSpace),
        ("a\\b", NameRule::Separator),
    ] {
        let result = runtime.block_on(fs.create_dir(&parent, name));
        match result {
            Err(EngineError::InvalidName { reason, .. }) => {
                assert_eq!(reason, expected, "the rule for {name:?}")
            }
            other => panic!("create_dir({name:?}) should be refused, got {other:?}"),
        }
    }
}

#[test]
fn copy_skips_a_junction_without_its_target() {
    let temp = TempDir::new().expect("test setup: temp dir");
    let src = temp.path().join("src");
    let target = temp.path().join("target");
    let dst = temp.path().join("dst");
    fs::create_dir(&src).expect("test setup: src");
    fs::create_dir(&target).expect("test setup: target");
    fs::create_dir(&dst).expect("test setup: dst");
    fs::write(target.join("keep.txt"), b"keep").expect("test setup: target file");
    make_junction(&src.join("junction"), &target);

    let events = run(&provider(), copy_into(vpath(&src), vpath(&dst)));
    let summary = summary_of(&events);
    assert_eq!(summary.failed, 0, "the copy failed: {events:?}");
    assert_eq!(
        summary.skipped, 1,
        "the junction was not skipped: {events:?}"
    );
    assert!(
        !dst.join("src/junction").exists(),
        "the junction was recreated"
    );
    assert_eq!(
        fs::read(target.join("keep.txt")).expect("the junction target was touched"),
        b"keep".to_vec()
    );
}

#[test]
fn copy_recreates_a_file_symlink() {
    let temp = TempDir::new().expect("test setup: temp dir");
    let src = temp.path().join("src");
    let dst = temp.path().join("dst");
    fs::create_dir(&src).expect("test setup: src");
    fs::create_dir(&dst).expect("test setup: dst");
    fs::write(src.join("file.txt"), b"target").expect("test setup: file");
    if let Err(err) = symlink_file("file.txt", src.join("link.txt")) {
        eprintln!("skipped: this host cannot create a file symlink: {err}");
        return;
    }

    let events = run(&provider(), copy_into(vpath(&src), vpath(&dst)));
    let summary = summary_of(&events);
    assert_eq!(summary.failed, 0, "the copy failed: {events:?}");
    assert_eq!(summary.skipped, 0, "the link was skipped: {events:?}");

    let copied = dst.join("src/link.txt");
    let target = fs::read_link(&copied).expect("the copied link");
    assert_eq!(target, PathBuf::from("file.txt"));
    assert!(
        fs::symlink_metadata(&copied)
            .expect("metadata of the copied link")
            .file_type()
            .is_symlink(),
        "the copied entry is not a link"
    );
    // Windows 11 24H2+ lets a standard user create a link but refuses to
    // traverse it (`ERROR_UNTRUSTED_MOUNT_POINT`). The link itself is what this
    // case checks; traversing it is the contract suite's separate concern.
    match fs::read(&copied) {
        Ok(bytes) => assert_eq!(bytes, b"target".to_vec()),
        Err(err) if err.raw_os_error() == Some(448) => {
            eprintln!(
                "note: this host refuses to traverse the copied link (os error 448); its target text is correct"
            );
        }
        Err(err) => panic!("reading through the copied link: {err}"),
    }
}

#[test]
fn copy_keeps_readonly_and_hidden() {
    let temp = TempDir::new().expect("test setup: temp dir");
    let src = temp.path().join("src");
    let dst = temp.path().join("dst");
    fs::create_dir(&src).expect("test setup: src");
    fs::create_dir(&dst).expect("test setup: dst");
    write_with_attributes(
        &src.join("quiet.txt"),
        FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_HIDDEN,
    );

    let events = run(&provider(), copy_into(vpath(&src), vpath(&dst)));
    let summary = summary_of(&events);
    assert_eq!(summary.failed, 0, "the copy failed: {events:?}");

    let attributes = fs::metadata(dst.join("src/quiet.txt"))
        .expect("the copied file")
        .file_attributes();
    assert_eq!(
        attributes & FILE_ATTRIBUTE_READONLY,
        FILE_ATTRIBUTE_READONLY,
        "the read-only attribute was dropped"
    );
    assert_eq!(
        attributes & FILE_ATTRIBUTE_HIDDEN,
        FILE_ATTRIBUTE_HIDDEN,
        "the hidden attribute was dropped"
    );
}

#[test]
fn delete_of_a_shared_file_reports_busy() {
    let temp = TempDir::new().expect("test setup: temp dir");
    let file = temp.path().join("locked.txt");
    fs::write(&file, b"locked").expect("test setup: file");
    let held = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&file)
        .expect("test setup: open without sharing");

    let events = run(&provider(), delete_of(vpath(&file)));
    let summary = summary_of(&events);
    assert_eq!(summary.failed, 1, "the delete should fail: {events:?}");
    assert!(
        events.iter().any(|event| matches!(
            event,
            OperationEvent::ItemFailed {
                error: EngineError::Io {
                    kind: IoKind::Busy,
                    ..
                },
                ..
            }
        )),
        "the failure is not Io {{ Busy }}: {events:?}"
    );
    drop(held);
    assert!(file.is_file(), "the file was removed despite sharing");
}

#[test]
fn delete_keeps_directory_link_targets() {
    let temp = TempDir::new().expect("test setup: temp dir");
    let outside = temp.path().join("outside");
    let second = temp.path().join("second");
    let gone = temp.path().join("gone");
    fs::create_dir(&outside).expect("test setup: outside");
    fs::create_dir(&second).expect("test setup: second");
    fs::write(outside.join("keep.txt"), b"keep").expect("test setup: outside file");
    fs::write(second.join("other.txt"), b"other").expect("test setup: second file");
    fs::create_dir(&gone).expect("test setup: gone");
    make_junction(&gone.join("junction"), &outside);
    if let Err(err) = symlink_dir(&second, gone.join("link")) {
        eprintln!("skipped: this host cannot create a directory symlink: {err}");
        return;
    }

    let events = run(&provider(), delete_of(vpath(&gone)));
    let summary = summary_of(&events);
    assert_eq!(summary.failed, 0, "the delete failed: {events:?}");

    assert!(!gone.exists(), "the deleted folder is still there");
    assert_eq!(
        fs::read(outside.join("keep.txt")).expect("the junction target was deleted"),
        b"keep".to_vec()
    );
    assert_eq!(
        fs::read(second.join("other.txt")).expect("the symlink target was deleted"),
        b"other".to_vec()
    );
}

#[test]
fn move_into_its_own_folder_is_a_noop() {
    let temp = TempDir::new().expect("test setup: temp dir");
    let file = temp.path().join("f.txt");
    fs::write(&file, b"f").expect("test setup: file");

    let events = run(&provider(), move_into(vpath(&file), vpath(temp.path())));
    let summary = summary_of(&events);
    assert_eq!(summary.failed, 0, "the no-op move failed: {events:?}");
    assert_eq!(summary.completed.len(), 1);
    assert_eq!(
        fs::read(&file).expect("the file is gone after a no-op move"),
        b"f".to_vec()
    );
}

#[test]
#[ignore = "needs a second volume; set MORPH_XVOL_DIR to a directory on it"]
fn cross_volume_move_manual() {
    let Some(other) = std::env::var_os("MORPH_XVOL_DIR") else {
        panic!("MORPH_XVOL_DIR must name a directory on a second volume");
    };
    let other = PathBuf::from(other);
    assert!(
        other.is_dir(),
        "MORPH_XVOL_DIR does not name a directory: {}",
        other.display()
    );

    let temp = TempDir::new().expect("test setup: temp dir");
    let source = temp.path().join("cross.bin");
    let bytes: Vec<u8> = (0..4096 * 2 + 3).map(|byte| byte as u8).collect();
    fs::write(&source, &bytes).expect("test setup: source file");

    let events = run(&provider(), move_into(vpath(&source), vpath(&other)));
    let summary = summary_of(&events);
    assert_eq!(summary.failed, 0, "the move failed: {events:?}");

    let moved = other.join("cross.bin");
    assert_eq!(
        fs::read(&moved).expect("the copy on the second volume is missing"),
        bytes,
        "the copy differs from the source"
    );
    assert!(!source.exists(), "the source survived the move");
    fs::remove_file(&moved).expect("cleanup: remove the copied file");
}

/// Requirement 25.5: a replacement is atomic on NTFS.
///
/// A concurrent reader sees either the old file or one of the two complete new
/// files, never a partially written target, and no same-directory temporary
/// survives the replacement.
#[test]
fn replace_is_atomic_and_leaves_no_temporary() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let temp = TempDir::new().expect("test setup: temp dir");
    let dir = temp.path();
    let target = dir.join("x.txt");
    let old = b"old contents".to_vec();
    fs::write(&target, &old).expect("test setup: target");

    let first = vec![b'a'; 256 * 1024];
    let second = vec![b'b'; 256 * 1024];
    let stop = Arc::new(AtomicBool::new(false));
    let observed = Arc::new(std::sync::Mutex::new(Vec::<usize>::new()));

    let reader_path = target.clone();
    let reader_stop = Arc::clone(&stop);
    let reader_observed = Arc::clone(&observed);
    let old_len = old.len();
    let expected_first = first.clone();
    let expected_second = second.clone();
    let reader = std::thread::spawn(move || {
        while !reader_stop.load(Ordering::Relaxed) {
            if let Ok(bytes) = fs::read(&reader_path) {
                let complete =
                    bytes == expected_first || bytes == expected_second || bytes.len() == old_len;
                if !complete {
                    reader_observed
                        .lock()
                        .expect("the observation list")
                        .push(bytes.len());
                }
            }
        }
    });

    let store = provider();
    let dir_path = vpath(dir);
    for bytes in [&first, &second, &first] {
        runtime()
            .block_on(store.write_file(&dir_path, "x.txt", bytes, engine_core::WriteMode::Replace))
            .unwrap_or_else(|err| panic!("replace failed: {err}"));
    }
    stop.store(true, Ordering::Relaxed);
    reader.join().expect("the reader thread");

    assert_eq!(
        fs::read(&target).expect("the target after the replacements"),
        first,
        "the last replacement is not on disk"
    );
    let partial = observed.lock().expect("the observation list").clone();
    assert!(
        partial.is_empty(),
        "a concurrent reader saw partial files of {partial:?} bytes"
    );

    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("the folder after the replacements")
        .map(|entry| {
            entry
                .expect("a folder entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    assert_eq!(names, vec!["x.txt".to_owned()]);
}
