//! Copy: the recursive Item copy, its file copy, and "keep both" naming.
//!
//! The walk is iterative, so depth costs heap rather than call stack. A
//! top-level entry that would be skipped inside a folder fails the Item
//! instead (D26), because a copy of that one entry has nothing else to
//! complete. Every entry the engine creates is recorded in the Created_Set so a
//! failure or cancellation can remove exactly those entries.

use std::ffi::OsStr;
use std::path::Path;
use std::sync::Arc;

use engine_core::{EngineError, Entry, EntryKind, VfsPath};

use crate::error::to_engine;
use crate::names::{KeepBothFailure, keep_both};
use crate::ops::rollback::{CreatedKind, CreatedSet};
use crate::ops::walk::{WalkError, list_dir_checked};
use crate::ops::{Destination, ItemResult, PlanItem, ThreadCtx};
use crate::provider::stat_blocking;
use crate::spi::{LinkKind, PlatformError, PlatformFs};

/// Which half of a Move a copy is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CopyMode {
    /// A Copy: durable flushing is unnecessary.
    Copy,
    /// The copy half of a cross-device Move: every file is flushed, because
    /// the source is deleted next.
    MoveFallback,
}

/// Copies one Item into `dest`, rolling back on failure.
pub(crate) fn copy_item<P: PlatformFs + ?Sized>(
    ctx: &mut ThreadCtx<P>,
    item: &PlanItem,
    dest: &Destination,
    mode: CopyMode,
    created: &mut CreatedSet,
) -> ItemResult {
    match copy_body(ctx, item, dest, mode, created) {
        Ok(entry) => Ok(entry),
        Err(error) => {
            let remaining = created.rollback(ctx);
            Err((error, remaining))
        }
    }
}

/// The copy itself, without rollback: the caller owns the Created_Set.
fn copy_body<P: PlatformFs + ?Sized>(
    ctx: &mut ThreadCtx<P>,
    item: &PlanItem,
    dest: &Destination,
    mode: CopyMode,
    created: &mut CreatedSet,
) -> Result<Option<Entry>, EngineError> {
    let source = item.source.as_path();
    let meta = ctx
        .platform
        .lstat(source)
        .map_err(|err| to_engine(err, "copy", &item.source))?;
    let name = item
        .source
        .file_name()
        .ok_or_else(|| EngineError::Internal {
            message: format!("copy {}: the source has no name", item.source.display()),
        })?
        .to_owned();

    match meta.kind {
        EntryKind::File => copy_top_file(ctx, item, &name, dest, mode, created),
        EntryKind::Directory => copy_top_dir(ctx, item, &name, dest, mode, created),
        EntryKind::Symlink => copy_top_link(ctx, item, &name, dest, created),
        // A special file as the Item itself has nothing else to complete.
        _ => Err(EngineError::unsupported("copy.special_file")),
    }
}

/// Copies a top-level file and returns its new entry.
fn copy_top_file<P: PlatformFs + ?Sized>(
    ctx: &mut ThreadCtx<P>,
    item: &PlanItem,
    name: &OsStr,
    dest: &Destination,
    mode: CopyMode,
    created: &mut CreatedSet,
) -> Result<Option<Entry>, EngineError> {
    let source = item.source.as_path();
    // Opened before the destination is created, so an unreadable file leaves
    // nothing behind.
    let reader = ctx
        .platform
        .open_read(source)
        .map_err(|err| to_engine(err, "copy", &item.source))?;

    let platform = Arc::clone(&ctx.platform);
    let (top, writer) = keep_both(
        name,
        false,
        |candidate| platform.validate_name(candidate),
        |candidate| {
            let target = target_path(dest, candidate)?;
            let writer = ctx.platform.create_new(target.as_path())?;
            created.push(target.clone(), CreatedKind::File);
            Ok((target, writer))
        },
    )
    .map_err(|failure| keep_both_error(failure, &item.source))?;

    write_chunks(ctx, reader, writer, &top, mode)?;
    copy_metadata(ctx, source, &top);
    let entry = stat_blocking(&*ctx.platform, &ctx.provider, &top)?;
    Ok(Some(entry))
}

/// Recreates a top-level link as a link.
fn copy_top_link<P: PlatformFs + ?Sized>(
    ctx: &mut ThreadCtx<P>,
    item: &PlanItem,
    name: &OsStr,
    dest: &Destination,
    created: &mut CreatedSet,
) -> Result<Option<Entry>, EngineError> {
    let link = ctx
        .platform
        .read_link(item.source.as_path())
        .map_err(|err| to_engine(err, "copy", &item.source))?;
    if link.kind == LinkKind::Junction {
        return Err(EngineError::unsupported("copy.junction"));
    }

    let platform = Arc::clone(&ctx.platform);
    let top = keep_both(
        name,
        false,
        |candidate| platform.validate_name(candidate),
        |candidate| {
            let target = target_path(dest, candidate)?;
            ctx.platform.create_symlink(&link, target.as_path())?;
            created.push(target.clone(), CreatedKind::Link);
            Ok(target)
        },
    )
    // A link the process cannot create fails the Item (D26).
    .map_err(|failure| keep_both_error(failure, &item.source))?;

    let entry = stat_blocking(&*ctx.platform, &ctx.provider, &top)?;
    Ok(Some(entry))
}

/// Creates a top-level directory, copies its tree, and returns its entry.
fn copy_top_dir<P: PlatformFs + ?Sized>(
    ctx: &mut ThreadCtx<P>,
    item: &PlanItem,
    name: &OsStr,
    dest: &Destination,
    mode: CopyMode,
    created: &mut CreatedSet,
) -> Result<Option<Entry>, EngineError> {
    let platform = Arc::clone(&ctx.platform);
    let top = keep_both(
        name,
        true,
        |candidate| platform.validate_name(candidate),
        |candidate| {
            let target = target_path(dest, candidate)?;
            ctx.platform.create_dir(target.as_path())?;
            created.push(target.clone(), CreatedKind::Dir);
            Ok(target)
        },
    )
    .map_err(|failure| keep_both_error(failure, &item.source))?;

    walk(ctx, item.source.as_path(), &top, mode, created)?;
    let entry = stat_blocking(&*ctx.platform, &ctx.provider, &top)?;
    Ok(Some(entry))
}

/// Copies every child of `src_root` below `dst_root`.
fn walk<P: PlatformFs + ?Sized>(
    ctx: &mut ThreadCtx<P>,
    src_root: &Path,
    dst_root: &VfsPath,
    mode: CopyMode,
    created: &mut CreatedSet,
) -> Result<(), EngineError> {
    let root_canonical = ctx
        .platform
        .canonicalize(src_root)
        .map_err(|err| to_engine(err, "copy", dst_root))?;
    let mut stack = vec![(src_root.to_path_buf(), dst_root.clone(), root_canonical)];
    // Parent before child, so reversing this list is deepest-first.
    let mut dirs: Vec<(VfsPath, VfsPath)> = Vec::new();

    while let Some((src, dst, expected)) = stack.pop() {
        let entries = match list_dir_checked(&*ctx.platform, &src, &expected) {
            Ok(entries) => entries,
            Err(WalkError::Platform(err)) => return Err(to_engine(err, "copy", &dst)),
            Err(WalkError::Changed { dir }) => {
                return Err(EngineError::Internal {
                    message: format!("{} changed while it was being walked", dir.display()),
                });
            }
        };

        for entry in entries {
            if ctx.cancelled() {
                return Err(EngineError::Cancelled);
            }
            let child_src = src.join(&entry.name);
            let child_dst = ctx.child(&dst, &entry.name)?;
            match entry.kind {
                EntryKind::Directory => {
                    ctx.platform
                        .create_dir(child_dst.as_path())
                        .map_err(|err| to_engine(err, "copy", &child_dst))?;
                    created.push(child_dst.clone(), CreatedKind::Dir);
                    dirs.push((child_dst.clone(), ctx.vpath(&child_src)?));
                    stack.push((child_src, child_dst, expected.join(&entry.name)));
                }
                EntryKind::File => copy_file(ctx, &child_src, &child_dst, mode, created)?,
                EntryKind::Symlink => copy_link(ctx, &child_src, &child_dst, mode, created)?,
                _ => skip_or_fail(
                    ctx,
                    mode,
                    &child_dst,
                    EngineError::unsupported("copy.special_file"),
                )?,
            }
        }
    }

    // Writing children changed each directory's time, so its metadata is
    // applied last, deepest first. A failure here is a skip, not a failure.
    for (dst, src) in dirs.into_iter().rev() {
        if let Err(err) = ctx.platform.set_copied_meta(src.as_path(), dst.as_path()) {
            ctx.sink.skipped(dst.clone(), to_engine(err, "copy", &dst));
        }
    }
    if let Err(err) = ctx.platform.set_copied_meta(src_root, dst_root.as_path()) {
        ctx.sink
            .skipped(dst_root.clone(), to_engine(err, "copy", dst_root));
    }
    Ok(())
}

/// Copies one file through the chunk buffer.
fn copy_file<P: PlatformFs + ?Sized>(
    ctx: &mut ThreadCtx<P>,
    src: &Path,
    dst: &VfsPath,
    mode: CopyMode,
    created: &mut CreatedSet,
) -> Result<(), EngineError> {
    let reader = ctx
        .platform
        .open_read(src)
        .map_err(|err| to_engine(err, "copy", dst))?;
    let writer = ctx
        .platform
        .create_new(dst.as_path())
        .map_err(|err| to_engine(err, "copy", dst))?;
    created.push(dst.clone(), CreatedKind::File);
    write_chunks(ctx, reader, writer, dst, mode)?;
    copy_metadata(ctx, src, dst);
    Ok(())
}

/// Streams every chunk from `reader` to `writer`, then closes the writer.
fn write_chunks<P: PlatformFs + ?Sized>(
    ctx: &mut ThreadCtx<P>,
    mut reader: Box<dyn crate::spi::PlatformReader>,
    mut writer: Box<dyn crate::spi::PlatformWriter>,
    dst: &VfsPath,
    mode: CopyMode,
) -> Result<(), EngineError> {
    loop {
        if ctx.cancelled() {
            // Dropping the writer leaves the partial file for rollback.
            return Err(EngineError::Cancelled);
        }
        let read = {
            let buf = &mut ctx.buf;
            reader
                .read_chunk(buf)
                .map_err(|err| to_engine(err, "copy", dst))?
        };
        if read == 0 {
            break;
        }
        writer
            .write_chunk(&ctx.buf[..read])
            .map_err(|err| to_engine(err, "copy", dst))?;
        ctx.sink
            .add_bytes_done(u64::try_from(read).unwrap_or(u64::MAX));
        ctx.sink.progress();
    }
    writer
        .finish(mode == CopyMode::MoveFallback)
        .map_err(|err| to_engine(err, "copy", dst))
}

/// Recreates one link inside a copied folder.
fn copy_link<P: PlatformFs + ?Sized>(
    ctx: &mut ThreadCtx<P>,
    src: &Path,
    dst: &VfsPath,
    mode: CopyMode,
    created: &mut CreatedSet,
) -> Result<(), EngineError> {
    let link = ctx
        .platform
        .read_link(src)
        .map_err(|err| to_engine(err, "copy", dst))?;
    if link.kind == LinkKind::Junction {
        return skip_or_fail(ctx, mode, dst, EngineError::unsupported("copy.junction"));
    }
    match ctx.platform.create_symlink(&link, dst.as_path()) {
        Ok(()) => {
            created.push(dst.clone(), CreatedKind::Link);
            Ok(())
        }
        // A link the process cannot create is skipped: the rest of the folder
        // still copies.
        Err(PlatformError::PermissionDenied) => skip_or_fail(
            ctx,
            mode,
            dst,
            to_engine(PlatformError::PermissionDenied, "copy", dst),
        ),
        Err(err) => Err(to_engine(err, "copy", dst)),
    }
}

/// Applies the metadata a copy keeps, reporting a failure as a skip.
fn copy_metadata<P: PlatformFs + ?Sized>(ctx: &mut ThreadCtx<P>, src: &Path, dst: &VfsPath) {
    if let Err(err) = ctx.platform.set_copied_meta(src, dst.as_path()) {
        ctx.sink.skipped(dst.clone(), to_engine(err, "copy", dst));
    }
}

/// A Copy skips one entry; the copy half of a Move fails the Item (D4).
fn skip_or_fail<P: PlatformFs + ?Sized>(
    ctx: &mut ThreadCtx<P>,
    mode: CopyMode,
    path: &VfsPath,
    error: EngineError,
) -> Result<(), EngineError> {
    match mode {
        CopyMode::Copy => {
            ctx.sink.skipped(path.clone(), error);
            Ok(())
        }
        CopyMode::MoveFallback => Err(error),
    }
}

/// The destination path for one candidate name.
fn target_path(dest: &Destination, candidate: &OsStr) -> Result<VfsPath, PlatformError> {
    dest.path
        .join(candidate)
        .map_err(|err| PlatformError::InvalidPath {
            reason: err.to_string(),
        })
}

/// Turns a naming failure into the Item's error.
fn keep_both_error(failure: KeepBothFailure, source: &VfsPath) -> EngineError {
    match failure {
        KeepBothFailure::InvalidName { name, reason } => EngineError::InvalidName { name, reason },
        KeepBothFailure::Platform(err) => to_engine(err, "copy", source),
    }
}
