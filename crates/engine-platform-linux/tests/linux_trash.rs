//! Requirements 18.3, 18.4, 18.6, 18.7, 18.10, 20.7, 25.2: Trash on Linux,
//! in child processes.
//!
//! A test cannot set `XDG_DATA_HOME` for itself — `std::env::set_var` is
//! `unsafe` in edition 2024 and this crate forbids `unsafe` — and it must never
//! fill the real Trash of whoever runs the suite. So each test re-runs its own
//! binary with `--exact <name>`, `MORPH_TRASH_CHILD=1`, the fixture directory
//! in `MORPH_TRASH_CHILD_DIR`, and `XDG_DATA_HOME` inside the fixture's own
//! temporary directory. The child trashes through `LocalFs`, exactly as the
//! shell does; the parent asserts on what is left on disk.
//!
//! Every fixture lives in a `tempfile::TempDir`, so a successful run removes
//! it. The `/dev/shm` test removes the per-volume trash entries it created and
//! leaves anything that was already there alone.

#![cfg(target_os = "linux")]

use std::ffi::{OsStr, OsString};
use std::fs::{self, symlink_metadata};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

use engine_core::{
    EngineError, Entry, OperationEvent, OperationKind, OperationRequest, ProviderId, Result, Vfs,
    VfsPath,
};
use engine_fs_local::provider::LocalFs;
use engine_platform_linux::LinuxPlatform;
use tempfile::TempDir;

/// Set in the child process that does the real Trash work.
const CHILD_ENV: &str = "MORPH_TRASH_CHILD";

/// The fixture directory the parent hands to the child.
const FIXTURE_ENV: &str = "MORPH_TRASH_CHILD_DIR";

/// The per-volume trash location every freedesktop.org implementation uses.
const SHM: &str = "/dev/shm";

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn local() -> ProviderId {
    ProviderId::new("local")
}

fn provider() -> LocalFs<LinuxPlatform> {
    LocalFs::new(local(), Arc::new(LinuxPlatform::new()))
}

/// Whether this process is the child a test started.
fn in_child() -> bool {
    std::env::var_os(CHILD_ENV).is_some()
}

/// The fixture directory the parent handed over, as the child sees it.
fn fixture_dir() -> PathBuf {
    let dir = std::env::var_os(FIXTURE_ENV).expect("a child is given its fixture directory");
    fs::canonicalize(dir).expect("test setup: canonical fixture directory")
}

/// The user ID, which names the per-volume trash.
fn current_uid() -> u32 {
    rustix::process::getuid().as_raw()
}

/// Trashes `path` through `LocalFs`, the way the shell does.
fn trash_through_provider(path: &Path) {
    let fs = provider();
    let target = VfsPath::new(local(), path).expect("test setup: the path is absolute");
    let runtime = tokio::runtime::Runtime::new().expect("test setup: tokio runtime");
    runtime.block_on(async {
        let mut handle = fs
            .start(OperationRequest {
                kind: OperationKind::Trash,
                sources: vec![target],
                destination: None,
            })
            .await
            .expect("a Trash of one existing entry must start");
        let mut summary = None;
        while let Some(event) = handle.next().await {
            if let OperationEvent::Finished(finished) = event {
                summary = Some(finished);
            }
        }
        let summary = summary.expect("every operation ends with Finished");
        assert_eq!(summary.failed, 0, "no Item may fail");
        assert_eq!(summary.completed.len(), 1, "one Item must complete");
        assert!(
            summary.completed[0].result.is_none(),
            "a Trash reports no result"
        );
    });
}

/// Runs `name` in a child process, with the child marker and `envs`.
fn run_child(name: &str, envs: &[(&str, &OsStr)]) -> Output {
    let exe = std::env::current_exe().expect("test setup: the test binary");
    let mut command = Command::new(exe);
    command.arg("--exact").arg(name).env(CHILD_ENV, "1");
    for (key, value) in envs {
        command.env(key, value);
    }
    command.output().expect("test setup: run the child")
}

/// Fails with the child's own output unless it exited successfully.
fn assert_succeeded(name: &str, output: &Output) {
    assert!(
        output.status.success(),
        "the child running `{name}` failed: {}\n--- stdout ---\n{}\n--- stderr ---\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The bytes a `.trashinfo` `Path=` value stands for.
///
/// The freedesktop.org specification percent-encodes every path component, so
/// a fixture whose name holds a space still yields the original path.
fn percent_decoded(value: &str) -> Vec<u8> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escape = bytes
            .get(index + 1..index + 3)
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        match (bytes[index], escape) {
            (b'%', Some(byte)) => {
                decoded.push(byte);
                index += 3;
            }
            (byte, _) => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    decoded
}

/// The data home the parent gave this child through `XDG_DATA_HOME`.
fn xdg_data_home() -> PathBuf {
    let value = std::env::var_os("XDG_DATA_HOME").expect("a child is given an XDG data home");
    fs::canonicalize(value).expect("test setup: canonical XDG data home")
}

/// Sets an explicit `DeletionDate` on one `.trashinfo` file.
///
/// Two trashings in the same second would otherwise give twin items the same
/// recorded time, which makes the newest-item choice depend on list order.
fn set_deletion_date(info: &Path, date: &str) {
    let text = fs::read_to_string(info)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", info.display()));
    let path_line = text
        .lines()
        .find(|line| line.starts_with("Path="))
        .unwrap_or_else(|| panic!("no Path= line in {}: {text:?}", info.display()));
    fs::write(
        info,
        format!("[Trash Info]\n{path_line}\nDeletionDate={date}\n"),
    )
    .unwrap_or_else(|err| panic!("cannot write {}: {err}", info.display()));
}

/// Restores one entry through `LocalFs`, the way the shell does.
fn restore_through_provider(path: &Path) -> Result<Entry> {
    let fs = provider();
    let target = VfsPath::new(local(), path).expect("test setup: the path is absolute");
    let runtime = tokio::runtime::Runtime::new().expect("test setup: tokio runtime");
    runtime.block_on(fs.restore_from_trash(&target))
}

/// The original path a `.trashinfo` file in `info_dir` records.
fn trashed_original(info_dir: &Path, name: &str) -> PathBuf {
    let info = info_dir.join(format!("{name}.trashinfo"));
    let text = fs::read_to_string(&info)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", info.display()));
    assert!(
        text.starts_with("[Trash Info]"),
        "{} is not a .trashinfo file: {text:?}",
        info.display()
    );
    let value = text
        .lines()
        .find_map(|line| line.strip_prefix("Path="))
        .unwrap_or_else(|| panic!("no Path= line in {}: {text:?}", info.display()));
    PathBuf::from(OsString::from_vec(percent_decoded(value)))
}

// ---------------------------------------------------------------------------
// The home trash
// ---------------------------------------------------------------------------

/// Requirement 18.7: a trashed file is in `$XDG_DATA_HOME/Trash/files`, with a
/// `.trashinfo` whose `Path=` is the original path.
#[test]
fn trash_moves_a_file_into_the_home_trash() {
    if in_child() {
        let file = fixture_dir().join("notes.txt");
        fs::write(&file, b"trash me\n").expect("test setup: write the file");
        trash_through_provider(&file);
        assert!(
            symlink_metadata(&file).is_err(),
            "the entry must have left its folder"
        );
        return;
    }

    let dir = TempDir::new().expect("test setup: temp dir");
    let root = fs::canonicalize(dir.path()).expect("test setup: canonical temp dir");
    // On the fixture's own filesystem, so the entry and the home trash share a
    // device and the home trash is used.
    let data_home = root.join("xdg");
    fs::create_dir(&data_home).expect("test setup: data home");

    let output = run_child(
        "trash_moves_a_file_into_the_home_trash",
        &[
            ("XDG_DATA_HOME", data_home.as_os_str()),
            (FIXTURE_ENV, root.as_os_str()),
        ],
    );
    assert_succeeded("trash_moves_a_file_into_the_home_trash", &output);

    let original = root.join("notes.txt");
    assert!(
        symlink_metadata(&original).is_err(),
        "the original must be gone"
    );
    let trashed = data_home.join("Trash/files/notes.txt");
    assert_eq!(
        fs::read(&trashed).expect("the file must be in the Trash"),
        b"trash me\n",
        "the Trash must keep the content"
    );
    assert_eq!(
        trashed_original(&data_home.join("Trash/info"), "notes.txt"),
        original,
        "the .trashinfo must name the original path"
    );
}

/// Undo: a trashed file comes back, byte for byte, and a second restore
/// finds nothing left to restore.
#[test]
fn restore_puts_a_trashed_file_back_where_it_was() {
    if in_child() {
        let file = fixture_dir().join("notes.txt");
        fs::write(&file, b"bring me back\n").expect("test setup: write the file");
        trash_through_provider(&file);
        assert!(symlink_metadata(&file).is_err(), "it must be in the Trash");

        let fs_provider = provider();
        let target = VfsPath::new(local(), &file).expect("test setup: absolute path");
        let runtime = tokio::runtime::Runtime::new().expect("test setup: tokio runtime");
        runtime.block_on(async {
            let entry = fs_provider
                .restore_from_trash(&target)
                .await
                .expect("a trashed file must restore");
            assert_eq!(entry.display_name, "notes.txt");
            // Nothing from there is left in the Trash.
            assert!(fs_provider.restore_from_trash(&target).await.is_err());
        });
        assert_eq!(
            fs::read(&file).expect("the file must be back"),
            b"bring me back\n"
        );
        return;
    }

    let dir = TempDir::new().expect("test setup: temp dir");
    let root = fs::canonicalize(dir.path()).expect("test setup: canonical temp dir");
    let data_home = root.join("xdg");
    fs::create_dir(&data_home).expect("test setup: data home");
    let output = run_child(
        "restore_puts_a_trashed_file_back_where_it_was",
        &[
            ("XDG_DATA_HOME", data_home.as_os_str()),
            (FIXTURE_ENV, root.as_os_str()),
        ],
    );
    assert_succeeded("restore_puts_a_trashed_file_back_where_it_was", &output);
}

/// Undo never replaces: a file created after the Trash move stays at the
/// original path and the restore is `AlreadyExists`.
#[test]
fn restore_collision_is_already_exists() {
    if in_child() {
        let file = fixture_dir().join("collision.txt");
        fs::write(&file, b"trashed first\n").expect("test setup: write the file");
        trash_through_provider(&file);
        fs::write(&file, b"replacement\n").expect("test setup: take the name");

        let error = restore_through_provider(&file).expect_err("restore must refuse a collision");
        let target = VfsPath::new(local(), &file).expect("test setup: absolute path");
        assert!(
            matches!(&error, EngineError::AlreadyExists { path } if path == &target),
            "unexpected error: {error:?}"
        );
        assert_eq!(
            fs::read(&file).expect("the replacement must survive"),
            b"replacement\n"
        );
        return;
    }

    let dir = TempDir::new().expect("test setup: temp dir");
    let root = fs::canonicalize(dir.path()).expect("test setup: canonical temp dir");
    let data_home = root.join("xdg");
    fs::create_dir(&data_home).expect("test setup: data home");
    let output = run_child(
        "restore_collision_is_already_exists",
        &[
            ("XDG_DATA_HOME", data_home.as_os_str()),
            (FIXTURE_ENV, root.as_os_str()),
        ],
    );
    assert_succeeded("restore_collision_is_already_exists", &output);

    assert_eq!(
        fs::read(root.join("collision.txt")).expect("the replacement must survive"),
        b"replacement\n"
    );
    let trash = data_home.join("Trash");
    assert_eq!(
        fs::read(trash.join("files/collision.txt")).expect("the item must stay trashed"),
        b"trashed first\n"
    );
    assert!(
        trash.join("info/collision.txt.trashinfo").is_file(),
        "the trashed item must keep its .trashinfo"
    );
}

/// Two items came from one path: one restores, the other stays in the Trash.
///
/// Both `DeletionDate` values are written explicitly, so a build of `trash`
/// that parses them has a clear newest item. The pure newest-choice rule is
/// unit-tested in `trash.rs`; this end-to-end test must also hold in this
/// workspace's build, where the crate reports no deletion times at all.
#[test]
fn restore_handles_twin_items_without_losing_the_other() {
    if in_child() {
        let file = fixture_dir().join("twin.txt");
        fs::write(&file, b"older\n").expect("test setup: write the first file");
        trash_through_provider(&file);
        fs::write(&file, b"newer\n").expect("test setup: write the second file");
        trash_through_provider(&file);

        let info = xdg_data_home().join("Trash/info");
        set_deletion_date(&info.join("twin.txt.trashinfo"), "2001-01-01T00:00:00");
        set_deletion_date(&info.join("twin.txt.2.trashinfo"), "2024-01-01T00:00:00");

        let files = xdg_data_home().join("Trash/files");
        assert_eq!(
            fs::read(files.join("twin.txt")).expect("the first item is in the Trash"),
            b"older\n"
        );
        assert_eq!(
            fs::read(files.join("twin.txt.2")).expect("the second item is in the Trash"),
            b"newer\n"
        );

        let entry = restore_through_provider(&file).expect("one twin must restore");
        assert_eq!(entry.display_name, "twin.txt");
        let first_left = symlink_metadata(files.join("twin.txt")).is_ok();
        let second_left = symlink_metadata(files.join("twin.txt.2")).is_ok();
        assert!(
            first_left ^ second_left,
            "exactly one twin must leave the Trash"
        );
        let restored: &[u8] = if first_left { b"newer\n" } else { b"older\n" };
        let remaining_name = if first_left { "twin.txt" } else { "twin.txt.2" };
        let remaining: &[u8] = if first_left { b"older\n" } else { b"newer\n" };
        assert_eq!(
            fs::read(&file)
                .expect("the chosen bytes must come back")
                .as_slice(),
            restored
        );
        assert_eq!(
            fs::read(files.join(remaining_name))
                .expect("the other twin must stay")
                .as_slice(),
            remaining
        );
        return;
    }

    let dir = TempDir::new().expect("test setup: temp dir");
    let root = fs::canonicalize(dir.path()).expect("test setup: canonical temp dir");
    let data_home = root.join("xdg");
    fs::create_dir(&data_home).expect("test setup: data home");
    let output = run_child(
        "restore_handles_twin_items_without_losing_the_other",
        &[
            ("XDG_DATA_HOME", data_home.as_os_str()),
            (FIXTURE_ENV, root.as_os_str()),
        ],
    );
    assert_succeeded(
        "restore_handles_twin_items_without_losing_the_other",
        &output,
    );

    let original = fs::read(root.join("twin.txt")).expect("one twin must come back");
    let trash = data_home.join("Trash/files");
    let first_left = trash.join("twin.txt").is_file();
    let second_left = trash.join("twin.txt.2").is_file();
    assert!(
        first_left ^ second_left,
        "exactly one twin must be restored"
    );
    let expected_restored: &[u8] = if first_left { b"newer\n" } else { b"older\n" };
    let remaining_name = if first_left { "twin.txt" } else { "twin.txt.2" };
    let expected_remaining: &[u8] = if first_left { b"older\n" } else { b"newer\n" };
    assert_eq!(original.as_slice(), expected_restored);
    assert_eq!(
        fs::read(trash.join(remaining_name))
            .expect("the other twin must stay")
            .as_slice(),
        expected_remaining
    );
}

/// A name with spaces, percent escapes and non-ASCII characters round-trips
/// through the `.trashinfo` encoding and back.
#[test]
fn trash_and_restore_a_name_with_special_characters() {
    let name = "odd name %# é.txt";

    if in_child() {
        let file = fixture_dir().join(name);
        fs::write(&file, b"special name\n").expect("test setup: write the file");
        trash_through_provider(&file);
        assert!(
            symlink_metadata(&file).is_err(),
            "the entry must have left its folder"
        );
        assert_eq!(
            trashed_original(&xdg_data_home().join("Trash/info"), name),
            file,
            "the .trashinfo must decode to the original name"
        );

        let entry = restore_through_provider(&file).expect("the item must restore");
        assert_eq!(entry.display_name, name);
        assert_eq!(
            fs::read(&file).expect("the file must be back"),
            b"special name\n"
        );
        return;
    }

    let dir = TempDir::new().expect("test setup: temp dir");
    let root = fs::canonicalize(dir.path()).expect("test setup: canonical temp dir");
    let data_home = root.join("xdg");
    fs::create_dir(&data_home).expect("test setup: data home");
    let output = run_child(
        "trash_and_restore_a_name_with_special_characters",
        &[
            ("XDG_DATA_HOME", data_home.as_os_str()),
            (FIXTURE_ENV, root.as_os_str()),
        ],
    );
    assert_succeeded("trash_and_restore_a_name_with_special_characters", &output);
    assert_eq!(
        fs::read(root.join(name)).expect("the file must be back"),
        b"special name\n"
    );
}

/// Requirement 18.10: a link is trashed as the link, and its target stays.
#[test]
fn trash_moves_a_link_and_keeps_its_target() {
    if in_child() {
        let dir = fixture_dir();
        let target = dir.join("target.txt");
        fs::write(&target, b"keep me\n").expect("test setup: write the target");
        let link = dir.join("shortcut.txt");
        symlink(&target, &link).expect("test setup: create the link");

        trash_through_provider(&link);
        assert!(
            symlink_metadata(&link).is_err(),
            "the link must have left its folder"
        );
        assert_eq!(
            fs::read(&target).expect("the target must survive"),
            b"keep me\n",
            "the target must keep its content"
        );
        return;
    }

    let dir = TempDir::new().expect("test setup: temp dir");
    let root = fs::canonicalize(dir.path()).expect("test setup: canonical temp dir");
    let data_home = root.join("xdg");
    fs::create_dir(&data_home).expect("test setup: data home");

    let output = run_child(
        "trash_moves_a_link_and_keeps_its_target",
        &[
            ("XDG_DATA_HOME", data_home.as_os_str()),
            (FIXTURE_ENV, root.as_os_str()),
        ],
    );
    assert_succeeded("trash_moves_a_link_and_keeps_its_target", &output);

    let target = root.join("target.txt");
    assert_eq!(
        fs::read(&target).expect("the target must survive"),
        b"keep me\n"
    );
    let trashed = data_home.join("Trash/files/shortcut.txt");
    let metadata = symlink_metadata(&trashed).expect("the link must be in the Trash");
    assert!(
        metadata.file_type().is_symlink(),
        "the Trash must hold the link itself"
    );
    assert_eq!(
        fs::read_link(&trashed).expect("the trashed link must be readable"),
        target
    );
    assert_eq!(
        trashed_original(&data_home.join("Trash/info"), "shortcut.txt"),
        root.join("shortcut.txt"),
        "the .trashinfo must name the link's original path"
    );
}

// ---------------------------------------------------------------------------
// Another device
// ---------------------------------------------------------------------------

/// Requirement 18.4: an entry on another device goes into that mount's
/// per-volume trash, not into the home trash, and comes back from there.
#[test]
fn trash_uses_the_per_volume_trash_on_another_device() {
    if in_child() {
        let file = fixture_dir().join("shared.bin");
        fs::write(&file, b"on another device\n").expect("test setup: write the file");
        trash_through_provider(&file);
        assert!(
            symlink_metadata(&file).is_err(),
            "the entry must have left its folder"
        );
        let trashed = Path::new(SHM)
            .join(format!(".Trash-{}", current_uid()))
            .join("files/shared.bin");
        assert_eq!(
            fs::read(&trashed)
                .unwrap_or_else(|err| panic!("cannot read {}: {err}", trashed.display())),
            b"on another device\n",
            "the entry must be in the per-volume trash at {}",
            trashed.display()
        );

        let entry = restore_through_provider(&file).expect("the per-volume item must restore");
        assert_eq!(entry.display_name, "shared.bin");
        assert_eq!(
            fs::read(&file).expect("the file must be back on the other device"),
            b"on another device\n"
        );
        return;
    }

    let dir = TempDir::new().expect("test setup: temp dir");
    let root = fs::canonicalize(dir.path()).expect("test setup: canonical temp dir");
    let shm = Path::new(SHM);
    if !shm.is_dir() {
        println!("skipped: {SHM} is not a directory, so there is no second device to test");
        return;
    }
    let device = |path: &Path| {
        fs::metadata(path)
            .unwrap_or_else(|err| panic!("cannot stat {}: {err}", path.display()))
            .dev()
    };
    if device(&root) == device(shm) {
        println!(
            "skipped: {SHM} is on the same device as {}, so no cross-device Trash can be tested",
            root.display()
        );
        return;
    }

    // The data home stays on the fixture's filesystem: only the entry is on
    // the other device.
    let data_home = root.join("xdg");
    fs::create_dir(&data_home).expect("test setup: data home");
    let per_volume = shm.join(format!(".Trash-{}", current_uid()));
    let existed = symlink_metadata(&per_volume).is_ok();
    let child_dir = shm.join(format!("morph-trash-child-{}", std::process::id()));
    fs::create_dir(&child_dir).expect("test setup: fixture directory on the second device");

    let output = run_child(
        "trash_uses_the_per_volume_trash_on_another_device",
        &[
            ("XDG_DATA_HOME", data_home.as_os_str()),
            (FIXTURE_ENV, child_dir.as_os_str()),
        ],
    );

    // The child restores the file before the parent removes the fixture.
    let restored = fs::read(child_dir.join("shared.bin")).ok();

    // Remove only what this test created there, whether or not it succeeded.
    let _ = fs::remove_file(per_volume.join("files/shared.bin"));
    let _ = fs::remove_file(per_volume.join("info/shared.bin.trashinfo"));
    if !existed {
        for dir in ["files", "info", ""] {
            let _ = fs::remove_dir(per_volume.join(dir));
        }
    }
    let _ = fs::remove_dir(&child_dir);

    assert_succeeded("trash_uses_the_per_volume_trash_on_another_device", &output);
    assert_eq!(
        restored.as_deref(),
        Some(&b"on another device\n"[..]),
        "the per-volume item must come back with its bytes"
    );
    assert!(
        symlink_metadata(data_home.join("Trash/files/shared.bin")).is_err(),
        "the entry must not have been copied into the home trash"
    );
}
