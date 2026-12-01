//! Every documented host function is registered by the host, and the reverse.
//!
//! Required by Requirements 8.5 and the plan's task 1.44. The documented names
//! come from the API_Reference's `ns.name(` headings; the registered names from
//! `plugin_host::HOST_API_NAMES`. `ai-host` gains no plugin-host dependency
//! because this test lives in the Shell's crate.

use std::collections::BTreeSet;

#[test]
fn every_documented_host_function_is_registered() {
    let registered: BTreeSet<&str> = plugin_host::HOST_API_NAMES.iter().copied().collect();
    let documented = ai_host::reference::functions();
    assert!(!documented.is_empty(), "no host names were documented");

    for name in &documented {
        assert!(
            registered.contains(name.as_str()),
            "`{name}` is documented in the API_Reference but not registered by the host"
        );
    }
}

#[test]
fn every_registered_host_function_is_documented() {
    let documented = ai_host::reference::functions();
    for name in plugin_host::HOST_API_NAMES {
        assert!(
            documented.contains(*name),
            "`{name}` is registered but missing from the API_Reference"
        );
    }
}
