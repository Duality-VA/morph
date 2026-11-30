//! Plugin installation bookkeeping: the pending install, its load result and
//! the success card.
//!
//! The Shell writes an approved package with `Vfs::write_file`, validates it
//! with the blocking `prepare_plugin`, adds it to the running Plugin_Runtime and
//! waits for the ordinary `PluginAdded` event before it answers the Turn
//! (Requirements 24.5, 24.7, 24.8, 26.4).
//!
//! Ownership is checked by Conversation id and install record, so a view failure
//! from a plugin this Conversation did not install never offers a repair
//! (Requirement 24.16).

use std::sync::Arc;

use ai_host::{PluginInstallPermit, ToolResult};
use engine_core::VfsPath;
use plugin_host::{Diagnostic, LocationEvent, RuntimeError, ViewInfo};
use tokio::sync::oneshot;
use view_host::frame::assistant::PanelMessage;
use view_model::assistant::{
    ConversationId, SuccessAction, SuccessActionKind, SuccessCard, TurnId,
};

use crate::command::Command;
use crate::state::AppState;

/// One install whose load result has not arrived yet.
#[derive(Debug)]
pub struct PendingInstall {
    /// The plugin id the install writes.
    pub plugin_id: String,
    /// The folder it writes into.
    pub folder: VfsPath,
    /// The Turn it belongs to.
    pub turn: TurnId,
    /// The Conversation that owns it.
    pub conversation: ConversationId,
    /// The reply the Turn waits on.
    pub reply: oneshot::Sender<ToolResult>,
    /// The Step the result belongs to.
    pub step: view_model::assistant::StepId,
}

/// The installs this conversation has made, for the ownership check.
pub fn owns(state: &AppState, conversation: ConversationId, plugin_id: &str) -> bool {
    state.frame.assistant.chat.conversation.id.eq(&conversation)
        && state
            .assistant
            .pending_install
            .as_ref()
            .is_some_and(|pending| pending.plugin_id == plugin_id)
}

/// The installs this Conversation has made, for the ownership check.
#[must_use]
pub fn installed_here(state: &AppState, plugin_id: &str) -> bool {
    state.assistant.installs.iter().any(|(conversation, id)| {
        *conversation == state.frame.assistant.chat.conversation.id && id == plugin_id
    })
}

/// Writes one approved install and prepares it on a blocking worker.
///
/// The files arrive from the approved proposal, so the Shell never invents a
/// path: the permit's allow-list is checked again while writing.
pub fn write(permit: Box<PluginInstallPermit>, files: Vec<(String, String)>) -> Command {
    Command::AssistantInstallPlugin { permit, files }
}

/// Turns one `prepare_plugin` outcome into the next step.
pub fn prepared(
    state: &mut AppState,
    plugin_id: String,
    prepared: Result<plugin_host::PreparedPlugin, Vec<String>>,
) -> Vec<Command> {
    let prepared = match prepared {
        Ok(prepared) => prepared,
        Err(diagnostics) => {
            return finish_with_diagnostics(state, &plugin_id, &diagnostics);
        }
    };
    let Some(plugin) = state.plugin.as_mut() else {
        return finish_with_diagnostics(
            state,
            &plugin_id,
            &["the Plugin_Runtime is not running".to_owned()],
        );
    };
    match plugin.add_plugin(prepared) {
        Ok(_seq) => Vec::new(),
        Err(error) => {
            let message = error.to_string();
            finish_with_diagnostics(state, &plugin_id, &[message])
        }
    }
}

/// Handles the `PluginAdded` event that answers a pending install.
pub fn on_added(
    state: &mut AppState,
    plugin: &str,
    result: &Result<Vec<ViewInfo>, RuntimeError>,
    diagnostics: &[Diagnostic],
) -> Vec<Command> {
    let Some(pending) = state.assistant.pending_install.as_ref() else {
        return Vec::new();
    };
    if pending.plugin_id != plugin {
        return Vec::new();
    }
    let Some(pending) = state.assistant.pending_install.take() else {
        return Vec::new();
    };
    match result {
        Ok(views) if !views.is_empty() => {
            state
                .assistant
                .installs
                .push((pending.conversation, plugin.to_owned()));
            state.frame.assistant.chat.repair_offer = None;
            let titles: Vec<String> = views.iter().map(|view| view.title.clone()).collect();
            let actions: Vec<SuccessAction> = views
                .iter()
                .map(|view| SuccessAction {
                    label: format!("Switch to {}", view.title),
                    kind: SuccessActionKind::SwitchView(view.address.as_str().to_owned()),
                })
                .collect();
            let card = SuccessCard {
                title: format!("Plugin {plugin} installed"),
                body: {
                    let mut body = vec![format!("Offered for this folder: {}", titles.join(", "))];
                    body.push(format!("Files are in {}", pending.folder.display()));
                    body
                },
                actions,
            };
            let _ = pending.reply.send(ToolResult {
                id: pending.step,
                content: format!(
                    "loaded with {} view(s): {}",
                    titles.len(),
                    titles.join(", ")
                ),
                is_error: false,
                content_bytes: 0,
                path: Some(pending.folder.display()),
            });
            panel(state, PanelMessage::TurnSuccess(card))
        }
        other => {
            let mut lines: Vec<String> = diagnostics
                .iter()
                .map(|diagnostic| diagnostic.message.clone())
                .collect();
            if let Err(error) = other {
                lines.push(error.to_string());
            }
            if lines.is_empty() {
                lines.push("the plugin registered no view".to_owned());
            }
            lines.push(format!("Files are in {}", pending.folder.display()));
            let _ = pending.reply.send(ToolResult {
                id: pending.step,
                content: lines.join("\n"),
                is_error: true,
                content_bytes: 0,
                path: Some(pending.folder.display()),
            });
            Vec::new()
        }
    }
}

/// Answers a pending install with a failure the model can repair.
pub fn finish_with_diagnostics(
    state: &mut AppState,
    plugin_id: &str,
    diagnostics: &[String],
) -> Vec<Command> {
    let Some(pending) = state.assistant.pending_install.take() else {
        return Vec::new();
    };
    let mut lines = diagnostics.to_vec();
    lines.push(format!("Files are in {}", pending.folder.display()));
    let _ = pending.reply.send(ToolResult {
        id: pending.step,
        content: lines.join("\n"),
        is_error: true,
        content_bytes: 0,
        path: Some(pending.folder.display()),
    });
    let _ = plugin_id;
    Vec::new()
}

/// The view addresses the switcher offers, for a success card's button.
pub fn address_of(state: &AppState, text: &str) -> Option<plugin_host::ViewAddress> {
    state
        .offered
        .iter()
        .find(|offered| offered.address.as_str() == text)
        .map(|offered| offered.address.clone())
}

fn panel(state: &mut AppState, message: PanelMessage) -> Vec<Command> {
    crate::assistant::update::panel_message(state, message)
}

/// Keeps the import used when an install needs the shared Vfs handle.
pub type SharedVfs = Arc<dyn engine_core::Vfs>;

/// Ignores one `LocationEvent` that is not an install answer.
pub fn ignore(_event: &LocationEvent) {}
