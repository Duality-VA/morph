//! Requirements 14.4, 16.2, 19.3, 19.5, 25.4: the operation engine on a real
//! Linux disk.
//!
//! Each test builds its own `tempfile::TempDir`, drives `LocalFs` exactly as
//! the shell does, and asserts on what is left on disk. The cross-device test
//! uses `/dev/shm` and skips with a printed reason when it is on the same
//! device.

#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use engine_core::{
    OperationEvent, OperationKind, OperationRequest, OperationSummary, ProviderId, Vfs, VfsPath,
    WriteMode,
};
use engine_fs_local::provider::LocalFs;
use engine_fs_local::testing::{CountingPlatform, PlatformOp};
use engine_platform_linux::LinuxPlatform;
use rustix::fs::{FileType, Mode, mknodat};
use tempfile::TempDir;

/// The provider id every test uses.
fn local() -> ProviderId {
    ProviderId::new("linux-ops")
}

/// A provider over the real filesystem.
fn provider() -> LocalFs<LinuxPlatform> {
    LocalFs::new(local(), Arc::new(LinuxPlatform::new()))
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

/// A current-thread runtime.
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test setup: tokio runtime")
}

/// Starts `request` and drains the stream to `Finished`.
fn run<V: Vfs>(fs: &V, request: OperationRequest) -> Vec<OperationEvent> {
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

/// Creates a FIFO, which `open_read` must never open.
fn make_fifo(path: &Path) {
    mknodat(
        rustix::fs::CWD,
        path,
        FileType::Fifo,
        Mode::from_bits_truncate(0o644),
        0,
    )
    .unwrap_or_else(|err| panic!("test setup: cannot create {}: {err}", path.display()));
}

/// The device a path lives on.
fn device_of(path: &Path) -> u64 {
    fs::metadata(path)
        .unwrap_or_else(|err| panic!("test setup: stat {}: {err}", path.display()))
        .dev()
}

#[test]
fn copy_skips_a_fifo_and_never_opens_it() {
    let temp = TempDir::new().expect("test setup: temp dir");
    let src = temp.path().join("src");
    let dst = temp.path().join("dst");
    fs::create_dir(&src).expect("test setup: src");
    fs::create_dir(&dst).expect("test setup: dst");
    fs::write(src.join("keep.txt"), b"keep").expect("test setup: sibling file");
    make_fifo(&src.join("pipe"));

    let counting = Arc::new(CountingPlatform::new(LinuxPlatform::new()));
    let provider = LocalFs::new(local(), Arc::clone(&counting));

    let events = run(&provider, copy_into(vpath(&src), vpath(&dst)));
    let summary = summary_of(&events);
    assert_eq!(summary.failed, 0, "a copy failed: {events:?}");
    assert_eq!(summary.skipped, 1, "the FIFO was not skipped: {events:?}");

    assert_eq!(
        fs::read(dst.join("src/keep.txt")).expect("the sibling was not copied"),
        b"keep".to_vec()
    );
    assert!(
        !dst.join("src/pipe").exists(),
        "the FIFO was recreated as a file"
    );

    let opened = counting.paths(PlatformOp::OpenRead);
    assert!(
        !opened.iter().any(|path| path == &src.join("pipe")),
        "the FIFO was opened: {opened:?}"
    );
}

#[test]
fn move_across_devices_leaves_one_copy() {
    let temp = TempDir::new().expect("test setup: temp dir");
    let Ok(shm) = TempDir::new_in("/dev/shm") else {
        eprintln!("skipped: /dev/shm is not available");
        return;
    };
    if device_of(temp.path()) == device_of(shm.path()) {
        eprintln!("skipped: /dev/shm is on the fixture's device");
        return;
    }

    let source = shm.path().join("f.bin");
    let bytes: Vec<u8> = (0..4096 * 3 + 1).map(|byte| byte as u8).collect();
    fs::write(&source, &bytes).expect("test setup: source file");
    let dst = temp.path().join("dst");
    fs::create_dir(&dst).expect("test setup: dst");

    let events = run(&provider(), move_into(vpath(&source), vpath(&dst)));
    let summary = summary_of(&events);
    assert_eq!(summary.failed, 0, "the move failed: {events:?}");

    assert_eq!(
        fs::read(dst.join("f.bin")).expect("the copy is missing"),
        bytes,
        "the copy differs from the source"
    );
    assert!(
        !source.exists(),
        "the source survived a successful cross-device move"
    );
}

#[test]
fn delete_keeps_link_targets() {
    let temp = TempDir::new().expect("test setup: temp dir");
    let target = temp.path().join("target.txt");
    let outside = temp.path().join("outside");
    let gone = temp.path().join("gone");
    fs::write(&target, b"keep").expect("test setup: target");
    fs::create_dir(&outside).expect("test setup: outside");
    fs::write(outside.join("file.txt"), b"outside").expect("test setup: outside file");
    fs::create_dir(&gone).expect("test setup: gone");

    symlink("../target.txt", gone.join("relative")).expect("test setup: relative link");
    symlink(&target, gone.join("absolute")).expect("test setup: absolute link");
    symlink(&outside, gone.join("directory")).expect("test setup: directory link");

    let events = run(&provider(), delete_of(vpath(&gone)));
    let summary = summary_of(&events);
    assert_eq!(summary.failed, 0, "the delete failed: {events:?}");

    assert!(!gone.exists(), "the deleted directory is still there");
    assert_eq!(
        fs::read(&target).expect("the link target was deleted"),
        b"keep".to_vec()
    );
    assert!(
        outside.join("file.txt").is_file(),
        "a link target's contents were deleted"
    );
}

#[test]
fn delete_removes_a_readonly_file() {
    let temp = TempDir::new().expect("test setup: temp dir");
    let file = temp.path().join("ro.txt");
    fs::write(&file, b"read-only").expect("test setup: file");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o444))
        .expect("test setup: read-only mode");

    let events = run(&provider(), delete_of(vpath(&file)));
    let summary = summary_of(&events);
    assert_eq!(summary.failed, 0, "the delete failed: {events:?}");
    assert!(!file.exists(), "the read-only file survived");
}

#[test]
#[ignore = "needs a second volume; set MORPH_XVOL_DIR to a directory on it"]
fn cross_volume_move_manual() {
    let Some(other) = std::env::var_os("MORPH_XVOL_DIR") else {
        panic!("MORPH_XVOL_DIR must name a directory on a second volume");
    };
    let other = std::path::PathBuf::from(other);
    assert!(
        other.is_dir(),
        "MORPH_XVOL_DIR does not name a directory: {}",
        other.display()
    );

    let temp = TempDir::new().expect("test setup: temp dir");
    if device_of(temp.path()) == device_of(&other) {
        panic!(
            "MORPH_XVOL_DIR is on the same device as the temporary directory; it must be a second volume"
        );
    }

    let source = temp.path().join("cross.bin");
    let bytes: Vec<u8> = (0..4096 * 2 + 3).map(|byte| byte as u8).collect();
    fs::write(&source, &bytes).expect("test setup: source file");

    let events = run(&provider(), move_into(vpath(&source), vpath(&other)));
    let summary = summary_of(&events);
    assert_eq!(summary.failed, 0, "the move failed: {events:?}");

    let moved = other.join("cross.bin");
    let copy = fs::read(&moved).expect("the copy on the second volume is missing");
    assert_eq!(copy, bytes, "the copy differs from the source");
    assert!(!source.exists(), "the source survived the move");

    // Leave the second volume as it was.
    fs::remove_file(&moved).expect("cleanup: remove the copied file");
}

/// Requirement 25.5: a replacement swaps the directory entry atomically.
///
/// A hard link and an already-open handle keep the old bytes, which shows the
/// implementation renamed a same-directory temporary over the target instead of
/// rewriting the file in place. A concurrent reader never observes a partial
/// file, and no temporary sibling survives.
#[test]
fn replace_swaps_the_directory_entry_atomically() {
    use std::io::Read;
    use std::sync::atomic::{AtomicBool, Ordering};

    let temp = TempDir::new().expect("test setup: temp dir");
    let dir = temp.path();
    let target = dir.join("x.txt");
    let old = b"old contents".to_vec();
    fs::write(&target, &old).expect("test setup: target");
    let alias = dir.join("alias.txt");
    fs::hard_link(&target, &alias).expect("test setup: hard link");
    let mut held = fs::File::open(&target).expect("test setup: open handle");

    // Two whole contents large enough that a non-atomic writer would expose a
    // partial file to the reader thread.
    let first = vec![b'a'; 256 * 1024];
    let second = vec![b'b'; 256 * 1024];
    let stop = Arc::new(AtomicBool::new(false));
    let observed = Arc::new(std::sync::Mutex::new(Vec::<usize>::new()));

    let reader_path = target.clone();
    let reader_stop = Arc::clone(&stop);
    let reader_observed = Arc::clone(&observed);
    let old_len = old.len();
    let reader = std::thread::spawn(move || {
        while !reader_stop.load(Ordering::Relaxed) {
            if let Ok(bytes) = fs::read(&reader_path) {
                let complete = bytes == vec![b'a'; 256 * 1024]
                    || bytes == vec![b'b'; 256 * 1024]
                    || bytes.len() == old_len;
                if !complete {
                    reader_observed
                        .lock()
                        .expect("the observation list")
                        .push(bytes.len());
                }
            }
        }
    });

    let fs_provider = provider();
    let dir_path = vpath(dir);
    for bytes in [&first, &second, &first] {
        runtime()
            .block_on(fs_provider.write_file(&dir_path, "x.txt", bytes, WriteMode::Replace))
            .unwrap_or_else(|err| panic!("replace failed: {err}"));
    }
    stop.store(true, Ordering::Relaxed);
    reader.join().expect("the reader thread");

    assert_eq!(
        fs::read(&target).expect("the target after the replacements"),
        first,
        "the last replacement is not on disk"
    );
    assert_eq!(
        fs::read(&alias).expect("the hard link"),
        old,
        "a replacement rewrote the file in place instead of swapping the directory entry"
    );
    let mut held_bytes = Vec::new();
    held.read_to_end(&mut held_bytes).expect("the open handle");
    assert_eq!(
        held_bytes, old,
        "an already-open handle saw the replacement"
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
    assert_eq!(names, vec!["alias.txt".to_owned(), "x.txt".to_owned()]);
}
