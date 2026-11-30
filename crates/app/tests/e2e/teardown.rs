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
    // The read limit is left far above the teardown deadline, so the worker
    // stays blocked instead of timing out (Requirement 14.4). The hang outlasts
    // the 5 s budget, so the worker is still inside the read when it expires.
    bounded_read_hooks::set_limit(Duration::from_secs(60));
    bounded_read_hooks::hang_on(&module, Duration::from_secs(8));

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

    // Wait until the worker is inside its hung `require` read, instead of
    // sleeping and hoping. A fixed sleep raced it: under the load of a full
    // workspace run it could expire before the render asked for the module, and
    // teardown then had nothing to detach (`live_workers` was 0). The `send`
    // above is what delivers the listing reply that asks for the render, so the
    // wait has to come after it.
    let entered = Instant::now() + Duration::from_secs(5);
    while bounded_read_hooks::hangs_started() == 0 {
        assert!(
            Instant::now() < entered,
            "the worker never entered its hung read"
        );
        std::thread::sleep(Duration::from_millis(5));
    }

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
