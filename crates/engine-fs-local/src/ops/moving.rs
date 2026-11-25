//! Move: one rename when possible, copy-then-delete across devices.
//!
//! A same-filesystem move is one `rename_noreplace` with "keep both" naming.
//! A cross-device move copies the Item with every file flushed, then deletes
//! the source without cancellation checks, so a source is never left partial
//! next to a complete copy. If the source delete fails, the complete copy is
//! reported in `remaining` and is deliberately not rolled back.

use std::sync::Arc;

use engine_core::{EngineError, VfsPath};

use crate::error::to_engine;
use crate::names::{KeepBothFailure, keep_both};
use crate::ops::copy::{CopyMode, copy_item};
use crate::ops::count::count_item;
use crate::ops::delete::delete_item;
use crate::ops::rollback::CreatedSet;
use crate::ops::{Destination, ItemResult, PlanItem, ThreadCtx};
use crate::provider::stat_blocking;
use crate::spi::{PlatformError, PlatformFs};

/// Moves one Item into `dest`.
pub(crate) fn move_item<P: PlatformFs + ?Sized>(
    ctx: &mut ThreadCtx<P>,
    item: &PlanItem,
    dest: &Destination,
    created: &mut CreatedSet,
) -> ItemResult {
    // Requirement 16.6: the source already sits directly in the destination.
    if let Some(parent) = item.source.parent() {
        let canonical_parent = ctx
            .platform
            .canonicalize(parent.as_path())
            .map_err(|err| (to_engine(err, "move", &item.source), Vec::new()))?;
        if canonical_parent == dest.canonical {
            // Requirement 16.6: nothing to do, report the source as it is.
            let entry = stat_blocking(&*ctx.platform, &ctx.provider, &item.source)
                .map_err(|err| (err, Vec::new()))?;
            return Ok(Some(entry));
        }
    }

    let name = item
        .source
        .file_name()
        .ok_or_else(|| {
            (
                EngineError::Internal {
                    message: format!("move {}: the source has no name", item.source.display()),
                },
                Vec::new(),
            )
        })?
        .to_owned();

    let platform = Arc::clone(&ctx.platform);
    let destination = dest.path.clone();
    let outcome = keep_both(
        &name,
        item.is_dir,
        |candidate| platform.validate_name(candidate),
        |candidate| {
            let target = destination
                .join(candidate)
                .map_err(|err| PlatformError::InvalidPath {
                    reason: err.to_string(),
                })?;
            ctx.platform
                .rename_noreplace(item.source.as_path(), target.as_path())?;
            Ok(target)
        },
    );

    match outcome {
        Ok(target) => match stat_blocking(&*ctx.platform, &ctx.provider, &target) {
            Ok(entry) => Ok(Some(entry)),
            // The rename already moved the entry, so a `stat` that fails
            // afterwards must still name the moved entry in `remaining`
            // rather than report an empty set for something that exists.
            Err(err) => Err((err, vec![target])),
        },
        Err(KeepBothFailure::InvalidName { name, reason }) => {
            Err((EngineError::InvalidName { name, reason }, Vec::new()))
        }
        // Cross-device is the signal to copy, then delete.
        Err(KeepBothFailure::Platform(PlatformError::CrossDevice)) => {
            cross_device(ctx, item, dest, created)
        }
        Err(KeepBothFailure::Platform(err)) => {
            Err((to_engine(err, "move", &item.source), Vec::new()))
        }
    }
}

/// The copy-then-delete fallback.
fn cross_device<P: PlatformFs + ?Sized>(
    ctx: &mut ThreadCtx<P>,
    item: &PlanItem,
    dest: &Destination,
    created: &mut CreatedSet,
) -> ItemResult {
    // A move has no bytes to count until it falls back (D7).
    let bytes = count_item(ctx, item);
    ctx.sink.add_bytes_total(bytes);

    let entry = match copy_item(ctx, item, dest, CopyMode::MoveFallback, created) {
        Ok(Some(entry)) => entry,
        Ok(None) => {
            return Err((
                EngineError::Internal {
                    message: format!("move {}: the copy produced no entry", item.source.display()),
                },
                Vec::new(),
            ));
        }
        // `copy_item` already rolled back and returned what remains.
        Err(failure) => return Err(failure),
    };

    // Every file was flushed before this point. Cancellation is deliberately
    // not checked here: stopping would leave a partial source next to a
    // complete copy for no benefit (Requirement 13.8).
    match delete_item(ctx, item, false) {
        Ok(()) => Ok(Some(entry)),
        // The copy is complete and the source is not: report it and do not
        // roll the copy back (Requirement 16.5).
        Err((error, _)) => Err((error, vec![copy_path(&entry)])),
    }
}

/// The path of the copy made by a fallback.
fn copy_path(entry: &engine_core::Entry) -> VfsPath {
    entry.path.clone()
}
