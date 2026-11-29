//! Scenario: delete to Trash, then delete permanently with Shift+Delete and its
//! confirmation (task 22.8, Requirements 26.9, 26.15).
//!
//! The Fake_Provider's Trash is in memory, so its variant runs in-process
//! always. The real-directory variant must never fill the machine's real
//! Trash without permission: on Linux it re-executes this test binary with
//! `XDG_DATA_HOME` inside a temporary directory, and on Windows it runs only
//! when `MORPH_WINDOWS_TRASH_TESTS=1` is set, as the Recycle Bin group of
//! `AGENTS.md` requires.

use morph::message::Msg;
use view_host::FrameMessage;
use view_host::frame::dialog::DialogMessage;
use view_host::frame::keymap::{KeyName, Mods};

use crate::support::scenario::{Scenario, Tree, run_fake, text_chord, tree_plugin};

/// Set in the Linux child process that does the real Trash work.
const CHILD_ENV: &str = "MORPH_E2E_TRASH_CHILD";

fn tree() -> Tree {
    Tree::new()
        .dir("home")
        .file("home/notes.txt", b"notes")
        .file("home/trashme.txt", b"trash me")
        .dir("home/docs")
}

fn notifications(scenario: &Scenario) -> Vec<String> {
    scenario
        .driver()
        .state()
        .frame
        .notifications
        .iter()
        .map(|item| item.spec.text.clone())
        .collect()
}

/// The two deletes, asserted on the model and, for a real directory, on disk.
fn delete_in(scenario: &mut Scenario) {
    scenario.wait_for_template();
    scenario.select(&["trashme.txt"]);
    text_chord(scenario, KeyName::Delete, Mods::default());
    scenario.driver_mut().wait_for_operation();
    scenario.wait_until_gone("trashme.txt");

    assert!(
        notifications(scenario)
            .iter()
            .any(|text| text.contains("Moved 1 item to Trash")),
        "{}: the Trash notification: {:?}",
        scenario.provider(),
        notifications(scenario)
    );
    if scenario.is_real() {
        assert!(
            !scenario.exists("trashme.txt"),
            "{}: the trashed file left its folder",
            scenario.provider()
        );
    }

    // Shift+Delete asks first, then deletes permanently.
    scenario.select(&["notes.txt"]);
    text_chord(
        scenario,
        KeyName::Delete,
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    match scenario.driver().state().frame.dialog {
        Some(view_host::frame::dialog::Dialog::DeletePermanently(ref dialog)) => {
            assert_eq!(
                dialog.count,
                1,
                "{}: the confirmation names one entry",
                scenario.provider()
            );
        }
        ref other => {
            panic!(
                "{}: the Delete dialog did not open: {other:?}",
                scenario.provider()
            );
        }
    }
    scenario
        .driver_mut()
        .send(Msg::Frame(FrameMessage::Dialog(DialogMessage::Submit)));
    scenario.driver_mut().wait_for_operation();
    scenario.wait_until_gone("notes.txt");

    assert!(
        scenario.driver().state().frame.dialog.is_none(),
        "{}: the confirmation closed",
        scenario.provider()
    );
    if scenario.is_real() {
        assert!(
            !scenario.exists("notes.txt"),
            "{}: the permanent delete reached the disk",
            scenario.provider()
        );
    }
    assert_eq!(
        scenario.names(),
        ["docs"],
        "{}: both deleted entries left the view",
        scenario.provider()
    );
}

#[test]
fn trash_and_permanent_delete() {
    if std::env::var_os(CHILD_ENV).is_some() {
        // The Linux child does the real-directory Trash work with its own
        // temporary `XDG_DATA_HOME`.
        crate::support::scenario::run_real(tree(), tree_plugin(), delete_in);
        return;
    }

    // The in-memory Trash always runs.
    run_fake(tree(), tree_plugin(), delete_in);
    real_variant();
}

/// The real-directory variant, gated per platform (Requirements 26.14, 26.15).
fn real_variant() {
    #[cfg(target_os = "linux")]
    {
        linux_real_variant();
    }
    #[cfg(windows)]
    {
        if std::env::var_os("MORPH_WINDOWS_TRASH_TESTS").is_some() {
            crate::support::scenario::run_real(tree(), tree_plugin(), delete_in);
        } else {
            println!(
                "skipped (real): the real-directory Trash variant runs only when \
                 MORPH_WINDOWS_TRASH_TESTS=1 is set (Requirement 26.15)"
            );
        }
    }
}

/// Runs the real variant in a child with a temporary `XDG_DATA_HOME`, so the
/// Trash lands in that directory and never in the runner's real Trash.
#[cfg(target_os = "linux")]
fn linux_real_variant() {
    let data = tempfile::TempDir::new().expect("a temporary XDG data home");
    let exe = std::env::current_exe().expect("the test binary");
    let output = std::process::Command::new(exe)
        .arg("--exact")
        .arg("scenario_delete::trash_and_permanent_delete")
        .arg("--nocapture")
        .env(CHILD_ENV, "1")
        .env("XDG_DATA_HOME", data.path())
        .output()
        .expect("the child test process");
    assert!(
        output.status.success(),
        "the child trash scenario failed: {}\n--- stdout ---\n{}\n--- stderr ---\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let trashed = data.path().join("Trash/files/trashme.txt");
    assert!(
        trashed.is_file(),
        "the entry is in the temporary Trash at {}",
        trashed.display()
    );
}
