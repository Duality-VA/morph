//! The provider adapters, and the small policy seam in front of tool dispatch.
//!
//! `rig` is the only module allowed to name a Rig crate. Everything this
//! module exports is a Morph type, so no Rig name reaches the crate's public
//! API. The [`DispatchPolicy`] seam is crate-private: task 14.14 replaces the
//! current refuse-everything policy with the Permission_Gate, without changing
//! the adapter.

mod rig;

use serde_json::Value;

pub use rig::ProviderAdapter;

/// What a Turn's dispatch policy decided about one tool call.
pub(crate) enum DispatchDecision {
    /// The already-decoded call may run. The Permission_Gate has already asked
    /// in the Turn's gated [`crate::provider::ToolEnvironment`], so this seam
    /// only carries the adapter's own final check.
    Proceed,
    /// The call must not run.
    #[allow(dead_code)]
    Refuse(String),
}

/// The pre-dispatch policy the adapter asks before a tool handler runs.
///
/// Arguments are the typed call's canonical JSON, decoded by the adapter with
/// the same structs the Shell uses. Policy itself lives in the gated tool
/// environment every provider runs through (task 14.14), so the adapter's own
/// policy only confirms that the arguments decoded.
pub(crate) trait DispatchPolicy: Send + Sync {
    /// Decides one decoded call.
    fn decide(&self, tool: &str, arguments: &Value) -> DispatchDecision;
}

/// The policy the adapter uses: the gated environment already decided policy.
pub(crate) struct AllowDecoded;

impl DispatchPolicy for AllowDecoded {
    fn decide(&self, _tool: &str, _arguments: &Value) -> DispatchDecision {
        DispatchDecision::Proceed
    }
}

/// Rig's secret detector, adapted to Morph's replacement literal.
///
/// Defined in the adapter module because only that module may name Rig. The
/// returned closure is what [`crate::redact::Redactor`] installs as its
/// baseline, so `redact.rs` itself stays Rig-free.
pub(crate) fn baseline_redactor() -> std::sync::Arc<dyn Fn(&str) -> String + Send + Sync> {
    rig::baseline_redactor()
}
