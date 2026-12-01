//! Bounded teardown with a hung read.
//!
//! Required because Requirement 3.7 mandates it.
//!
//! **Validates: Requirements 3.2, 3.5, 3.6, 3.7, 14.4**

use std::sync::Arc;
use std::time::{Duration, Instant};

use engine_core::{OperationKind, OperationRequest, ProviderId, RootKind};
use engine_fs_local::provider::LocalFs;
use engine_fs_local::testing::{FakePlatform, GatedPlatform};
use morph::update::teardown::{self, Budget};
use plugin_host::bounded_read_hooks;

use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, fixtures};

/// A worker blocked in a hung `require` read and an operation held by the
/// gate must not keep teardown past its bound.
#[test]
fn teardown_ends_within_five_seconds_with_a_hung_worker_and_a_held_operation() {
    let module = fixtures::slow_root().join("slow-render").join("slow.lua");
    // The read limit is left far above the wait and teardown deadlines, so the
    // worker stays blocked instead of timing out (Requirement 14.4). Twelve
    // seconds outlasts the 5 s wait plus the 5 s teardown budget with slack.
    bounded_read_hooks::set_limit(Duration::from_secs(60));
    bounded_read_hooks::hang_on(&module, Duration::from_secs(12));

    let base = FakePlatform::builder()
        .dir("home")
        .file("home/notes.txt", b"notes")
        .dir("home/folder")
        .file("home/folder/inside.txt", b"inside")
        .dir("home/generated")
        .add_root("home", None, RootKind::Home)
        .build();
    let gated = Arc::new(GatedPlatform::new(base));
    let provider = LocalFs::new(
        ProviderId::new(morph::engine::PROVIDER_ID),
        Arc::clone(&gated),
    );
    let mut driver = HeadlessDriver::over_vfs(Arc::new(provider), vec![fixtures::slow_root()])
        .expect("a driver");
    driver.boot();
    driver.wait_until(|state| state.plugin.is_some());

    // Hold the operation on the platform's directory read.
    gated.gate().close();
    let request = OperationRequest {
        kind: OperationKind::Copy,
        sources: vec![fake_path("home/folder")],
        destination: Some(fake_path("home/generated")),
    };
    let commands = morph::update::operations::enqueue(driver.state_mut(), request);
    driver.run_commands(commands);
    assert!(
        gated.gate().wait_for_waiter(Duration::from_secs(2)),
        "the operation reached the blocked read"
    );
    assert!(
        driver.state().running.is_some(),
        "an operation is still running"
    );

    // A progress report names the Item in progress, which the teardown log
    // needs when `Finished` never arrives (Requirement 3.5).
    let generation = driver.state().load_generation;
    driver.send(morph::message::Msg::Reply(
        morph::message::Reply::OperationEvent {
            generation,
            event: engine_core::OperationEvent::Progress {
                items_done: 0,
                items_total: 1,
                bytes_done: 0,
                bytes_total: 0,
                current: Some(fake_path("home/folder/inside.txt")),
            },
        },
    ));

    // Wait until the worker is inside its hung `require` read. The driver has
    // to keep pumping messages here: the render is requested by a plugin
    // response, which can arrive after the progress `send` has settled. A bare
    // spin left that response unread under full-suite load, so the worker never
    // entered the read and teardown had nothing to detach.
    let entered = driver.wait_until_within(Duration::from_secs(5), |_| {
        bounded_read_hooks::hangs_started() > 0
    });
    assert!(entered, "the worker never entered its hung read");

    let commands = teardown::begin(driver.state_mut());
    driver.run_commands(commands);
    let done = Arc::clone(&driver.runner().operation_done);
    let started = Instant::now();
    let report = teardown::run(driver.state_mut(), &done, Budget::default());
    let elapsed = started.elapsed();

    gated.gate().release();
    bounded_read_hooks::reset();

    assert!(
        elapsed < Budget::TOTAL,
        "teardown took {elapsed:?}, past the 5-second bound"
    );
    assert!(
        report.live_workers > 0,
        "the blocked worker is detached and counted"
    );
    let operation = report
        .operation
        .expect("the held operation did not report Finished in time");
    assert_eq!(operation.kind, OperationKind::Copy);
    let current = operation
        .current
        .expect("the latest Progress named the Item in progress");
    assert!(
        current.display().contains("inside.txt"),
        "the logged source names the Item in progress: {}",
        current.display()
    );
    assert_eq!(driver.state().phase, morph::state::Phase::TearingDown);
}
