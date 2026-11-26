//! The unsafe-code policy: the workspace lint tables, the per-member opt-in,
//! and the list of files allowed to relax `unsafe_code`.
//!
//! `unsafe` is denied for the whole workspace by the root `Cargo.toml`, and
//! `engine-core`, `engine-fs-local`, `engine-platform-linux`, `plugin-host`,
//! `view-model` and `view-host` additionally `forbid` it in their crate roots.
//! Three files relax the lint, because `std` cannot make the calls they need:
//!
//! ```text
//! crates/engine-platform-windows/src/volumes.rs
//! crates/engine-platform-windows/src/ffi_ops.rs
//! crates/engine-platform-windows/src/recycle_policy.rs
//! ```
//!
//! `volumes.rs` enumerates drives (`GetLogicalDrives`, `GetDriveTypeW`), reads a
//! volume label, finds a volume's mount point, and asks `FindFirstFileW` for an
//! entry's stored spelling and reparse tag.
//!
//! `ffi_ops.rs` holds the two calls of the operation primitives: `MoveFileExW`,
//! because `std::fs::rename` replaces an existing target on Windows and no `std`
//! call renames only when the target is free, and `SetFileAttributesW`, because
//! `std` can set a file's read-only bit but not the hidden bit a copy keeps. Both
//! are the plain Win32 entry points with NUL-terminated wide strings built and
//! dropped in the same function; neither retains a pointer.
//!
//! `recycle_policy.rs` reads the per-volume Recycle Bin policy — `NukeOnDelete`
//! and `MaxCapacity` under `BitBucket\Volume\{GUID}` — through
//! `RegGetValueW`, after `GetVolumePathNameW` and
//! `GetVolumeNameForVolumeMountPointW` name the volume. The shell deletes an
//! entry the bin will not keep and still reports success, so the policy has to
//! be read before the call; there is no `std` registry access. The same rules
//! as `ffi_ops.rs` hold: wide strings built in the call's function, no handle
//! retained.
//!
//! This test enforces that list mechanically, so a crate cannot quietly start
//! using `unsafe`, and the workspace lints cannot be dropped from a manifest
//! without a failure here.
//!
//! # A later change that needs `unsafe`
//!
//! Four steps, in this order:
//!
//! 1. Add the file's repository-relative path to [`APPROVED`], using `/` as the
//!    separator.
//! 2. Put a `// SAFETY:` comment directly above every `unsafe` block in that
//!    file, explaining the invariant that makes the block sound. Clippy's
//!    `undocumented_unsafe_blocks` (denied at workspace level) requires it.
//! 3. If the crate root is one of the six that `forbid(unsafe_code)`, lower
//!    it to `deny(unsafe_code)` and relax the lint in that one module, exactly
//!    as `engine-platform-windows/src/volumes.rs` does.
//! 4. Update this comment and the test's doc so the next reader knows why the
//!    file is listed.
//!
//! The test is portable Rust and adds no dependency: it walks the tree with
//! `std::fs`, so it runs in `cargo test --workspace` on Linux and on Windows.

use std::fs;
use std::path::{Component, Path, PathBuf};

/// Repository-relative paths, with `/` as the separator, allowed to relax
/// `unsafe_code`. Keep this list as short as the platform limits allow.
const APPROVED: &[&str] = &[
    "crates/engine-platform-windows/src/ffi_ops.rs",
    "crates/engine-platform-windows/src/recycle_policy.rs",
    "crates/engine-platform-windows/src/volumes.rs",
];

/// Workspace member directories, derived from the tree.
///
/// The root manifest declares `members = ["crates/*"]`, so a directory under
/// `crates/` becomes a member the moment it has a `Cargo.toml`. A hard-coded
/// list would silently skip a new crate — which is precisely the crate most
/// likely to be missing the opt-in this test exists to require.
fn members(root: &Path) -> Vec<PathBuf> {
    let crates = root.join("crates");
    let entries = fs::read_dir(&crates)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", crates.display()));
    let mut found: Vec<PathBuf> = entries
        .map(|entry| {
            let entry =
                entry.unwrap_or_else(|err| panic!("cannot list {}: {err}", crates.display()));
            entry.path()
        })
        .filter(|path| path.join("Cargo.toml").is_file())
        .collect();
    found.sort();
    found
}

/// The repository root, derived from this crate's manifest directory.
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .unwrap_or_else(|err| panic!("cannot resolve the repository root: {err}"))
}

/// Whether `path` is one of the [`APPROVED`] files, compared by path
/// components so the same answer holds on every platform.
fn is_approved(relative: &Path) -> bool {
    APPROVED.iter().any(|approved| {
        let wanted = Path::new(approved);
        let mut left = relative.components();
        let mut right = wanted.components();
        loop {
            match (left.next(), right.next()) {
                (None, None) => return true,
                (Some(a), Some(b)) => {
                    let same = match (a, b) {
                        (Component::Normal(a), Component::Normal(b)) => a == b,
                        _ => a == b,
                    };
                    if !same {
                        return false;
                    }
                }
                _ => return false,
            }
        }
    })
}

/// Every `.rs` file below `dir`, as a path relative to the repository root.
fn rust_files(root: &Path, dir: &Path, found: &mut Vec<PathBuf>) {
    let entries =
        fs::read_dir(dir).unwrap_or_else(|err| panic!("cannot read {}: {err}", dir.display()));
    for entry in entries {
        let entry = entry.unwrap_or_else(|err| panic!("cannot list {}: {err}", dir.display()));
        let path = entry.path();
        let file_type = entry
            .file_type()
            .unwrap_or_else(|err| panic!("cannot stat {}: {err}", path.display()));
        if file_type.is_dir() {
            rust_files(root, &path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let relative = path
                .strip_prefix(root)
                .unwrap_or_else(|_| panic!("{} is outside the repository", path.display()));
            found.push(relative.to_path_buf());
        }
    }
}

/// The lines of the `header` table, up to the next table header.
///
/// Slicing matters: a `deny` under the wrong table, or in a comment, must not
/// satisfy the check.
fn table_body(manifest: &str, header: &str) -> String {
    let mut body = String::new();
    let mut inside = false;
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed == header;
            continue;
        }
        if inside {
            body.push_str(line);
            body.push('\n');
        }
    }
    body
}

/// `text` with every ASCII whitespace character removed, so a lint spelled
/// across lines is still found.
fn without_whitespace(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The patterns that only an approved file may contain, each built with
/// `concat!` so this file does not match its own list.
fn forbidden_patterns() -> Vec<&'static str> {
    vec![
        concat!("allow(", "unsafe_code"),
        concat!("expect(", "unsafe_code"),
        concat!("warn(", "unsafe_code"),
        concat!(",", "unsafe_code"),
        concat!("allow(clippy::", "undocumented_unsafe_blocks"),
    ]
}

/// Reads `path` as text, failing the test when it cannot be read.
fn read_text(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()))
}

#[test]
fn only_approved_files_relax_the_unsafe_lint() {
    let root = repo_root();
    let crates = root.join("crates");
    let mut files = Vec::new();
    rust_files(&root, &crates, &mut files);
    assert!(
        !files.is_empty(),
        "found no `.rs` files under {}; the walk is broken",
        crates.display()
    );

    let patterns = forbidden_patterns();
    let mut violations = Vec::new();
    for relative in &files {
        if is_approved(relative) {
            continue;
        }
        let text = without_whitespace(&read_text(&root.join(relative)));
        for pattern in &patterns {
            if text.contains(pattern) {
                violations.push(format!(
                    "{} contains `{pattern}`, which only an approved file may use",
                    relative.display()
                ));
            }
        }
    }
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[test]
fn approved_files_are_the_only_ones() {
    // The list is short on purpose: a new entry is a decision, checked here so
    // that it is never added by accident.
    assert_eq!(
        APPROVED,
        &[
            "crates/engine-platform-windows/src/ffi_ops.rs",
            "crates/engine-platform-windows/src/recycle_policy.rs",
            "crates/engine-platform-windows/src/volumes.rs",
        ],
        "the approved unsafe list changed"
    );
    for approved in APPROVED {
        let path = repo_root().join(approved);
        assert!(path.is_file(), "{} does not exist", path.display());
        let text = read_text(&path);
        assert!(
            without_whitespace(&text).contains(concat!("allow(", "unsafe_code")),
            "{approved} is listed as approved but does not relax the lint"
        );
    }
}

#[test]
fn the_root_manifest_denies_unsafe_code_in_the_workspace_lints() {
    let manifest = read_text(&repo_root().join("Cargo.toml"));
    let rust = table_body(&manifest, "[workspace.lints.rust]");
    assert!(
        !rust.trim().is_empty(),
        "the root Cargo.toml has no [workspace.lints.rust] table"
    );
    assert!(
        without_whitespace(&rust).contains(concat!("unsafe_code", "=\"deny\"")),
        "the [workspace.lints.rust] table does not deny unsafe_code"
    );

    let clippy = table_body(&manifest, "[workspace.lints.clippy]");
    assert!(
        !clippy.trim().is_empty(),
        "the root Cargo.toml has no [workspace.lints.clippy] table"
    );
    assert!(
        without_whitespace(&clippy).contains(concat!("undocumented_unsafe_blocks", "=\"deny\"")),
        "the [workspace.lints.clippy] table does not deny undocumented_unsafe_blocks"
    );
}

#[test]
fn the_workspace_members_are_a_glob_so_the_tree_is_the_list() {
    let manifest = read_text(&repo_root().join("Cargo.toml"));
    let workspace = table_body(&manifest, "[workspace]");
    assert!(
        without_whitespace(&workspace).contains(concat!("members=", "[\"crates/*\"]")),
        "the root [workspace] table no longer declares `members = [\"crates/*\"]`, so \
         deriving the member list from `crates/*` would no longer match it"
    );
}

#[test]
fn every_member_opts_in_to_the_workspace_lints() {
    let root = repo_root();
    let members = members(&root);
    assert!(
        !members.is_empty(),
        "found no crates under {}; the walk is broken",
        root.join("crates").display()
    );
    for member in &members {
        let manifest = read_text(&member.join("Cargo.toml"));
        assert!(
            without_whitespace(&manifest).contains("[lints]workspace=true"),
            "{} has no [lints] table with `workspace = true`",
            member.strip_prefix(&root).unwrap_or(member).display()
        );
    }
}
