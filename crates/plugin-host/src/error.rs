//! The runtime's typed error.
//!
//! Why this file exists: the shell must tell engine failures, bad manifests, plugin bugs and budget breaches apart without parsing messages.
//!
//! The variants are exactly the six of `plugin.md` §15. Engine failures stay
//! wrapped in [`RuntimeError::Data`] so a `PermissionDenied` is never mistaken
//! for a plugin fault.

use std::path::{Path, PathBuf};

use engine_core::EngineError;

use crate::budget::{BudgetKind, Phase};
use crate::manifest::PluginId;

/// Everything that can go wrong in the plugin runtime.
#[derive(Clone, Debug, thiserror::Error)]
pub enum RuntimeError {
    /// A manifest could not be parsed or validated.
    #[error("invalid plugin manifest {}: {reason}", path.display())]
    Manifest {
        /// Path of the offending `plugin.toml`.
        path: PathBuf,
        /// What was wrong.
        reason: String,
    },
    /// Loading a plugin failed.
    #[error("plugin {plugin} failed to load: {message}")]
    Load {
        /// The plugin being loaded.
        plugin: PluginId,
        /// What went wrong.
        message: String,
    },
    /// A call into the host API failed.
    #[error("plugin {plugin}: {function} failed: {message}")]
    Api {
        /// The plugin that made the call.
        plugin: PluginId,
        /// The API function, for example `fs.read`.
        function: String,
        /// What went wrong.
        message: String,
    },
    /// A call exceeded one of its execution budgets.
    #[error("plugin {plugin} exceeded its {kind} budget in {phase}")]
    Budget {
        /// The plugin.
        plugin: PluginId,
        /// The phase in flight.
        phase: Phase,
        /// The limit that was exceeded.
        kind: BudgetKind,
    },
    /// The plugin or host broke the protocol.
    #[error("plugin {plugin}: {message}")]
    Protocol {
        /// The plugin.
        plugin: PluginId,
        /// What was wrong.
        message: String,
    },
    /// The engine failed underneath a host call.
    #[error(transparent)]
    Data(#[from] EngineError),
}

impl RuntimeError {
    /// Builds a manifest error for `path`.
    pub(crate) fn manifest(path: &Path, reason: impl Into<String>) -> Self {
        Self::Manifest {
            path: path.to_path_buf(),
            reason: reason.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_error_names_the_path_and_reason() {
        let error = RuntimeError::manifest(
            Path::new("plugins/notes/plugin.toml"),
            "missing required field `id`",
        );
        let message = error.to_string();
        assert!(message.contains("plugins/notes/plugin.toml"), "{message}");
        assert!(message.contains("missing required field `id`"), "{message}");
    }

    #[test]
    fn protocol_error_names_the_plugin() {
        let error = RuntimeError::Protocol {
            plugin: PluginId::from_validated("notes".to_owned()),
            message: "worker is not running".to_owned(),
        };
        assert_eq!(error.to_string(), "plugin notes: worker is not running");
    }

    #[test]
    fn budget_error_names_the_phase_and_kind() {
        let error = RuntimeError::Budget {
            plugin: PluginId::from_validated("notes".to_owned()),
            phase: Phase::Load,
            kind: BudgetKind::WallClock,
        };
        assert_eq!(
            error.to_string(),
            "plugin notes exceeded its wall clock budget in load"
        );
    }
}
