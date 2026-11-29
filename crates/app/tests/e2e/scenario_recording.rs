//! The Recording_Vfs proof (Requirements 25.2, 25.3, 25.4).
//!
//! A deliberate `Vfs` call on the thread that drives the `Update_Function` makes
//! the check fail and names the call. The test covers only `Vfs` calls: the
//! `Location_API` does not pass through `Vfs`, and the plugin-host tests of
//! Requirement 28.7 cover its no-filesystem, no-blocking contract.

use std::any::Any;
use std::panic::AssertUnwindSafe;

use crate::support::scenario::{Scenario, Tree};

fn panic_text(payload: Box<dyn Any + Send>) -> String {
    match payload.downcast::<String>() {
        Ok(text) => *text,
        Err(payload) => match payload.downcast::<&str>() {
            Ok(text) => (*text).to_owned(),
            Err(_) => "a panic with a non-string payload".to_owned(),
        },
    }
}

#[test]
fn a_deliberate_vfs_call_on_the_driving_thread_fails_and_names_the_call() {
    Scenario::run(Tree::new().dir("home"), Vec::new(), |scenario| {
        let driver = scenario.driver_mut();
        // Every other test gets the guard from `settle`; this one makes the
        // offending call on purpose.
        driver.allow_driving_thread_calls();
        let runner = driver.runner();
        let received = runner.handle.block_on(runner.vfs.roots());
        assert!(
            received.is_ok(),
            "{}: the deliberate call ran",
            scenario.provider()
        );
        assert_eq!(
            scenario.driver().vfs_calls_on_driving_thread(),
            vec!["roots"],
            "{}: the call was recorded on the driving thread",
            scenario.provider()
        );

        let failure = std::panic::catch_unwind(AssertUnwindSafe(|| {
            scenario.driver().assert_vfs_idle_on_driving_thread();
        }));
        let message = panic_text(failure.expect_err("the check must fail"));
        assert!(
            message.contains("roots"),
            "{}: the failure names the call: {message}",
            scenario.provider()
        );

        // A Location_API call is not a `Vfs` call, so the log does not grow;
        // Requirement 28.7's plugin-host tests cover it instead.
        let before = scenario.driver().vfs_log().calls().len();
        let entries = scenario
            .driver()
            .state()
            .plugin
            .as_ref()
            .expect("the runtime")
            .entries();
        assert!(
            entries.is_ok(),
            "{}: the Location_API answered",
            scenario.provider()
        );
        assert_eq!(
            scenario.driver().vfs_log().calls().len(),
            before,
            "{}: the Recording_Vfs records no Location_API call",
            scenario.provider()
        );
    });
}
