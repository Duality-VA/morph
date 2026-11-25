//! Permanent delete, depth-first and iterative.
//!
//! A directory is re-checked before it is emptied, links are removed as links,
//! read-only files go like any other, and the walk never follows a link. A
//! delete has no rollback: what it removed stays removed.

use std::path::PathBuf;

use engine_core::{EngineError, EntryKind, VfsPath};

use crate::error::to_engine;
use crate::ops::walk::{WalkError, list_dir_checked};
use crate::ops::{ItemError, PlanItem, ThreadCtx};
use crate::spi::PlatformFs;

/// Deletes one Item.
///
/// `check_cancel` is false only for the source half of a cross-device move:
/// stopping there would leave a partial source next to a complete copy.
pub(crate) fn delete_item<P: PlatformFs + ?Sized>(
    ctx: &mut ThreadCtx<P>,
    item: &PlanItem,
    check_cancel: bool,
) -> std::result::Result<(), ItemError> {
    let source = item.source.as_path();
    let meta = ctx
        .platform
        .lstat(source)
        .map_err(|err| (to_engine(err, "delete", &item.source), Vec::new()))?;
    if meta.kind != EntryKind::Directory {
        return ctx
            .platform
            .remove_file(source)
            .map_err(|err| (to_engine(err, "delete", &item.source), Vec::new()));
    }
    delete_tree(ctx, item, check_cancel)
}

/// Post-order removal of one directory tree.
fn delete_tree<P: PlatformFs + ?Sized>(
    ctx: &mut ThreadCtx<P>,
    item: &PlanItem,
    check_cancel: bool,
) -> std::result::Result<(), ItemError> {
    let root = item.source.as_path();
    let canonical = ctx
        .platform
        .canonicalize(root)
        .map_err(|err| (to_engine(err, "delete", &item.source), Vec::new()))?;
    let mut stack: Vec<(VfsPath, PathBuf, bool)> = vec![(item.source.clone(), canonical, false)];

    while let Some((path, expected, expanded)) = stack.pop() {
        if check_cancel && ctx.cancelled() {
            return Err((EngineError::Cancelled, Vec::new()));
        }
        if expanded {
            ctx.platform
                .remove_dir(path.as_path())
                .map_err(|err| (to_engine(err, "delete", &path), Vec::new()))?;
            continue;
        }

        let entries = match list_dir_checked(&*ctx.platform, path.as_path(), &expected) {
            Ok(entries) => entries,
            Err(WalkError::Platform(err)) => {
                return Err((to_engine(err, "delete", &path), Vec::new()));
            }
            Err(WalkError::Changed { dir }) => {
                return Err((
                    EngineError::Internal {
                        message: format!("{} changed while it was being walked", dir.display()),
                    },
                    Vec::new(),
                ));
            }
        };

        // The directory itself is removed after everything below it.
        stack.push((path.clone(), expected.clone(), true));
        for entry in entries {
            if check_cancel && ctx.cancelled() {
                return Err((EngineError::Cancelled, Vec::new()));
            }
            let child = ctx
                .child(&path, &entry.name)
                .map_err(|err| (err, Vec::new()))?;
            match entry.kind {
                EntryKind::Directory => {
                    stack.push((child, expected.join(&entry.name), false));
                }
                _ => {
                    // A link is removed as the link, never its target.
                    ctx.platform
                        .remove_file(child.as_path())
                        .map_err(|err| (to_engine(err, "delete", &child), Vec::new()))?;
                }
            }
        }
    }
    Ok(())
}
