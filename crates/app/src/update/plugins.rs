//! Plugin startup: the `StartPlugins` reply and the Response_Pump
//! (Requirements 10.2, 10.8, 10.10).

use plugin_host::{Responses, Runtime};

use crate::command::Command;
use crate::state::{AppState, PluginPhase};
use crate::update::navigation;

/// Moves the Plugin_Runtime into `AppState` and starts the Response_Pump.
///
/// The Runtime reaches the state only through this message, which is why the
/// UI thread never calls `Runtime::start` (Requirements 10.2, 10.10).
pub fn started(state: &mut AppState, runtime: Runtime, responses: Responses) -> Vec<Command> {
    state.plugin = Some(runtime);
    state.plugin_phase = PluginPhase::Ready;

    let mut commands = vec![Command::PumpResponses(responses)];
    // The Runtime's arrival can bring diagnostics with it (Requirement 12.5).
    commands.extend(crate::update::diagnostics::refresh(state));
    commands.extend(navigation::maybe_start(state));
    commands
}
