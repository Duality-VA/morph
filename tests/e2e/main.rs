//! The end-to-end suite (Requirement 26), wired as the `e2e` test target of
//! `crates/app`.
//!
//! Task 2.10 creates every module this plan names as an empty stub, so later
//! test tasks edit only their own file and never share this one. Only the
//! harness smoke test lives here.

// The harness is complete before the scenarios that use it, and every module
// below is filled by a later task.
#![allow(dead_code)]
// `proptest` and the other dev-dependencies are declared for the tasks that
// fill the modules below.
#![allow(unused_crate_dependencies)]

mod support;

mod clipboard_rules;
mod diagnostics;
mod fields;
mod filter_rules;
mod navigation_rules;
mod opener;
mod operation_rules;
mod prop_cut_remainder;
mod prop_filters;
mod prop_names;
mod prop_queue;
mod prop_select_all;
mod prop_selection;
mod prop_store;
mod recovery;
mod scenario_copy_paste;
mod scenario_cut_paste;
mod scenario_delete;
mod scenario_external_create;
mod scenario_hidden_filter;
mod scenario_multi_select;
mod scenario_navigation;
mod scenario_no_permission;
mod scenario_recording;
mod scenario_rename_new_folder;
mod scenario_renamed_expanded;
mod scenario_render_raises;
mod selection_rules;
mod settings;
mod startup;
mod teardown;
mod tree;
mod views;

#[cfg(test)]
mod smoke {
    //! The harness smoke test: the driver runs, and nothing touches the engine
    //! on the driving thread.

    use std::time::Instant;

    use morph::message::Msg;
    use view_host::FrameMessage;

    use crate::support::driver::HeadlessDriver;

    #[test]
    fn the_headless_driver_runs_no_engine_call_on_the_driving_thread() {
        let mut driver = HeadlessDriver::fake().expect("a driver over the Fake_Provider");
        driver.send(Msg::Frame(FrameMessage::Tick(Instant::now())));

        assert_eq!(
            driver.vfs_calls_on_driving_thread(),
            Vec::<&'static str>::new(),
            "the update thread made engine calls"
        );
    }
}
