//! The Operation_Queue and every file operation the Shell can start
//! (design "Operation queue", "New folder and rename", "Paste", "Delete").
//!
//! The engine runs one operation at a time and never queues one, so the Shell
//! keeps a FIFO queue with at most one operation running (Requirement 17.1).

use engine_core::{
    EngineError, OperationEvent, OperationKind, OperationRequest, OperationSummary, VfsPath,
};
use plugin_host::SessionId as HostSessionId;
use view_host::frame::dialog::DialogRequest;
use view_host::frame::notify::{DetailLine, FailedItem, NotificationSpec, result_notification};
use view_host::{HostUpdate, LocationPath, OperationLabel, OperationStatus};
use view_model::action::SessionId as ViewSessionId;
use view_model::selection::Selection;
use view_model::tokens::Tone;

use crate::command::Command;
use crate::state::{AppState, CancelToken, PendingDialog, RunningOp, WatchLife};
use crate::update::apply_host_update;
use crate::update::{clipboard, folder, names, selection};

/// Appends one request, starting it at once when nothing runs
/// (Requirements 17.1, 17.4).
pub fn enqueue(state: &mut AppState, request: OperationRequest) -> Vec<Command> {
    if state.running.is_some() {
        state.op_queue.push_back(request);
        return send_status(state);
    }
    start(state, request)
}

/// Starts one request and publishes the running status (Requirement 17.6).
fn start(state: &mut AppState, request: OperationRequest) -> Vec<Command> {
    let cancel = CancelToken::default();
    state.running = Some(RunningOp::new(request.kind));
    if let Some(running) = state.running.as_mut() {
        running.cancel = cancel.clone();
    }
    let mut commands = send_status(state);
    commands.push(Command::StartOperation {
        generation: state.load_generation,
        request,
        cancel,
    });
    commands
}

/// Pops the next queued request, if any (Requirement 17.4).
fn start_next(state: &mut AppState) -> Vec<Command> {
    if state.running.is_some() {
        return Vec::new();
    }
    let Some(request) = state.op_queue.pop_front() else {
        return send_status(state);
    };
    start(state, request)
}

/// `Vfs::start` answered (Requirements 17.5, 19.4).
pub fn started(state: &mut AppState, result: engine_core::Result<()>) -> Vec<Command> {
    match result {
        Ok(()) => send_status(state),
        Err(error) => {
            let Some(running) = state.running.take() else {
                return Vec::new();
            };
            let text = match &error {
                EngineError::DestinationInsideSource {
                    source_dir,
                    destination,
                } => format!(
                    "Cannot paste into {} because it is inside {}",
                    destination.display(),
                    source_dir.display()
                ),
                other => format!(
                    "The {} could not start: {}. No file was touched",
                    verb(running.kind),
                    short(other)
                ),
            };
            let mut commands = danger(state, text);
            commands.extend(send_status(state));
            commands.extend(start_next(state));
            commands.extend(refresh_if_not_live(state));
            commands
        }
    }
}

/// One event of the running operation (Requirements 17.6 to 17.12).
pub fn event(state: &mut AppState, event: OperationEvent) -> Vec<Command> {
    match event {
        OperationEvent::Progress {
            items_done,
            items_total,
            bytes_done,
            bytes_total,
            current,
        } => {
            if let Some(running) = state.running.as_mut() {
                running.items_done = items_done;
                running.items_total = items_total;
                running.bytes_done = bytes_done;
                running.bytes_total = bytes_total;
                running.current = current;
            }
            send_status(state)
        }
        OperationEvent::Skipped { path, error } => {
            if let Some(running) = state.running.as_mut() {
                running.skipped.push((path, error));
            }
            Vec::new()
        }
        OperationEvent::ItemFailed {
            source,
            error,
            remaining,
        } => {
            if let Some(running) = state.running.as_mut() {
                running.failed.push((source, error, remaining));
            }
            Vec::new()
        }
        OperationEvent::Finished(summary) => finished(state, summary),
        _ => Vec::new(),
    }
}

/// Ends the operation: the notification, the follow-ups, the next request and
/// the re-list (Requirements 17.10 to 17.13).
fn finished(state: &mut AppState, summary: OperationSummary) -> Vec<Command> {
    let Some(running) = state.running.take() else {
        return Vec::new();
    };

    let failed: Vec<FailedItem> = running
        .failed
        .iter()
        .map(|(source, error, _)| FailedItem {
            path: source.display(),
            error: error.clone(),
        })
        .collect();
    let skipped: Vec<FailedItem> = running
        .skipped
        .iter()
        .map(|(path, error)| FailedItem {
            path: path.display(),
            error: error.clone(),
        })
        .collect();

    let mut spec = result_notification(
        label(running.kind),
        summary.completed.len() as u64,
        &failed,
        &skipped,
        summary.cancelled,
        state.now,
        LocationPath::host_style(),
    );
    for (_, _, remaining) in &running.failed {
        for path in remaining {
            spec.details.push(DetailLine {
                path: path.display(),
                reason: "Morph created this entry and could not remove it".to_owned(),
            });
        }
    }
    let mut commands = apply_host_update(state, HostUpdate::Notify(spec));

    // A Trash the platform refuses opens the No_Trash dialog for exactly the
    // Items the engine left untouched (Requirement 20.5).
    if running.kind == OperationKind::Trash {
        let refused: Vec<VfsPath> = running
            .failed
            .iter()
            .filter(|(_, error, _)| trash_unsupported(error))
            .map(|(source, _, _)| source.clone())
            .collect();
        if !refused.is_empty() {
            let names = first_names(state, &refused);
            state.dialog = Some(PendingDialog::NoTrash {
                paths: refused.clone(),
            });
            commands.extend(apply_host_update(
                state,
                HostUpdate::OpenDialog(DialogRequest::NoTrash {
                    count: refused.len() as u64,
                    names,
                }),
            ));
        }
    }

    match running.kind {
        OperationKind::Copy | OperationKind::Move => {
            commands.extend(after_paste(state, running.kind, &summary));
        }
        OperationKind::Trash | OperationKind::DeletePermanently => {
            let gone: Vec<VfsPath> = summary
                .completed
                .iter()
                .map(|item| item.source.clone())
                .collect();
            commands.extend(forget_paths(state, &gone));
        }
        _ => {}
    }

    commands.extend(send_status(state));
    commands.extend(start_next(state));
    commands.extend(refresh_if_not_live(state));
    commands
}

/// The Clipboard and Selection rules a finished paste applies
/// (Requirements 16.5, 16.6, 19.3, 19.7).
fn after_paste(
    state: &mut AppState,
    kind: OperationKind,
    summary: &OperationSummary,
) -> Vec<Command> {
    let mut commands = Vec::new();

    if kind == OperationKind::Move && state.clipboard.mode == Some(view_host::ClipboardMode::Cut) {
        let remaining = clipboard::cut_remainder(&state.clipboard.paths, summary);
        if remaining.is_empty() {
            commands.extend(clipboard::clear(state));
        } else {
            state.clipboard.paths = remaining;
            clipboard::apply_cut(state);
            commands.extend(clipboard::send(state));
        }
    }

    let ids: Vec<engine_core::EntryId> = summary
        .completed
        .iter()
        .filter_map(|item| item.result.as_ref().map(|entry| entry.id.clone()))
        .collect();
    if !ids.is_empty() {
        state.pending_select = ids;
        commands.extend(selection::resolve_pending(state));
    }
    commands
}

/// Drops `paths` from the Selection and the Clipboard
/// (Requirement 20.7).
fn forget_paths(state: &mut AppState, paths: &[VfsPath]) -> Vec<Command> {
    let mut commands = Vec::new();
    if !paths.is_empty() {
        let selected: Vec<ViewSessionId> = state
            .selection
            .ids()
            .iter()
            .filter(|id| {
                let host = HostSessionId::from((*id).clone());
                state
                    .entries
                    .location
                    .iter()
                    .chain(
                        state
                            .entries
                            .children
                            .iter()
                            .flat_map(|(_, children)| children.iter()),
                    )
                    .find(|(candidate, _)| candidate == &host)
                    .is_some_and(|(_, entry)| paths.contains(&entry.path))
            })
            .cloned()
            .collect();
        if !selected.is_empty() {
            let ids = state
                .selection
                .ids()
                .iter()
                .filter(|id| !selected.contains(id))
                .cloned()
                .collect::<Vec<_>>();
            let anchor = state.selection.anchor().cloned();
            let focus = state.selection.focus().cloned();
            let next = Selection::from_parts(
                ids.iter().cloned(),
                anchor.filter(|id| ids.contains(id)),
                focus.filter(|id| ids.contains(id)),
            );
            commands.extend(selection::apply(state, next));
        }
    }

    if state
        .clipboard
        .paths
        .iter()
        .any(|path| paths.contains(path))
    {
        state.clipboard.paths.retain(|path| !paths.contains(path));
        if state.clipboard.is_empty() {
            commands.extend(clipboard::clear(state));
        } else {
            clipboard::apply_cut(state);
            commands.extend(clipboard::send(state));
        }
    }
    commands
}

/// `Paste` enqueues a copy or move into the Location
/// (Requirements 19.1, 19.2, 19.5, 19.8).
pub fn paste(state: &mut AppState) -> Vec<Command> {
    if state.clipboard.is_empty() {
        return Vec::new();
    }
    let Some(destination) = state.location.clone() else {
        return Vec::new();
    };

    // Refuse a destination inside a Clipboard path before anything queues
    // (Requirement 19.5, PD-5).
    if let Some(source) = state
        .clipboard
        .paths
        .iter()
        .find(|path| destination.is_within(path))
    {
        return danger(
            state,
            format!(
                "Cannot paste into {} because it is inside {}",
                destination.display(),
                source.display()
            ),
        );
    }

    let kind = match state.clipboard.mode {
        Some(view_host::ClipboardMode::Cut) => OperationKind::Move,
        _ => OperationKind::Copy,
    };
    enqueue(
        state,
        OperationRequest {
            kind,
            sources: state.clipboard.paths.clone(),
            destination: Some(destination),
        },
    )
}

/// `Trash` enqueues without a dialog (Requirement 20.1).
pub fn trash(state: &mut AppState) -> Vec<Command> {
    let paths = selected_paths(state);
    if paths.is_empty() {
        return Vec::new();
    }
    enqueue(
        state,
        OperationRequest {
            kind: OperationKind::Trash,
            sources: paths,
            destination: None,
        },
    )
}

/// `DeletePermanently` asks first (Requirement 20.3).
pub fn delete_permanently(state: &mut AppState) -> Vec<Command> {
    let paths = selected_paths(state);
    if paths.is_empty() {
        return Vec::new();
    }
    let names = first_names(state, &paths);
    state.dialog = Some(PendingDialog::DeletePermanently {
        paths: paths.clone(),
    });
    apply_host_update(
        state,
        HostUpdate::OpenDialog(DialogRequest::DeletePermanently {
            count: paths.len() as u64,
            names,
        }),
    )
}

/// `ConfirmDeletePermanently` enqueues (Requirement 20.4).
pub fn confirm_delete_permanently(state: &mut AppState) -> Vec<Command> {
    let Some(PendingDialog::DeletePermanently { paths }) = state.dialog.take() else {
        return Vec::new();
    };
    let mut commands = enqueue(
        state,
        OperationRequest {
            kind: OperationKind::DeletePermanently,
            sources: paths,
            destination: None,
        },
    );
    commands.extend(apply_host_update(state, HostUpdate::DialogClosed));
    commands
}

/// `ConfirmDeleteWithoutTrash` deletes exactly the Items the engine refused
/// (Requirement 20.6).
pub fn confirm_delete_without_trash(state: &mut AppState) -> Vec<Command> {
    let Some(PendingDialog::NoTrash { paths }) = state.dialog.take() else {
        return Vec::new();
    };
    let mut commands = enqueue(
        state,
        OperationRequest {
            kind: OperationKind::DeletePermanently,
            sources: paths,
            destination: None,
        },
    );
    commands.extend(apply_host_update(state, HostUpdate::DialogClosed));
    commands
}

/// `NewFolder` opens the dialog with the first free name
/// (Requirement 18.1).
pub fn new_folder(state: &mut AppState) -> Vec<Command> {
    let existing: Vec<String> = state
        .entries
        .location
        .iter()
        .map(|(_, entry)| entry.display_name.clone())
        .collect();
    let candidates = names::candidates(existing);
    let prefill = candidates
        .first()
        .cloned()
        .unwrap_or_else(|| "New folder".to_owned());
    state.dialog = Some(PendingDialog::NewFolder {
        candidates,
        attempt: 0,
    });
    apply_host_update(
        state,
        HostUpdate::OpenDialog(DialogRequest::NewFolder { name: prefill }),
    )
}

/// `CreateFolder` creates the name exactly as given (Requirement 18.2).
pub fn create_folder(state: &mut AppState, name: &str) -> Vec<Command> {
    let Some(parent) = state.location.clone() else {
        // The dialog can only be open while a Location is; if the Shell lost
        // it anyway, the request must not leave the dialog pending forever.
        return apply_host_update(state, HostUpdate::DialogRejected(no_location()));
    };
    vec![Command::CreateDir {
        generation: state.load_generation,
        parent,
        name: name.to_owned(),
    }]
}

/// How many numbered names a new file may try before giving up.
const FILE_ATTEMPTS: u64 = 100;

/// `NewFile` opens the name dialog with the first free name of its kind:
/// `New text document.txt`, then `New text document (2).txt` and so on.
/// Names are compared without case, so the suggestion is free on Windows too.
pub fn new_file(state: &mut AppState, kind: view_host::frame::state::NewFileKind) -> Vec<Command> {
    let existing: std::collections::HashSet<String> = state
        .entries
        .location
        .iter()
        .map(|(_, entry)| entry.display_name.to_lowercase())
        .collect();
    let (stem, extension) = (kind.stem(), kind.extension());
    let candidates: Vec<String> = (1..=FILE_ATTEMPTS)
        .map(|number| {
            if number == 1 {
                format!("{stem}{extension}")
            } else {
                format!("{stem} ({number}){extension}")
            }
        })
        .filter(|name| !existing.contains(&name.to_lowercase()))
        .collect();
    let prefill = candidates
        .first()
        .cloned()
        .unwrap_or_else(|| format!("{stem}{extension}"));
    state.dialog = Some(PendingDialog::NewFile {
        candidates,
        attempt: 0,
    });
    apply_host_update(
        state,
        HostUpdate::OpenDialog(DialogRequest::NewFile { name: prefill }),
    )
}

/// `CreateFile` creates an empty file with the name exactly as given.
pub fn create_file(state: &mut AppState, name: &str) -> Vec<Command> {
    let Some(parent) = state.location.clone() else {
        return apply_host_update(state, HostUpdate::DialogRejected(no_location()));
    };
    vec![Command::CreateFile {
        generation: state.load_generation,
        parent,
        name: name.to_owned(),
    }]
}

/// A `create_dir` reply (Requirements 18.3 to 18.6).
pub fn created(
    state: &mut AppState,
    generation: u64,
    name: String,
    result: engine_core::Result<engine_core::Entry>,
) -> Vec<Command> {
    // The dialog belongs to the Frame, not to the Location listing. A reply
    // that arrives after the Shell moved therefore still has to finish the
    // dialog: dropping it left the dialog open with its confirm control
    // disabled for as long as it stayed on screen, so the next Create press
    // did nothing at all. The generation only decides whether the new entry
    // can be selected in the Location the Shell shows now.
    let current = generation == state.load_generation;

    match result {
        Ok(entry) => {
            state.dialog = None;
            let mut commands = apply_host_update(state, HostUpdate::DialogClosed);
            if current {
                state.pending_select = vec![entry.id];
                commands.extend(selection::resolve_pending(state));
                commands.extend(refresh_if_not_live(state));
            }
            commands
        }
        // Retrying in a Location the Shell has left would create the folder in
        // the wrong place, so a stale `AlreadyExists` is reported instead.
        Err(EngineError::AlreadyExists { .. }) if current => retry_new_folder(state, &name),
        Err(error) => apply_host_update(state, HostUpdate::DialogRejected(error)),
    }
}

/// The rejection for a Name dialog whose Location is gone.
fn no_location() -> EngineError {
    EngineError::Internal {
        message: "no folder is open".to_owned(),
    }
}

/// The PD-4 walk: an `AlreadyExists` on the prefilled name tries the next
/// numbered name (Requirements 18.3, 18.4).
fn retry_new_folder(state: &mut AppState, submitted: &str) -> Vec<Command> {
    let Some(parent) = state.location.clone() else {
        return apply_host_update(state, HostUpdate::DialogRejected(no_location()));
    };
    // A new file walks its own candidates the same way a new folder does.
    let (candidates, attempt, file) = match state.dialog.as_ref().cloned() {
        Some(PendingDialog::NewFolder {
            candidates,
            attempt,
        }) => (candidates, attempt, false),
        Some(PendingDialog::NewFile {
            candidates,
            attempt,
        }) => (candidates, attempt, true),
        _ => {
            return apply_host_update(
                state,
                HostUpdate::DialogRejected(EngineError::AlreadyExists { path: parent }),
            );
        }
    };
    let prefilled = candidates
        .get(attempt)
        .is_some_and(|name| name == submitted);
    let next = attempt + 1;
    if !prefilled || next >= candidates.len() {
        let error = EngineError::AlreadyExists { path: parent };
        return apply_host_update(state, HostUpdate::DialogRejected(error));
    }
    let name = candidates[next].clone();
    let generation = state.load_generation;
    if file {
        state.dialog = Some(PendingDialog::NewFile {
            candidates,
            attempt: next,
        });
        vec![Command::CreateFile {
            generation,
            parent,
            name,
        }]
    } else {
        state.dialog = Some(PendingDialog::NewFolder {
            candidates,
            attempt: next,
        });
        vec![Command::CreateDir {
            generation,
            parent,
            name,
        }]
    }
}
/// `Rename` needs exactly one selected entry (Requirement 18.7).
pub fn rename_request(state: &mut AppState) -> Vec<Command> {
    if state.selection.len() != 1 {
        return Vec::new();
    }
    let Some(id) = state.selection.ids().iter().next().cloned() else {
        return Vec::new();
    };
    let id = HostSessionId::from(id);
    let Some((path, entry)) = state.plugin.as_ref().and_then(|plugin| plugin.resolve(&id)) else {
        return Vec::new();
    };
    let name = entry
        .as_ref()
        .map(|entry| entry.display_name.clone())
        .or_else(|| path.display_name())
        .unwrap_or_default();
    let is_folder = entry
        .as_ref()
        .is_some_and(|entry| entry.kind == engine_core::EntryKind::Directory)
        || entry.is_none();

    state.dialog = Some(PendingDialog::Rename { path });
    apply_host_update(
        state,
        HostUpdate::OpenDialog(DialogRequest::Rename { name, is_folder }),
    )
}

/// `SubmitRename` renames with the name exactly as given
/// (Requirement 18.8).
pub fn submit_rename(state: &mut AppState, name: &str) -> Vec<Command> {
    let Some(PendingDialog::Rename { path }) = state.dialog.as_ref().cloned() else {
        return Vec::new();
    };
    vec![Command::Rename {
        generation: state.load_generation,
        path,
        name: name.to_owned(),
    }]
}

/// A `rename` reply (Requirements 18.9, 18.10).
pub fn renamed(
    state: &mut AppState,
    generation: u64,
    _path: VfsPath,
    result: engine_core::Result<engine_core::Entry>,
) -> Vec<Command> {
    // As with `created`, the dialog must finish even when the Shell has moved:
    // the generation only gates selecting the renamed entry.
    let current = generation == state.load_generation;

    match result {
        Ok(entry) => {
            state.dialog = None;
            let mut commands = apply_host_update(state, HostUpdate::DialogClosed);
            if current {
                state.pending_select = vec![entry.id];
                commands.extend(selection::resolve_pending(state));
                commands.extend(refresh_if_not_live(state));
            }
            commands
        }
        Err(error) => apply_host_update(state, HostUpdate::DialogRejected(error)),
    }
}

/// Cancels the running operation and keeps the queue (Requirement 17.9).
pub fn cancel(state: &mut AppState) {
    if let Some(running) = state.running.as_ref() {
        running.cancel.cancel();
    }
}

/// Publishes the running operation and the queued count
/// (Requirements 17.6, 17.7).
pub fn send_status(state: &mut AppState) -> Vec<Command> {
    let status = state.running.as_ref().map(|running| OperationStatus {
        kind: label(running.kind),
        items_total: running.items_total,
        items_done: running.items_done,
        bytes_total: running.bytes_total,
        bytes_done: running.bytes_done,
    });
    let queued = state.op_queue.len() as u32;
    apply_host_update(state, HostUpdate::Operation { status, queued })
}

/// Re-lists the Location when the watch is not live, so the model holds what
/// the operation changed (Requirements 17.13, 18.12).
fn refresh_if_not_live(state: &mut AppState) -> Vec<Command> {
    if state.watch == WatchLife::Live {
        return Vec::new();
    }
    folder::refresh(state)
}

/// The selected entries' paths (Requirements 20.1, 20.4).
fn selected_paths(state: &AppState) -> Vec<VfsPath> {
    let Some(plugin) = state.plugin.as_ref() else {
        return Vec::new();
    };
    state
        .selection
        .ids()
        .iter()
        .filter_map(|id| {
            let id = HostSessionId::from(id.clone());
            plugin.resolve(&id).map(|(path, _)| path)
        })
        .collect()
}

/// The first three display names of `paths`, for a dialog
/// (Requirements 20.3, 20.5).
fn first_names(state: &AppState, paths: &[VfsPath]) -> Vec<String> {
    paths
        .iter()
        .take(3)
        .map(|path| {
            state
                .entries
                .location
                .iter()
                .chain(
                    state
                        .entries
                        .children
                        .iter()
                        .flat_map(|(_, children)| children.iter()),
                )
                .find(|(_, entry)| &entry.path == path)
                .map_or_else(
                    || {
                        path.display_name()
                            .unwrap_or_else(|| path.display().to_string())
                    },
                    |(_, entry)| entry.display_name.clone(),
                )
        })
        .collect()
}

/// Whether the engine refused a Trash for this Item (Requirement 20.5).
fn trash_unsupported(error: &EngineError) -> bool {
    matches!(error, EngineError::Unsupported { operation } if operation == "trash")
}

/// The frame's verb for one kind (Requirements 17.7, 20.2).
fn label(kind: OperationKind) -> OperationLabel {
    match kind {
        OperationKind::Copy => OperationLabel::Copy,
        OperationKind::Move => OperationLabel::Move,
        OperationKind::Trash => OperationLabel::Trash,
        _ => OperationLabel::DeletePermanently,
    }
}

/// The noun a failure notification uses.
fn verb(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::Copy => "copy",
        OperationKind::Move => "move",
        OperationKind::Trash => "Trash",
        _ => "delete",
    }
}

/// The short reason the frame uses for one engine error.
fn short(error: &EngineError) -> String {
    view_host::wording::short_reason(error, LocationPath::host_style())
}

/// A danger notification with no details.
fn danger(state: &mut AppState, text: String) -> Vec<Command> {
    apply_host_update(
        state,
        HostUpdate::Notify(NotificationSpec {
            text,
            tone: Tone::Danger,
            details: Vec::new(),
            raised_at: state.now,
        }),
    )
}
