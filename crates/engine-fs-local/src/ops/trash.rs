//! Moving one Item to the Trash or Recycle Bin.
//!
//! One platform call per Item. The platform refuses where no restorable trash
//! exists, and its `Unsupported { operation: "trash" }` reaches the shell
//! unprefixed so the message it shows is the platform's.

use crate::error::to_engine_exact_unsupported;
use crate::ops::{ItemResult, PlanItem, ThreadCtx};
use crate::spi::PlatformFs;

/// Trashes one Item.
pub(crate) fn trash_item<P: PlatformFs + ?Sized>(
    ctx: &mut ThreadCtx<P>,
    item: &PlanItem,
) -> ItemResult {
    match ctx.platform.trash(item.source.as_path()) {
        Ok(()) => Ok(None),
        Err(err) => Err((
            to_engine_exact_unsupported(err, "trash", &item.source),
            Vec::new(),
        )),
    }
}
