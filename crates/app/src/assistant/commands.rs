//! Asynchronous assistant work: connection tests, saves and Turns.
//!
//! The panel is pure. This module holds the small pieces the Command runner
//! needs: the secret draft that clears on drop, the safe error text of
//! Requirement 7.8, and the provider used when this build has no adapter.

use std::fmt;
use std::sync::Arc;

use ai_host::provider::{
    ConnectionSecret, FakeModel, FakeScriptItem, ModelDiscovery, ProviderClient, ProviderError,
    ProviderMessage, ProviderStream, ProviderTurn, SecretString, ToolEnvironment, ToolRequest,
    ToolResult, ToolSpec, TurnCancellation,
};
use async_trait::async_trait;
use view_model::assistant::{ApprovalDecision, Conversation, Mode, Provider};

/// The API key typed during Setup.
///
/// The value lives only in the Shell. Dropping the draft drops the wrapped
/// [`SecretString`], whose `Drop` clears its buffer.
pub struct SecretDraft(SecretString);

impl SecretDraft {
    /// Wraps a typed key.
    pub fn new(secret: impl Into<String>) -> Self {
        Self(SecretString::new(secret))
    }

    /// The secret value, for the one call that needs it.
    pub fn expose(&self) -> &str {
        self.0.expose_secret()
    }

    /// Whether nothing was typed.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The value as a [`SecretString`] for the provider contract.
    pub fn into_secret(self) -> SecretString {
        self.0
    }
}

impl fmt::Debug for SecretDraft {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[redacted]")
    }
}

/// The safe inline text for a failed connection test (Requirement 7.8).
pub fn error_text(error: &ProviderError, base_url: &str) -> String {
    match error {
        ProviderError::Authentication => "The API key was rejected".to_owned(),
        ProviderError::RefusedHost { provider } if provider.is_local() => {
            let host = host_of(base_url);
            format!(
                "Can't reach {host}. Is {} running?",
                provider.display_name()
            )
        }
        ProviderError::Unreachable { .. } => "Network unreachable".to_owned(),
        ProviderError::Timeout { .. } => "The request timed out".to_owned(),
        ProviderError::RateLimit { .. } => {
            "The provider returned an error: rate limited".to_owned()
        }
        ProviderError::ContextOverflow => {
            "The provider returned an error: context window too small".to_owned()
        }
        ProviderError::ToolsUnsupported => {
            "The provider returned an error: tool calls unsupported".to_owned()
        }
        ProviderError::IncompleteStream => {
            "The provider returned an error: incomplete response".to_owned()
        }
        ProviderError::Other { message } => format!("The provider returned an error: {message}"),
        ProviderError::RefusedHost { .. } => {
            let host = host_of(base_url);
            format!("Can't reach {host}")
        }
        _ => format!("The provider returned an error: {error}"),
    }
}

/// The `host:port` of a base URL, for the refused-connection text.
fn host_of(base_url: &str) -> String {
    let rest = base_url
        .strip_prefix("http://")
        .or_else(|| base_url.strip_prefix("https://"))
        .unwrap_or(base_url);
    rest.split('/').next().unwrap_or(rest).to_owned()
}

/// The messages a Turn sends to the model.
pub fn provider_messages(conversation: &Conversation) -> Vec<ProviderMessage> {
    conversation
        .messages
        .iter()
        .filter(|message| message.status != view_model::assistant::MessageStatus::Streaming)
        .map(|message| ProviderMessage {
            role: message.role,
            text: message.text.clone(),
        })
        .collect()
}

/// The mode's tool set. Tasks 14 and 18 fill it; until then no tool is offered.
pub fn tools_for(_mode: Mode) -> Vec<ToolSpec> {
    Vec::new()
}

/// A tool environment that refuses every call, used until task 14 lands.
#[derive(Debug, Default)]
pub struct NoTools;

#[async_trait]
impl ToolEnvironment for NoTools {
    async fn execute(&self, request: ToolRequest) -> ToolResult {
        ToolResult {
            id: request.id,
            content: "Tool use is not available in this build".to_owned(),
            is_error: true,
            content_bytes: 0,
            path: None,
        }
    }

    async fn decide(&self, _request: ai_host::ApprovalRequest) -> ApprovalDecision {
        ApprovalDecision::Deny
    }
}

/// A provider that fails every call with a clear message.
///
/// The real Rig adapter is task 9.5. Until it is present the Shell starts the
/// runtime with this client, so Setup reports the missing adapter instead of
/// pretending a connection works.
#[derive(Debug, Clone)]
pub struct UnavailableClient {
    message: String,
    scripted: FakeModel,
}

impl UnavailableClient {
    /// A client that reports `message` for every connection test.
    pub fn new(message: impl Into<String>) -> Self {
        let message = message.into();
        let failure = ProviderError::Other {
            message: message.clone(),
        };
        Self {
            message,
            scripted: FakeModel::new(
                vec![FakeScriptItem::Failure(failure)],
                ModelDiscovery {
                    models: Vec::new(),
                    listing_supported: false,
                    suggested_default: None,
                },
            ),
        }
    }
}

#[async_trait]
impl ProviderClient for UnavailableClient {
    async fn test_connection(
        &self,
        _connection: &ConnectionSecret,
    ) -> Result<ModelDiscovery, ProviderError> {
        Err(ProviderError::Other {
            message: self.message.clone(),
        })
    }

    fn run_turn(
        &self,
        request: ProviderTurn,
        tools: Vec<ToolSpec>,
        environment: Arc<dyn ToolEnvironment>,
        cancellation: TurnCancellation,
    ) -> Box<dyn ProviderStream> {
        self.scripted
            .run_turn(request, tools, environment, cancellation)
    }
}

/// The provider this build starts with when the Shell supplies none.
pub fn unavailable_provider() -> Arc<dyn ProviderClient> {
    Arc::new(UnavailableClient::new(
        "No provider adapter is available in this build",
    ))
}

/// Builds the connection description of the current Setup screen.
pub fn connection_from_setup(
    setup: &view_host::frame::assistant::SetupState,
    id: view_model::assistant::ConnectionId,
) -> Option<view_model::assistant::Connection> {
    let provider = setup.provider?;
    let model_id = setup.model_to_save()?;
    Some(view_model::assistant::Connection {
        id,
        label: setup.label.trim().to_owned(),
        provider,
        base_url: setup.base_url.trim().to_owned(),
        model_id,
    })
}

/// The provider a setup row names.
pub fn provider_of(id: &str) -> Option<Provider> {
    Provider::from_id(id)
}
