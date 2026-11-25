//! Validation and the [`Plan`] one operation runs from.
//!
//! Steps 1 to 3 (scope, shape, roots) run on the caller's thread in
//! [`start`](super::start). This module is step 4 onward: canonicalize the
//! destination, derive each source's identity key, collapse duplicates, apply
//! the nesting rule, and refuse a destination inside a source directory. It
//! writes nothing.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use engine_core::{EngineError, EntryKind, OperationKind, OperationRequest, Result, VfsPath};

use crate::spi::{PlatformError, PlatformFs};

/// Where a copy or move writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Destination {
    /// The destination as the caller spelled it, used for every creating call.
    pub(crate) path: VfsPath,
    /// The fully resolved destination, used for containment checks.
    pub(crate) canonical: PathBuf,
}

/// One top-level source after collapsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlanItem {
    /// The source as the caller spelled it.
    pub(crate) source: VfsPath,
    /// Its identity key, derived exactly like an `EntryId`.
    pub(crate) key: PathBuf,
    /// Whether it is a directory, known from its registry entry.
    pub(crate) is_dir: bool,
}

/// A validated operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) kind: OperationKind,
    pub(crate) items: Vec<PlanItem>,
    pub(crate) destination: Option<Destination>,
}

/// Builds the plan. Runs on a blocking thread and writes nothing.
pub(crate) fn build_plan<P: PlatformFs + ?Sized>(
    platform: &P,
    request: &OperationRequest,
) -> Result<Plan> {
    let destination = match (&request.kind, &request.destination) {
        (OperationKind::Copy | OperationKind::Move, Some(path)) => {
            Some(resolve_destination(platform, path)?)
        }
        _ => None,
    };

    // Step 5: one identity key per source, with a lexical fallback for a
    // source whose `lstat` already fails. It stays in the plan and fails as an
    // Item later, so one missing source does not reject the request.
    let mut items: Vec<PlanItem> = Vec::with_capacity(request.sources.len());
    for source in &request.sources {
        let (key, is_dir) = match identity_key(platform, source) {
            Ok(pair) => pair,
            Err(_) => (source.as_path().to_path_buf(), false),
        };
        items.push(PlanItem {
            source: source.clone(),
            key,
            is_dir,
        });
    }

    // Step 6: duplicates collapse by key, keeping the first spelling.
    let mut seen: HashSet<PathBuf> = HashSet::new();
    items.retain(|item| seen.insert(item.key.clone()));

    // Step 7: for copy and move, refuse a destination inside a source
    // directory.
    if let Some(destination) = &destination {
        for item in &items {
            if item.is_dir && destination.canonical.starts_with(&item.key) {
                return Err(EngineError::DestinationInsideSource {
                    source_dir: item.source.clone(),
                    destination: destination.path.clone(),
                });
            }
        }
    }

    // Step 8: for move, trash, and delete, drop a source strictly inside
    // another source directory. Copy keeps both: the caller asked for two
    // copies.
    if !matches!(request.kind, OperationKind::Copy) {
        let directories: Vec<PathBuf> = items
            .iter()
            .filter(|item| item.is_dir)
            .map(|item| item.key.clone())
            .collect();
        items.retain(|item| {
            !directories
                .iter()
                .any(|dir| dir != &item.key && item.key.starts_with(dir))
        });
    }

    Ok(Plan {
        kind: request.kind,
        items,
        destination,
    })
}

/// Resolves the destination and proves it is a directory.
fn resolve_destination<P: PlatformFs + ?Sized>(
    platform: &P,
    path: &VfsPath,
) -> Result<Destination> {
    let canonical = platform
        .canonicalize(path.as_path())
        .map_err(|err| map(err, "start", path))?;
    match platform.lstat(&canonical) {
        Ok(meta) if meta.kind == EntryKind::Directory => Ok(Destination {
            path: path.clone(),
            canonical,
        }),
        Ok(_) => Err(EngineError::NotDirectory { path: path.clone() }),
        Err(err) => Err(map(err, "start", path)),
    }
}

/// The key an entry's identity is derived from.
///
/// Mirrors `stat_blocking`: a link uses its canonical parent and its own stored
/// name; everything else uses the fully canonical path.
fn identity_key<P: PlatformFs + ?Sized>(
    platform: &P,
    source: &VfsPath,
) -> std::result::Result<(PathBuf, bool), PlatformError> {
    let native = source.as_path();
    let meta = platform.lstat(native)?;
    if meta.kind == EntryKind::Symlink {
        let Some(parent) = native.parent() else {
            return Ok((platform.canonicalize(native)?, false));
        };
        let canonical_parent = platform.canonicalize(parent)?;
        let name = meta
            .on_disk_name
            .filter(|name| is_plain_component(name))
            .or_else(|| native.file_name().map(OsStr::to_owned))
            .unwrap_or_default();
        return Ok((canonical_parent.join(name), false));
    }
    let is_dir = meta.kind == EntryKind::Directory;
    Ok((platform.canonicalize(native)?, is_dir))
}

/// Whether `name` is one ordinary component, never a path or `.`/`..`.
fn is_plain_component(name: &OsStr) -> bool {
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

/// Maps a platform error with the operation and path context.
fn map(err: PlatformError, op: &str, path: &VfsPath) -> EngineError {
    crate::error::to_engine(err, op, path)
}
