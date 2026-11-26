//! Requirements 18.8, 18.10 and 25.3: what the Recycle Bin really does with
//! what the engine hands it.
//!
//! Four things are only observable on a real Windows machine, so this file is
//! gated behind `MORPH_WINDOWS_TRASH_TESTS` — the VM harness
//! (`./tests/vm/windows/vm.sh test`) always sets it, the dev-machine tool sets it
//! only for its Recycle Bin group (`tests/windows/windows-test.mjs test --trash`)
//! because a confirmation dialog may need a person at the desktop, and anywhere
//! else each test skips with a printed reason rather than rewriting the registry:
//!
//! - the **round trip**: an entry trashed through `LocalFs` appears in the
//!   Recycle Bin under its own name and original parent, and can be purged from
//!   there by exactly that item;
//! - the **pinning tests** of design §8.3: a Recycle Bin that is disabled for
//!   the volume, and one whose capacity is smaller than the entry, make the
//!   platform refuse with `Unsupported { operation: "trash" }` before the shell
//!   is called, so the entry stays. The pre-check exists because the shell
//!   deletes both permanently and reports success — the observation that task
//!   11.5 exists for, recorded in `docs/specs/engine.md` §7.2;
//! - the **unit of `MaxCapacity`**, pinned from both sides: a 2 MiB entry
//!   against one megabyte of capacity is refused, and a 64 KiB entry under the
//!   same capacity is recycled. The value is in megabytes; an earlier version
//!   read it as bytes, so the small fixture was recycled and the test failed
//!   while hiding the permanent delete the too-large policy performs;
//! - **directories are measured by their tree**: a 3 MiB tree under one
//!   megabyte of capacity is refused and stays, a 64 KiB tree under the same
//!   capacity is recycled. A Windows 11 26200 laptop showed the shell
//!   permanently deleting the oversized tree and reporting success — with the
//!   delete-confirmation dialog off, silently;
//! - **`MaxCapacity = 0` is a literal zero**: the same laptop permanently
//!   deleted a 1 KiB file under it, so the pre-check refuses every entry;
//! - **a link and a junction are trashed as themselves**, their targets left in
//!   place (Requirement 18.10).
//!
//! The registry-rewriting tests set the per-user `NukeOnDelete` and
//! `MaxCapacity` values of every per-volume Recycle Bin key with `reg.exe` and
//! restore what they found in a drop guard, and every scenario purges whatever
//! it recycled before it returns, so a failed assertion cannot leave items in
//! the machine's bin either.

#![cfg(windows)]

use std::ffi::OsString;
use std::fs;
use std::os::windows::fs::symlink_file;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard};

use engine_core::{
    EngineError, OperationEvent, OperationKind, OperationRequest, OperationSummary, ProviderId,
    Vfs, VfsPath,
};
use engine_fs_local::provider::LocalFs;
use engine_platform_windows::WindowsPlatform;
use tempfile::TempDir;

type Provider = LocalFs<WindowsPlatform>;

/// The per-user key that holds one subkey per volume with a Recycle Bin.
const VOLUME_KEY: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume";

/// The gate: these tests rewrite the user's Recycle Bin configuration and
/// recycle real items, so they run only when asked for — the VM harness and
/// `windows-test.mjs test --trash` set this variable — and `cargo test` on any
/// other Windows machine skips them with a printed reason instead.
const GATE: &str = "MORPH_WINDOWS_TRASH_TESTS";

/// Whether the gate is open; the reason is printed when it is not, so a log
/// says "skipping" rather than showing a silent pass.
fn gated() -> bool {
    // Exactly `1`, so `MORPH_WINDOWS_TRASH_TESTS=0` — or any other value a
    // caller might have set expecting "off" — cannot enable this file.
    if std::env::var(GATE).as_deref() == Ok("1") {
        true
    } else {
        eprintln!("skipping: set {GATE}=1 to let this file rewrite the Recycle Bin configuration");
        false
    }
}

/// The assertion message of the pinning tests: it names the contract the
/// pre-check promises, and what a disagreement would mean.
const PINNED: &str = "design §8.3: the platform reads `NukeOnDelete` and `MaxCapacity` for the item's volume before calling the shell and refuses with `Unsupported { operation: \"trash\" }`, because the shell deletes an entry the bin will not keep and reports success. `Recycled` or `Deleted` here means the pre-check did not see the policy this test just configured; `engine.md` §7.2 records the observation that made the pre-check necessary";

/// What became of the entry, the answer the pinning tests record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// Still at its original path: the bin refused it and the shell left it.
    Kept,
    /// In the Recycle Bin under its original parent.
    Recycled,
    /// Gone from both places: deleted permanently, which the design says must
    /// not happen.
    Deleted,
    /// The platform refused the request before the shell saw it, so the bin
    /// setting under test was never exercised.
    Refused,
}

/// The three tests change one machine-wide thing — the Recycle Bin — so they run
/// one at a time: a pinning test's registry rewrite must not reach the round
/// trip's Trash call.
static RECYCLE_BIN: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    // A test that panicked restored the settings it changed in its own drop
    // guard, so a poisoned lock is still safe to take.
    RECYCLE_BIN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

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

fn vpath(path: &Path) -> VfsPath {
    VfsPath::new(ProviderId::new("windows"), path).expect("absolute fixture path")
}

/// Runs one Trash request for `path` through the provider and returns the
/// finished summary.
fn run_trash(
    runtime: &tokio::runtime::Runtime,
    fs: &Provider,
    path: &Path,
) -> Result<OperationSummary, EngineError> {
    runtime.block_on(async {
        let mut handle = fs
            .start(OperationRequest {
                kind: OperationKind::Trash,
                sources: vec![vpath(path)],
                destination: None,
            })
            .await?;
        let mut finished = None;
        while let Some(event) = handle.next().await {
            if let OperationEvent::Finished(summary) = event {
                finished = Some(summary);
                break;
            }
        }
        Ok(finished.expect("the Trash operation must end with Finished"))
    })
}

/// A name no earlier run can have left in the Recycle Bin, and no other test
/// uses: the tag, the process, and the clock.
fn unique_name(tag: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    format!("morph-trash-{tag}-{}-{nanos}.txt", std::process::id())
}

/// Windows paths are case-insensitive, and the shell reports the parent in its
/// own casing and without a trailing separator.
fn same_path(a: &Path, b: &Path) -> bool {
    fn plain(path: &Path) -> String {
        let spelled = path.to_string_lossy();
        let trimmed = spelled.trim_end_matches(['\\', '/']);
        trimmed.to_ascii_lowercase()
    }
    plain(a) == plain(b)
}

/// Every Recycle Bin item named `name` whose original parent is `dir`.
fn trashed_items(name: &str, dir: &Path) -> Vec<trash::TrashItem> {
    let wanted = OsString::from(name);
    let items = match trash::os_limited::list() {
        Ok(items) => items,
        Err(err) => panic!("the Recycle Bin cannot be listed: {err}"),
    };
    items
        .into_iter()
        .filter(|item| item.name == wanted && same_path(&item.original_parent, dir))
        .collect()
}

/// What became of the entry at `path`, named `name`, whose parent was `dir`.
fn outcome(name: &str, dir: &Path, path: &Path) -> Outcome {
    let recycled = !trashed_items(name, dir).is_empty();
    match (fs::symlink_metadata(path).is_ok(), recycled) {
        (true, _) => Outcome::Kept,
        (false, true) => Outcome::Recycled,
        (false, false) => Outcome::Deleted,
    }
}

/// One recorded scenario: what became of the entry, and what the operation
/// reported for it.
struct Recorded {
    outcome: Outcome,
    /// `failed = n`, or the error `start` refused with.
    returned: String,
}

/// Runs a Trash request for a uniquely named file of `bytes` bytes in a
/// temporary folder, prints what the operation returned and what became of
/// the file, purges anything of this test's that landed in the Recycle Bin,
/// and answers both.
fn recorded_outcome(tag: &str, bytes: usize) -> Recorded {
    let (fs, runtime) = provider();
    let dir = TempDir::new().expect("a temporary folder on a local volume");
    let name = unique_name(tag);
    let path = dir.path().join(&name);
    fs::write(&path, vec![b'x'; bytes]).expect("write the fixture file");

    let result = run_trash(&runtime, &fs, &path);
    let outcome = match &result {
        // The platform refused before the shell was involved: the Recycle Bin
        // setting under test was never exercised.
        Err(EngineError::Unsupported { .. }) => Outcome::Refused,
        _ => outcome(&name, dir.path(), &path),
    };
    let returned = match &result {
        Ok(summary) => format!("failed = {}", summary.failed),
        Err(err) => format!("{err}"),
    };
    println!(
        "{tag}: {outcome:?}; the Trash operation returned {returned} for {}",
        path.display()
    );

    // Whatever happened, nothing of this test's may stay in the machine's
    // Recycle Bin — not even when a caller's assertion fails afterwards.
    let recycled = trashed_items(&name, dir.path());
    if !recycled.is_empty() {
        trash::os_limited::purge_all(&recycled).expect("purge the items this test recycled");
    }
    Recorded { outcome, returned }
}

/// Runs a Trash request for a uniquely named directory holding files of
/// `file_bytes` bytes each, prints what the operation returned and what became
/// of the directory, purges anything of this test's that landed in the Recycle
/// Bin, and answers both. A kept directory must still hold all its files.
fn recorded_dir_outcome(tag: &str, file_bytes: &[usize]) -> Recorded {
    let (fs, runtime) = provider();
    let dir = TempDir::new().expect("a temporary folder on a local volume");
    let name = unique_name(tag);
    let path = dir.path().join(&name);
    fs::create_dir(&path).expect("create the fixture directory");
    for (i, bytes) in file_bytes.iter().enumerate() {
        fs::write(path.join(format!("f{i}.bin")), vec![b'x'; *bytes])
            .expect("write the fixture file");
    }

    let result = run_trash(&runtime, &fs, &path);
    let outcome = match &result {
        Err(EngineError::Unsupported { .. }) => Outcome::Refused,
        _ => outcome(&name, dir.path(), &path),
    };
    let returned = match &result {
        Ok(summary) => format!("failed = {}", summary.failed),
        Err(err) => format!("{err}"),
    };
    println!(
        "{tag}: {outcome:?}; the Trash operation returned {returned} for {}",
        path.display()
    );
    if outcome == Outcome::Kept {
        let held = fs::read_dir(&path)
            .map(|entries| entries.count())
            .unwrap_or(0);
        assert_eq!(
            held,
            file_bytes.len(),
            "a kept directory must still hold every file: {}",
            path.display()
        );
    }

    let recycled = trashed_items(&name, dir.path());
    if !recycled.is_empty() {
        trash::os_limited::purge_all(&recycled).expect("purge the items this test recycled");
    }
    Recorded { outcome, returned }
}

// ---------------------------------------------------------------------------
// Task 11.3: the round trip
// ---------------------------------------------------------------------------

#[test]
fn trashed_entry_is_found_in_the_recycle_bin_by_name_and_parent() {
    let _serial = serial();
    if !gated() {
        return;
    }
    let (fs, runtime) = provider();
    let dir = TempDir::new().expect("a temporary folder on a local volume");
    let name = unique_name("round-trip");
    let path = dir.path().join(&name);
    fs::write(&path, b"recycled").expect("write the fixture file");

    let summary = match run_trash(&runtime, &fs, &path) {
        Ok(summary) => summary,
        // A temporary folder on a removable volume or a network share: the
        // platform refuses on purpose and there is no bin to look in.
        Err(err @ EngineError::Unsupported { .. }) => {
            eprintln!(
                "skipping: no Recycle Bin covers {}: {err}",
                dir.path().display()
            );
            return;
        }
        Err(err) => panic!("trashing {} failed: {err}", path.display()),
    };
    assert_eq!(
        summary.failed, 0,
        "the Trash operation must succeed on a fixed volume: {summary:?}"
    );
    assert_eq!(summary.completed.len(), 1, "{summary:?}");
    assert!(
        fs::symlink_metadata(&path).is_err(),
        "the entry must leave its folder: {}",
        path.display()
    );

    let found = trashed_items(&name, dir.path());
    assert_eq!(
        found.len(),
        1,
        "exactly one Recycle Bin item must be {name:?} from {}; found {found:?}",
        dir.path().display()
    );
    assert!(
        same_path(&found[0].original_path(), &dir.path().join(&name)),
        "the bin must remember the original path, not {}",
        found[0].original_path().display()
    );

    trash::os_limited::purge_all(&found).expect("purge the item this test trashed");
    assert!(
        trashed_items(&name, dir.path()).is_empty(),
        "the purge removes exactly that item"
    );
}

// ---------------------------------------------------------------------------
// Task 11.4: pinning a disabled or undersized Recycle Bin, and the
// pre-check (task 11.5) that answers both
// ---------------------------------------------------------------------------

#[test]
fn trash_with_recycle_bin_disabled_keeps_the_file() {
    let _serial = serial();
    if !gated() {
        return;
    }
    // `NukeOnDelete = 1` is Explorer's "do not move files to the Recycle Bin".
    let Some(_settings) = RecycleBinSettings::configure("NukeOnDelete", "1") else {
        return;
    };
    let recorded = recorded_outcome("disabled", 1024);
    assert_ne!(
        recorded.outcome,
        Outcome::Refused,
        "the platform refused before the policy was read, so NukeOnDelete was not exercised"
    );
    assert_eq!(
        recorded.outcome,
        Outcome::Kept,
        "NukeOnDelete = 1: the pre-check must refuse and the file must stay. {PINNED}"
    );
    assert!(
        recorded.returned.contains("failed = 1"),
        "the refused item must be the operation's one failure, not {}",
        recorded.returned
    );
}

#[test]
fn trash_too_large_for_recycle_bin_keeps_the_file() {
    let _serial = serial();
    if !gated() {
        return;
    }
    // `MaxCapacity` is in megabytes: one megabyte of capacity, and a 2 MiB
    // entry that cannot fit it. An earlier version read the value as bytes,
    // so its 64 KiB fixture was recycled and the test failed while hiding
    // the permanent delete the too-large policy performs.
    let Some(_settings) = RecycleBinSettings::configure("MaxCapacity", "1") else {
        return;
    };
    let recorded = recorded_outcome("too-large", 2 * 1024 * 1024);
    assert_ne!(
        recorded.outcome,
        Outcome::Refused,
        "the platform refused before the policy was read, so MaxCapacity was not exercised"
    );
    assert_eq!(
        recorded.outcome,
        Outcome::Kept,
        "MaxCapacity = 1 MB: the pre-check must refuse and the file must stay. {PINNED}"
    );
    assert!(
        recorded.returned.contains("failed = 1"),
        "the refused item must be the operation's one failure, not {}",
        recorded.returned
    );
}

#[test]
fn a_file_that_fits_the_capacity_is_recycled() {
    let _serial = serial();
    if !gated() {
        return;
    }
    // The unit of `MaxCapacity` pinned from the other side: one megabyte of
    // capacity keeps a 64 KiB entry, and the shell recycles it. Without this
    // control a wrong unit reading cannot be told from a pre-check that
    // refuses everything.
    let Some(_settings) = RecycleBinSettings::configure("MaxCapacity", "1") else {
        return;
    };
    let recorded = recorded_outcome("fits", 64 * 1024);
    assert_ne!(
        recorded.outcome,
        Outcome::Refused,
        "the platform refused before the policy was read, so MaxCapacity was not exercised"
    );
    assert_eq!(
        recorded.outcome,
        Outcome::Recycled,
        "MaxCapacity = 1 MB and a 64 KiB entry: the shell must recycle it. {PINNED}"
    );
    assert!(
        recorded.returned.contains("failed = 0"),
        "a recycled entry is the operation's success, not {}",
        recorded.returned
    );
}

#[test]
fn trash_directory_too_large_for_recycle_bin_keeps_the_tree() {
    let _serial = serial();
    if !gated() {
        return;
    }
    // A 3 MiB tree under one megabyte of capacity. Observed on a Windows 11
    // 26200 laptop: the shell deletes the whole tree permanently and returns
    // success — with delete-confirmation on it asks first, with it off the
    // delete is silent. The pre-check must refuse before the shell is asked.
    let Some(_settings) = RecycleBinSettings::configure("MaxCapacity", "1") else {
        return;
    };
    let recorded = recorded_dir_outcome("big-dir", &[1024 * 1024; 3]);
    assert_eq!(
        recorded.outcome,
        Outcome::Kept,
        "MaxCapacity = 1 MB and a 3 MiB tree: the pre-check must refuse and the tree must stay. {PINNED}"
    );
    assert!(
        recorded.returned.contains("failed = 1"),
        "the refused tree must be the operation's one failure, not {}",
        recorded.returned
    );
}

#[test]
fn a_directory_that_fits_the_capacity_is_recycled() {
    let _serial = serial();
    if !gated() {
        return;
    }
    // The positive control for the tree-size check: a 64 KiB tree under one
    // megabyte of capacity must still be recycled, not refused.
    let Some(_settings) = RecycleBinSettings::configure("MaxCapacity", "1") else {
        return;
    };
    let recorded = recorded_dir_outcome("small-dir", &[64 * 1024]);
    assert_eq!(
        recorded.outcome,
        Outcome::Recycled,
        "MaxCapacity = 1 MB and a 64 KiB tree: the shell must recycle it. {PINNED}"
    );
    assert!(
        recorded.returned.contains("failed = 0"),
        "a recycled tree is the operation's success, not {}",
        recorded.returned
    );
}

#[test]
fn trash_with_zero_capacity_keeps_the_file() {
    let _serial = serial();
    if !gated() {
        return;
    }
    // `MaxCapacity = 0` is a literal zero, not "the global default": the same
    // laptop permanently deleted a 1 KiB file under it and reported success.
    let Some(_settings) = RecycleBinSettings::configure("MaxCapacity", "0") else {
        return;
    };
    let recorded = recorded_outcome("zero-cap", 1024);
    assert_eq!(
        recorded.outcome,
        Outcome::Kept,
        "MaxCapacity = 0: the pre-check must refuse and the file must stay. {PINNED}"
    );
    assert!(
        recorded.returned.contains("failed = 1"),
        "the refused item must be the operation's one failure, not {}",
        recorded.returned
    );
}

// ---------------------------------------------------------------------------
// Requirement 18.10: a link or a junction is trashed as itself
// ---------------------------------------------------------------------------

#[test]
fn trashing_a_link_or_junction_leaves_the_target_in_place() {
    let _serial = serial();
    if !gated() {
        return;
    }
    let (fs, runtime) = provider();
    let dir = TempDir::new().expect("a temporary folder on a local volume");

    // The targets: a file, and a directory with a file inside.
    let file = dir.path().join("link-target.txt");
    fs::write(&file, b"target").expect("write the target file");
    let target_dir = dir.path().join("junction-target");
    fs::create_dir(&target_dir).expect("create the target directory");
    fs::write(target_dir.join("inner.txt"), b"inner").expect("write the inner file");

    // A file symlink needs Developer Mode or `SeCreateSymbolicLinkPrivilege`;
    // the junction below needs neither, so the test runs what the account can
    // make and says so otherwise.
    let link = dir.path().join(unique_name("link"));
    let mut links: Vec<PathBuf> = Vec::new();
    match symlink_file(&file, &link) {
        Ok(()) => links.push(link),
        Err(err) if err.raw_os_error() == Some(1314) => {
            // 1314 is `ERROR_PRIVILEGE_NOT_HELD`: no Developer Mode, no
            // `SeCreateSymbolicLinkPrivilege`.
            eprintln!("skipping the symlink half: this account cannot create one: {err}");
        }
        Err(err) => panic!("creating a file symlink failed: {err}"),
    }

    let junction = dir.path().join(unique_name("junction"));
    make_junction(&junction, &target_dir);
    links.push(junction);

    for link in &links {
        let summary = run_trash(&runtime, &fs, link).expect("trashing the link succeeds");
        assert_eq!(
            summary.failed,
            0,
            "the Trash operation failed for {}: {summary:?}",
            link.display()
        );
        assert!(
            fs::symlink_metadata(link).is_err(),
            "the link itself must go: {}",
            link.display()
        );
    }

    assert!(
        fs::symlink_metadata(&file).is_ok(),
        "trashing the link must leave its target file in place"
    );
    assert!(
        fs::symlink_metadata(&target_dir).is_ok()
            && fs::read(target_dir.join("inner.txt")).is_ok_and(|inner| inner == b"inner"),
        "trashing the junction must leave its target directory and its contents in place"
    );

    // The shell recycles the reparse points themselves; purge them so nothing
    // of this test's stays in the machine's bin.
    for link in &links {
        let name = link.file_name().expect("a link has a name");
        let recycled = trashed_items(&name.to_string_lossy(), dir.path());
        if !recycled.is_empty() {
            trash::os_limited::purge_all(&recycled).expect("purge the recycled link");
        }
    }
}

/// Creates a junction at `link` pointing at `target`, which needs no
/// privilege.
fn make_junction(link: &Path, target: &Path) {
    let status = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .status()
        .expect("run cmd /C mklink /J");
    assert!(status.success(), "cannot create the junction");
}

// ---------------------------------------------------------------------------
// The registry, through `reg.exe`
// ---------------------------------------------------------------------------

/// One per-volume registry value a pinning test changes, with what it held
/// before so a drop puts it back.
struct ChangedValue {
    /// The per-volume key, as `reg.exe` spells it.
    key: String,
    /// The value name, `NukeOnDelete` or `MaxCapacity`.
    name: &'static str,
    /// The `(type, data)` the value held, or `None` when it did not exist.
    previous: Option<(String, String)>,
}

/// The Recycle Bin settings of every per-volume key, restored when this guard
/// is dropped — including when an assertion panics.
struct RecycleBinSettings {
    changed: Vec<ChangedValue>,
}

impl RecycleBinSettings {
    /// Sets `name` to `data` for every per-volume Recycle Bin key, remembering
    /// the old values.
    ///
    /// Returns `None`, with the reason printed, when this machine has no
    /// per-volume key or when `reg.exe` refuses the write: a VM without a
    /// writable `HKCU` cannot pin the behaviour, and the run says so rather
    /// than passing silently.
    fn configure(name: &'static str, data: &str) -> Option<Self> {
        let keys = match volume_keys() {
            Ok(keys) => keys,
            Err(reason) => {
                eprintln!("skipping: {reason}");
                return None;
            }
        };

        let mut changed = Vec::new();
        for key in keys {
            let previous = read_value(&key, name);
            if let Err(err) = reg(&["add", &key, "/v", name, "/t", "REG_DWORD", "/d", data, "/f"]) {
                // Restore whatever the loop already changed before giving up.
                let changed = std::mem::take(&mut changed);
                drop(Self { changed });
                eprintln!("skipping: {err}");
                return None;
            }
            changed.push(ChangedValue {
                key,
                name,
                previous,
            });
        }
        Some(Self { changed })
    }
}

impl Drop for RecycleBinSettings {
    fn drop(&mut self) {
        for value in &self.changed {
            let restored = match &value.previous {
                Some((kind, data)) => reg(&[
                    "add", &value.key, "/v", value.name, "/t", kind, "/d", data, "/f",
                ]),
                // The value did not exist before, so removing it is the
                // restore.
                None => reg(&["delete", &value.key, "/v", value.name, "/f"]),
            };
            if let Err(err) = restored {
                eprintln!(
                    "could not restore {} under {}: {err}",
                    value.name, value.key
                );
            }
        }
    }
}

/// Every `…\BitBucket\Volume\…` subkey, as `reg.exe` spells it, or the reason
/// there is none to change.
///
/// A `reg query` line that starts at the first column is the queried key or one
/// of its subkeys; a value line is indented.
fn volume_keys() -> Result<Vec<String>, String> {
    let output = reg(&["query", VOLUME_KEY])?;
    let keys: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.starts_with([' ', '\t']))
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.eq_ignore_ascii_case(VOLUME_KEY))
        .map(str::to_owned)
        .collect();
    if keys.is_empty() {
        return Err(format!(
            "{VOLUME_KEY} has no per-volume subkey on this machine"
        ));
    }
    Ok(keys)
}

/// The `(type, data)` of `name` under `key`, exactly as `reg.exe` printed them,
/// or `None` when the value does not exist.
fn read_value(key: &str, name: &str) -> Option<(String, String)> {
    let output = reg(&["query", key, "/v", name]).ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let line = text.lines().map(str::trim).find(|line| {
        line.split_whitespace()
            .next()
            .is_some_and(|first| first.eq_ignore_ascii_case(name))
    })?;
    let mut fields = line.split_whitespace();
    let _ = fields.next();
    let kind = fields.next()?;
    let data = fields.next()?;
    Some((kind.to_owned(), data.to_owned()))
}

/// Runs `reg.exe` with `args`; a non-zero exit becomes an error carrying its
/// standard error.
fn reg(args: &[&str]) -> Result<std::process::Output, String> {
    let output = Command::new("reg")
        .args(args)
        .output()
        .map_err(|err| format!("reg {} could not run: {err}", args.join(" ")))?;
    if output.status.success() {
        Ok(output)
    } else {
        Err(format!(
            "reg {} exited with {}: {}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}
