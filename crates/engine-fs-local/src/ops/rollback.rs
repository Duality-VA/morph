//! The Created_Set: every entry the engine made for the current Item.
//!
//! Rollback removes the entries in reverse creation order, which is
//! deepest-first because every child is created after its parent. It never
//! touches a path that is not in the set, `NotFound` counts as removed, and a
//! failed removal is reported instead of stopping the rest.

use engine_core::VfsPath;

use crate::ops::ThreadCtx;
use crate::spi::{PlatformError, PlatformFs};

/// What the engine created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CreatedKind {
    /// A directory, removed with `remove_dir`.
    Dir,
    /// A file, removed with `remove_file`.
    File,
    /// A link, removed with `remove_file`.
    Link,
}

/// One created entry.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Created {
    path: VfsPath,
    kind: CreatedKind,
}

/// The ordered record of one Item's creations.
#[derive(Debug, Default)]
pub(crate) struct CreatedSet {
    entries: Vec<Created>,
}

impl CreatedSet {
    /// An empty set.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Records one entry the engine just created.
    pub(crate) fn push(&mut self, path: VfsPath, kind: CreatedKind) {
        self.entries.push(Created { path, kind });
    }

    /// Removes every recorded entry, newest first, and returns what remains.
    ///
    /// A removal that fails is kept and rollback continues, so one failure
    /// does not leave the rest behind.
    pub(crate) fn rollback<P: PlatformFs + ?Sized>(
        &mut self,
        ctx: &mut ThreadCtx<P>,
    ) -> Vec<VfsPath> {
        let mut remaining = Vec::new();
        for created in self.entries.drain(..).rev() {
            let result = match created.kind {
                CreatedKind::Dir => ctx.platform.remove_dir(created.path.as_path()),
                CreatedKind::File | CreatedKind::Link => {
                    ctx.platform.remove_file(created.path.as_path())
                }
            };
            match result {
                Ok(()) | Err(PlatformError::NotFound) => {}
                Err(_) => remaining.push(created.path),
            }
        }
        remaining
    }
}
