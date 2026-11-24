//! Requirements 18.8 and 25.3: what the Recycle Bin really does with what the
//! engine hands it.
//!
//! Two things are only observable on a real Windows machine, so this file runs
//! in the VM harness (`./tests/vm/windows/vm.sh test`) and nowhere else:
//!
//! - the **round trip**: an entry trashed through `LocalFs` appears in the
//!   Recycle Bin under its own name and original parent, and can be purged from
//!   there by exactly that item;
//! - the two **pinning tests** of design §8.3: a Recycle Bin that is disabled
//!   for the volume, and one whose capacity is smaller than the entry, must
//!   leave the entry in place and report the failure instead of deleting it
//!   permanently. Task 11.5 — a registry pre-check in `ffi_ops.rs` — exists only
//!   if these tests observe a silent permanent delete instead; the outcome is
//!   printed either way so the VM log records it for `engine.md` §7.2.
//!
//! The pinning tests rewrite the per-user `NukeOnDelete` and `MaxCapacity`
//! values of every per-volume Recycle Bin key with `reg.exe` and restore what
//! they found in a drop guard, so a failed assertion cannot leave the machine's
//! Recycle Bin reconfigured.

#![cfg(windows)]

use std::ffi::OsString;
use std::fs;
use std::path::Path;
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

/// The assertion message of both pinning tests: it names what the design
/// expects and the task that follows if the VM disagrees.
const PINNED: &str = "design §8.3 expects the shell to skip an entry the Recycle Bin will not keep, so `trash` returns an error and the entry stays. `Recycled` or `Deleted` is the observation task 11.5 exists for: read `NukeOnDelete` and `MaxCapacity` for the item's volume through `windows-sys` and return `Unsupported { operation: \"trash\" }`, then record it in `docs/specs/engine.md` §7.2";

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

/// Runs a Trash request for a uniquely named file of `bytes` bytes in a
/// temporary folder, prints what the operation returned and what became of the
/// file, and answers the outcome.
fn recorded_outcome(tag: &str, bytes: usize) -> Outcome {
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
    outcome
}

// ---------------------------------------------------------------------------
// Task 11.3: the round trip
// ---------------------------------------------------------------------------

#[test]
fn trashed_entry_is_found_in_the_recycle_bin_by_name_and_parent() {
    let _serial = serial();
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
// Task 11.4: pinning a disabled or undersized Recycle Bin
// ---------------------------------------------------------------------------

#[test]
fn trash_with_recycle_bin_disabled_keeps_the_file() {
    let _serial = serial();
    // `NukeOnDelete = 1` is Explorer's "do not move files to the Recycle Bin".
    let Some(_settings) = RecycleBinSettings::configure("NukeOnDelete", "1") else {
        return;
    };
    let outcome = recorded_outcome("disabled", 1024);
    assert_ne!(
        outcome,
        Outcome::Refused,
        "the platform never reached the shell, so NukeOnDelete was not exercised"
    );
    assert_eq!(
        outcome,
        Outcome::Kept,
        "NukeOnDelete = 1: the file must stay and the Trash operation must fail. {PINNED}"
    );
}

#[test]
fn trash_too_large_for_recycle_bin_keeps_the_file() {
    let _serial = serial();
    // One byte of capacity: the 64 KiB entry below cannot fit.
    let Some(_settings) = RecycleBinSettings::configure("MaxCapacity", "1") else {
        return;
    };
    let outcome = recorded_outcome("too-large", 64 * 1024);
    assert_ne!(
        outcome,
        Outcome::Refused,
        "the platform never reached the shell, so MaxCapacity was not exercised"
    );
    assert_eq!(
        outcome,
        Outcome::Kept,
        "MaxCapacity = 1: the file must stay and the Trash operation must fail. {PINNED}"
    );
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
