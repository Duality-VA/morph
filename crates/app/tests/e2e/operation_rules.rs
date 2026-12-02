//! Operation rule examples.
//!
//! Requirements 8.6, 16.5, 16.6, 17.1, 17.3, 17.4, 17.5, 17.8, 17.9, 18.1,
//! 18.3, 18.4, 18.12, 19.4, 19.5, 19.6, 20.5, 20.6.

use std::sync::Arc;

use engine_core::{EngineError, OperationKind, OperationRequest, ProviderId, RootKind};
use engine_fs_local::provider::LocalFs;
use engine_fs_local::testing::{FakePlatform, FixtureChange, GatedPlatform};
use morph::message::Msg;
use morph::state::PendingDialog;
use morph::update::operations;
use view_host::FrameMessage;
use view_host::frame::dialog::{Dialog, DialogMessage};
use view_host::frame::keymap::{KeyChord, KeyName, Mods};
use view_model::action::Action;

use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, fixtures, open_path, store_id};

fn platform() -> FakePlatform {
    FakePlatform::builder()
        .dir("home")
        .file("home/report.pdf", b"%PDF-1.4")
        .file("home/alpha.txt", b"alpha")
        .file("home/notes.txt", b"notes")
        .dir("home/docs")
        .add_root("home", None, RootKind::Home)
        .build()
}

fn driver() -> HeadlessDriver {
    let mut driver =
        HeadlessDriver::over_platform(platform(), vec![fixtures::tree_root()]).expect("a driver");
    driver.boot();
    driver.wait_until(|state| state.template.is_some());
    driver
}

/// Sends a Ctrl chord the way a TextWins binding arrives.
fn ctrl(driver: &mut HeadlessDriver, key: char) {
    driver.send(Msg::Frame(FrameMessage::TextFocusResolved {
        chord: KeyChord {
            key: KeyName::Char(key),
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
        },
        focused: false,
    }));
}

fn key(driver: &mut HeadlessDriver, name: KeyName, mods: Mods) {
    driver.send(Msg::Frame(FrameMessage::TextFocusResolved {
        chord: KeyChord { key: name, mods },
        focused: false,
    }));
}

fn select(driver: &mut HeadlessDriver, name: &str) {
    let id = store_id(driver, name).unwrap_or_else(|| panic!("no row named {name}"));
    let commands = morph::update::deliver_action(driver.state_mut(), Action::select([id]));
    driver.run_commands(commands);
}

fn selected_names(driver: &HeadlessDriver) -> Vec<String> {
    driver
        .state()
        .selection
        .ids()
        .iter()
        .filter_map(|id| driver.state().store.get(id).map(|entry| entry.name.clone()))
        .collect()
}

fn notifications(driver: &HeadlessDriver) -> Vec<String> {
    driver
        .state()
        .frame
        .notifications
        .iter()
        .map(|item| item.spec.text.clone())
        .collect()
}

/// A copy paste into the source folder keeps both and selects the copy
/// (Requirements 19.1, 19.2, 19.3, 26.6).
#[test]
fn a_copy_paste_keeps_both_and_selects_the_copy() {
    let mut driver = driver();
    select(&mut driver, "report.pdf");
    ctrl(&mut driver, 'c');
    ctrl(&mut driver, 'v');
    driver.wait_for_operation();

    driver.wait_until(|state| {
        state
            .store
            .entries()
            .iter()
            .any(|entry| entry.name == "report (1).pdf")
    });
    driver.wait_until(|state| !state.selection.is_empty() && state.selection_sent.count == 1);

    assert_eq!(selected_names(&driver), vec!["report (1).pdf".to_owned()]);
    assert_eq!(
        driver.state().clipboard.mode,
        Some(view_host::ClipboardMode::Copy),
        "a copy paste keeps the Clipboard"
    );
}

/// A clean cut paste moves the entry and clears the Clipboard
/// (Requirements 16.5, 19.1).
#[test]
fn a_clean_cut_paste_moves_and_clears_the_clipboard() {
    let mut driver = driver();
    select(&mut driver, "alpha.txt");
    ctrl(&mut driver, 'x');
    open_path(&mut driver, &fake_path("home/docs"));

    ctrl(&mut driver, 'v');
    driver.wait_for_operation();
    driver.wait_until(|state| {
        state
            .store
            .entries()
            .iter()
            .any(|entry| entry.name == "alpha.txt")
    });
    driver.wait_until(|state| state.clipboard.is_empty());

    assert_eq!(
        driver.state().clipboard.mode,
        None,
        "a clean cut paste clears the Clipboard"
    );
    assert_eq!(selected_names(&driver), vec!["alpha.txt".to_owned()]);
}

/// A paste into a Clipboard folder is refused before anything queues
/// (Requirement 19.5).
#[test]
fn a_paste_inside_a_clipboard_folder_is_refused() {
    let mut driver = driver();
    select(&mut driver, "docs");
    ctrl(&mut driver, 'c');
    open_path(&mut driver, &fake_path("home/docs"));

    ctrl(&mut driver, 'v');

    assert!(driver.state().running.is_none());
    assert!(driver.state().op_queue.is_empty());
    assert!(
        notifications(&driver)
            .iter()
            .any(|text| text.contains("inside") && text.contains("docs")),
        "{:?}",
        notifications(&driver)
    );
}

/// A paste whose source disappeared reports `It no longer exists`
/// (Requirement 19.6).
#[test]
fn a_missing_source_reads_it_no_longer_exists() {
    let mut driver = driver();
    select(&mut driver, "alpha.txt");
    ctrl(&mut driver, 'c');
    driver.apply(&FixtureChange::Remove {
        path: "home/alpha.txt".into(),
    });
    driver.wait_until(|state| {
        state
            .entries
            .location
            .iter()
            .all(|(_, entry)| entry.display_name != "alpha.txt")
    });

    ctrl(&mut driver, 'v');
    driver.wait_for_operation();

    let details: Vec<(String, String)> = driver
        .state()
        .frame
        .notifications
        .iter()
        .flat_map(|item| item.spec.details.clone())
        .map(|line| (line.path, line.reason))
        .collect();
    assert!(
        details
            .iter()
            .any(|(path, reason)| path.contains("alpha.txt") && reason == "It no longer exists"),
        "{details:?}"
    );
}

/// `Trash` runs without a dialog and drops the entry from the Selection
/// (Requirements 20.1, 20.2, 20.7).
#[test]
fn trash_runs_without_a_dialog() {
    let mut driver = driver();
    select(&mut driver, "notes.txt");

    key(&mut driver, KeyName::Delete, Mods::default());
    driver.wait_for_operation();
    driver.wait_until(|state| {
        state
            .entries
            .location
            .iter()
            .all(|(_, entry)| entry.display_name != "notes.txt")
    });

    assert!(
        notifications(&driver)
            .iter()
            .any(|text| text.contains("Moved 1 item to Trash")),
        "{:?}",
        notifications(&driver)
    );
    assert!(driver.state().selection.is_empty());
}

/// `DeletePermanently` asks first, then deletes (Requirements 20.3, 20.4).
#[test]
fn permanent_delete_asks_first() {
    let mut driver = driver();
    select(&mut driver, "notes.txt");

    key(
        &mut driver,
        KeyName::Delete,
        Mods {
            shift: true,
            ..Mods::default()
        },
    );

    match driver.state().frame.dialog {
        Some(Dialog::DeletePermanently(ref dialog)) => assert_eq!(dialog.count, 1),
        ref other => panic!("the dialog did not open: {other:?}"),
    }

    driver.send(Msg::Frame(FrameMessage::Dialog(DialogMessage::Submit)));
    driver.wait_for_operation();
    driver.wait_until(|state| {
        state
            .entries
            .location
            .iter()
            .all(|(_, entry)| entry.display_name != "notes.txt")
    });
    assert!(driver.state().frame.dialog.is_none());
}

/// A Trash the platform refuses opens the No_Trash dialog for exactly those
/// Items, and the confirmation deletes them (Requirements 20.5, 20.6).
#[test]
fn a_refused_trash_opens_the_no_trash_dialog() {
    let platform = FakePlatform::builder()
        .dir("home")
        .file("home/notes.txt", b"notes")
        .dir("share")
        .file("share/shared.txt", b"shared")
        .add_root("home", None, RootKind::Home)
        .add_root("share", None, RootKind::Network)
        .build();
    let mut driver =
        HeadlessDriver::over_platform(platform, vec![fixtures::tree_root()]).expect("a driver");
    driver.boot();
    driver.wait_until(|state| state.template.is_some());
    open_path(&mut driver, &fake_path("share"));
    driver.wait_until(|state| state.active_instance.is_some());
    select(&mut driver, "shared.txt");

    key(&mut driver, KeyName::Delete, Mods::default());
    driver.wait_for_operation();

    match driver.state().dialog {
        Some(PendingDialog::NoTrash { ref paths }) => {
            assert_eq!(paths.len(), 1);
            assert!(paths[0].display().contains("shared.txt"));
        }
        ref other => panic!("the No_Trash dialog did not open: {other:?}"),
    }
    match driver.state().frame.dialog {
        Some(Dialog::NoTrash(ref dialog)) => assert_eq!(dialog.count, 1),
        ref other => panic!("the frame has no No_Trash dialog: {other:?}"),
    }

    driver.send(Msg::Frame(FrameMessage::Dialog(DialogMessage::Submit)));
    driver.wait_for_operation();
    driver.wait_until(|state| {
        state
            .entries
            .location
            .iter()
            .all(|(_, entry)| entry.display_name != "shared.txt")
    });
}

/// A held operation queues the next one and the frame shows the count; a
/// cancel keeps the queue and the next one starts (Requirements 17.1, 17.3,
/// 17.4, 17.9).
#[test]
fn a_queued_operation_waits_and_a_cancel_keeps_the_queue() {
    let base = FakePlatform::builder()
        .dir("home")
        .file("home/alpha.txt", b"alpha")
        .file("home/beta.txt", b"beta")
        .add_root("home", None, RootKind::Home)
        .build();
    let gated = Arc::new(GatedPlatform::new(base));
    let provider = LocalFs::new(
        ProviderId::new(morph::engine::PROVIDER_ID),
        Arc::clone(&gated),
    );
    let mut driver = HeadlessDriver::over_vfs(Arc::new(provider), vec![fixtures::tree_root()])
        .expect("a driver");
    driver.boot();
    driver.wait_until(|state| state.template.is_some());

    // Hold the next directory read, so the first copy stays running.
    gated.gate().close();
    let first = OperationRequest {
        kind: OperationKind::Copy,
        sources: vec![fake_path("home/alpha.txt")],
        destination: Some(fake_path("home")),
    };
    let second = OperationRequest {
        kind: OperationKind::Copy,
        sources: vec![fake_path("home/beta.txt")],
        destination: Some(fake_path("home")),
    };
    let mut commands = operations::enqueue(driver.state_mut(), first);
    commands.extend(operations::enqueue(driver.state_mut(), second));
    driver.run_commands(commands);

    assert!(driver.state().running.is_some());
    assert_eq!(driver.state().op_queue.len(), 1);
    assert_eq!(driver.state().frame.queued_operations, 1);

    // Cancel the running one; the queue survives, then both end once the
    // gate lets the engine roll back.
    driver.send(Msg::Frame(FrameMessage::CancelOperation));
    gated.gate().release();
    driver.wait_for_operation();

    assert!(
        driver.state().op_queue.is_empty() && driver.state().running.is_none(),
        "the queued operation ran after the cancelled one ended"
    );
}

/// A `start` error reports that nothing was touched and starts the next
/// operation (Requirement 17.5).
#[test]
fn a_start_error_starts_the_next_operation() {
    let mut driver = driver();
    let missing = OperationRequest {
        kind: OperationKind::Copy,
        sources: vec![fake_path("home/missing.txt")],
        // A copy needs a destination, so `Vfs::start` refuses the request
        // before any file is touched (Requirement 17.5).
        destination: None,
    };
    let good = OperationRequest {
        kind: OperationKind::Copy,
        sources: vec![fake_path("home/alpha.txt")],
        destination: Some(fake_path("home")),
    };

    let mut commands = operations::enqueue(driver.state_mut(), missing);
    commands.extend(operations::enqueue(driver.state_mut(), good));
    driver.run_commands(commands);
    driver.wait_for_operation();
    driver.wait_until(|state| {
        state
            .entries
            .location
            .iter()
            .any(|(_, entry)| entry.display_name == "alpha (1).txt")
    });

    assert!(
        notifications(&driver)
            .iter()
            .any(|text| text.contains("No file was touched")),
        "{:?}",
        notifications(&driver)
    );
}

/// The prefill skips hidden names too (Requirement 18.1).
#[test]
fn the_new_folder_prefill_skips_hidden_names() {
    let platform = FakePlatform::builder()
        .dir("home")
        .dir("home/New folder")
        .dir("home/New folder (2)")
        .hidden("home/New folder (2)")
        .add_root("home", None, RootKind::Home)
        .build();
    let mut driver =
        HeadlessDriver::over_platform(platform, vec![fixtures::tree_root()]).expect("a driver");
    driver.boot();
    driver.wait_until(|state| state.template.is_some());

    driver.send(Msg::Frame(FrameMessage::Key {
        chord: KeyChord {
            key: KeyName::Char('n'),
            mods: Mods {
                ctrl: true,
                shift: true,
                ..Mods::default()
            },
        },
        repeat: false,
        captured: false,
    }));

    match driver.state().dialog {
        Some(PendingDialog::NewFolder { ref candidates, .. }) => assert_eq!(
            candidates.first().map(String::as_str),
            Some("New folder (3)")
        ),
        ref other => panic!("the dialog did not open: {other:?}"),
    }
}

/// The retry walk stops at 99 attempts and rejects the dialog
/// (Requirement 18.4).
#[test]
fn the_new_folder_retry_stops_at_ninety_nine_attempts() {
    let mut driver = driver();
    let candidates = morph::update::names::candidates(Vec::<String>::new());
    let last = candidates[98].clone();
    driver.state_mut().dialog = Some(PendingDialog::NewFolder {
        candidates,
        attempt: 98,
    });
    let generation = driver.state().load_generation;

    let commands = operations::created(
        driver.state_mut(),
        generation,
        last,
        Err(EngineError::AlreadyExists {
            path: fake_path("home"),
        }),
    );
    driver.run_commands(commands);

    match driver.state().dialog {
        Some(PendingDialog::NewFolder { attempt: 98, .. }) => {}
        ref other => panic!("the dialog closed instead of rejecting: {other:?}"),
    }
}

/// A created entry is selected only once `Runtime::entries()` holds it
/// (Requirements 18.6, 18.12).
#[test]
fn a_created_entry_is_selected_once_it_is_listed() {
    let mut driver = driver();
    driver.send(Msg::Frame(FrameMessage::Key {
        chord: KeyChord {
            key: KeyName::Char('n'),
            mods: Mods {
                ctrl: true,
                shift: true,
                ..Mods::default()
            },
        },
        repeat: false,
        captured: false,
    }));
    driver.send(Msg::Frame(FrameMessage::Dialog(DialogMessage::Submit)));
    driver.wait_for_operation();
    driver.wait_until(|state| !state.pending_select.is_empty() || !state.selection.is_empty());
    driver.wait_until(|state| !state.selection.is_empty());

    assert_eq!(selected_names(&driver), vec!["New folder".to_owned()]);
    assert!(
        driver.state().pending_select.is_empty(),
        "the pending selection resolved"
    );
}

/// `Progress` maps to the status update and accepts growing totals
/// (Requirements 17.6, 17.7, 17.8).
#[test]
fn progress_maps_to_the_operation_status() {
    let mut driver = driver();
    driver.state_mut().running = Some(morph::state::RunningOp::new(OperationKind::Copy));
    let generation = driver.state().load_generation;

    for (done, total, bytes_done, bytes_total) in [(1u64, 4u64, 10u64, 100u64), (2, 5, 40, 300)] {
        driver.send(Msg::Reply(morph::message::Reply::OperationEvent {
            generation,
            event: engine_core::OperationEvent::Progress {
                items_done: done,
                items_total: total,
                bytes_done,
                bytes_total,
                current: None,
            },
        }));

        let status = driver
            .state()
            .frame
            .operation
            .as_ref()
            .expect("the status bar shows the operation");
        assert_eq!(status.items_done, done);
        assert_eq!(status.items_total, total);
        assert_eq!(status.bytes_done, bytes_done);
        assert_eq!(status.bytes_total, bytes_total);
        assert_eq!(status.kind, view_host::OperationLabel::Copy);
    }
}

/// A reply for a Location the Shell already left is dropped
/// (Requirements 8.6, 18.12).
#[test]
fn a_stale_generation_reply_is_dropped() {
    let mut driver = driver();
    let stale = driver.state().load_generation;
    open_path(&mut driver, &fake_path("home/docs"));

    let entry = engine_core::Entry {
        id: engine_core::EntryId::new("stale"),
        path: fake_path("home/stale"),
        display_name: "stale".to_owned(),
        kind: engine_core::EntryKind::Directory,
        size: None,
        modified_at: None,
        created_at: None,
        accessed_at: None,
        readonly: false,
        hidden: false,
        symlink_target: None,
        details: Default::default(),
    };
    driver.send(Msg::Reply(morph::message::Reply::Created {
        generation: stale,
        name: "stale".to_owned(),
        result: Ok(entry),
    }));

    assert!(driver.state().pending_select.is_empty());
    assert!(driver.state().selection.is_empty());
    assert!(
        driver.state().dialog.is_none(),
        "a stale reply opens nothing"
    );
}

/// A create reply that arrives after the Shell moved still closes the open
/// New-folder dialog (Requirement 18.2, 18.6).
///
/// The dialog is Frame state: dropping the reply left it open with its
/// confirm control disabled, so the next Create press did nothing at all —
/// no folder, no error, no closed dialog.
#[test]
fn a_stale_create_reply_still_closes_the_dialog() {
    let mut driver = driver();
    key(
        &mut driver,
        KeyName::Char('n'),
        Mods {
            ctrl: true,
            shift: true,
            ..Mods::default()
        },
    );
    let stale = driver.state().load_generation;
    assert!(matches!(
        driver.state().dialog,
        Some(PendingDialog::NewFolder { .. })
    ));
    // A submitted dialog is pending until its reply arrives.
    driver
        .state_mut()
        .frame
        .dialog
        .as_mut()
        .expect("the dialog is open")
        .set_pending(true);

    // The Shell moves to another Location while the create is in flight.
    open_path(&mut driver, &fake_path("home/docs"));
    assert!(
        driver.state().frame.dialog.is_some(),
        "the modal survives the move"
    );

    let entry = engine_core::Entry {
        id: engine_core::EntryId::new("created elsewhere"),
        path: fake_path("home/created elsewhere"),
        display_name: "created elsewhere".to_owned(),
        kind: engine_core::EntryKind::Directory,
        size: None,
        modified_at: None,
        created_at: None,
        accessed_at: None,
        readonly: false,
        hidden: false,
        symlink_target: None,
        details: Default::default(),
    };
    let commands = operations::created(
        driver.state_mut(),
        stale,
        "created elsewhere".to_owned(),
        Ok(entry),
    );
    driver.run_commands(commands);

    assert!(
        driver.state().frame.dialog.is_none(),
        "the stale reply closes the dialog instead of stranding it"
    );
    assert!(
        driver.state().pending_select.is_empty() && driver.state().selection.is_empty(),
        "a stale reply selects nothing in the new Location"
    );
}

/// A create request with no open Location rejects the dialog visibly instead
/// of leaving it pending forever (Requirement 18.2).
#[test]
fn a_create_request_without_a_location_rejects_the_dialog() {
    let mut driver = driver();
    key(
        &mut driver,
        KeyName::Char('n'),
        Mods {
            ctrl: true,
            shift: true,
            ..Mods::default()
        },
    );
    driver
        .state_mut()
        .frame
        .dialog
        .as_mut()
        .expect("the dialog is open")
        .set_pending(true);
    driver.state_mut().location = None;

    let commands = operations::create_folder(driver.state_mut(), "orphan");
    driver.run_commands(commands);

    let dialog = driver
        .state()
        .frame
        .dialog
        .as_ref()
        .expect("the dialog stays open");
    assert!(!dialog.pending(), "the confirm control is usable again");
    assert!(
        dialog
            .name()
            .and_then(|name| name.error.as_deref())
            .is_some_and(|error| !error.is_empty()),
        "the rejection is visible"
    );
    assert!(
        driver.state().frame.dialog.is_some(),
        "the user can correct the name and retry"
    );
}
