//! The counting walk: totals the files and bytes of a Copy before it writes.
//!
//! It uses `lstat` data and checked listings only. It never opens a file, never
//! follows a link, and stops within one entry when the operation is cancelled.
//! A listing error counts what was reached: the real error surfaces when the
//! Item runs.

use std::path::Path;

use engine_core::EntryKind;

use crate::ops::walk::list_dir_checked;
use crate::ops::{Plan, PlanItem, ThreadCtx};
use crate::spi::PlatformFs;

/// Total bytes of every Item of a Copy.
pub(crate) fn count_all<P: PlatformFs + ?Sized>(ctx: &ThreadCtx<P>, plan: &Plan) -> u64 {
    plan.items
        .iter()
        .map(|item| count_item(ctx, item))
        .fold(0u64, u64::saturating_add)
}

/// Total bytes of one Item, best effort.
pub(crate) fn count_item<P: PlatformFs + ?Sized>(ctx: &ThreadCtx<P>, item: &PlanItem) -> u64 {
    let source = item.source.as_path();
    let Ok(meta) = ctx.platform.lstat(source) else {
        return 0;
    };
    match meta.kind {
        EntryKind::File => meta.size.unwrap_or(0),
        EntryKind::Directory => count_tree(ctx, source),
        _ => 0,
    }
}

/// Totals a directory tree without opening a file.
fn count_tree<P: PlatformFs + ?Sized>(ctx: &ThreadCtx<P>, root: &Path) -> u64 {
    let Ok(canonical) = ctx.platform.canonicalize(root) else {
        return 0;
    };
    let mut total = 0u64;
    let mut stack = vec![(root.to_path_buf(), canonical)];
    while let Some((dir, expected)) = stack.pop() {
        let Ok(entries) = list_dir_checked(&*ctx.platform, &dir, &expected) else {
            // Count what was reached; the Item reports the real error.
            continue;
        };
        for entry in entries {
            if ctx.cancelled() {
                return total;
            }
            match entry.kind {
                EntryKind::File => {
                    total = total.saturating_add(entry.size.unwrap_or(0));
                }
                EntryKind::Directory => {
                    stack.push((dir.join(&entry.name), expected.join(&entry.name)));
                }
                _ => {}
            }
        }
    }
    total
}
