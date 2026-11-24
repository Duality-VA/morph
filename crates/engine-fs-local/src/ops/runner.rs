//! The `morph-op` thread body: the Item loop, panic guards, and `Finished`.
//!
//! Each Item runs under `catch_unwind`, as does the whole run, so a panic in
//! one place still ends the stream with exactly one `Finished`. A panicking
//! Item rolls back and stops the operation; later Items do not run.

use std::panic::{AssertUnwindSafe, catch_unwind};

use engine_core::{EngineError, OperationKind};

use crate::ops::copy::{CopyMode, copy_item};
use crate::ops::delete::delete_item;
use crate::ops::moving::move_item;
use crate::ops::rollback::CreatedSet;
use crate::ops::trash::trash_item;
use crate::ops::{Destination, ItemResult, Plan, PlanItem, ThreadCtx};
use crate::spi::PlatformFs;

/// Runs one operation to its end and sends the single `Finished`.
pub(crate) fn run<P: PlatformFs + ?Sized>(mut ctx: ThreadCtx<P>, plan: &Plan) {
    let cancelled = catch_unwind(AssertUnwindSafe(|| run_items(&mut ctx, plan))).unwrap_or(true);
    ctx.sink.finished(cancelled);
}

/// The Item loop. Returns whether the operation was cancelled.
fn run_items<P: PlatformFs + ?Sized>(ctx: &mut ThreadCtx<P>, plan: &Plan) -> bool {
    // A Copy counts every Item before writing the first byte, so its total is
    // final. A Move counts an Item only when it falls back.
    if plan.kind == OperationKind::Copy {
        let total = crate::ops::count::count_all(ctx, plan);
        ctx.sink.add_bytes_total(total);
    }

    for item in &plan.items {
        if ctx.cancelled() || ctx.sink.gone() {
            return true;
        }
        ctx.sink.set_current(Some(item.source.clone()));
        let mut created = CreatedSet::new();
        let outcome = catch_unwind(AssertUnwindSafe(|| run_item(ctx, plan, item, &mut created)));

        let mut stop = false;
        match outcome {
            Ok(Ok(result)) => ctx.sink.completed(item.source.clone(), result),
            Ok(Err((error, remaining))) => {
                stop = error == EngineError::Cancelled;
                ctx.sink.item_failed(item.source.clone(), error, remaining);
            }
            Err(_) => {
                let remaining = created.rollback(ctx);
                ctx.sink.item_failed(
                    item.source.clone(),
                    EngineError::Internal {
                        message: "operation panicked".to_owned(),
                    },
                    remaining,
                );
                stop = true;
            }
        }
        ctx.sink.item_done();
        ctx.sink.set_current(None);
        ctx.sink.progress();
        if stop {
            return true;
        }
    }
    false
}

/// Runs one Item according to the operation's kind.
fn run_item<P: PlatformFs + ?Sized>(
    ctx: &mut ThreadCtx<P>,
    plan: &Plan,
    item: &PlanItem,
    created: &mut CreatedSet,
) -> ItemResult {
    match plan.kind {
        OperationKind::Copy => {
            let dest = destination(plan)?;
            copy_item(ctx, item, dest, CopyMode::Copy, created)
        }
        OperationKind::Move => {
            let dest = destination(plan)?;
            move_item(ctx, item, dest, created)
        }
        OperationKind::Trash => trash_item(ctx, item),
        OperationKind::DeletePermanently => delete_item(ctx, item, true).map(|()| None),
        // A kind added after this build cannot be one this engine planned.
        _ => Err((EngineError::unsupported("operation"), Vec::new())),
    }
}

/// The destination of a copy or move plan.
fn destination(plan: &Plan) -> std::result::Result<&Destination, crate::ops::ItemError> {
    plan.destination.as_ref().ok_or_else(|| {
        (
            EngineError::Internal {
                message: "the operation has no destination".to_owned(),
            },
            Vec::new(),
        )
    })
}
