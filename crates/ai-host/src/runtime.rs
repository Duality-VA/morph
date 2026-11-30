//! The assistant runtime: a request queue and an event stream.
//!
//! The Shell holds a cloneable [`AssistantHandle`] whose `send` only queues, so
//! it is safe on the user-interface thread. All provider work runs on Tokio in
//! the runtime task; events travel back through [`AssistantEvents`] one at a
//! time, exactly like the plugin response pump.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use view_model::assistant::{ConnectionId, TurnId};

use crate::agent::{self, TurnEvent, TurnInput};
use crate::error::{AssistantError, Result};
use crate::provider::{
    ConnectionSecret, ModelDiscovery, ProviderClient, ProviderError, TurnCancellation,
};

/// One request from the Shell.
pub enum AssistantRequest {
    /// Start a Turn.
    StartTurn(Box<TurnInput>),
    /// Stop the identified Turn.
    Stop(TurnId),
    /// Test a connection.
    TestConnection {
        /// The connection being tested.
        id: ConnectionId,
        /// Its URL, model and key.
        connection: Box<ConnectionSecret>,
    },
    /// Stop accepting requests.
    Shutdown,
}

/// One event for the Shell.
#[derive(Debug)]
pub enum AssistantEvent {
    /// A Turn event.
    Turn {
        /// The Turn it belongs to.
        turn: TurnId,
        /// The event.
        event: TurnEvent,
    },
    /// A connection test finished.
    ConnectionTested {
        /// The connection that was tested.
        id: ConnectionId,
        /// The discovered models or the typed failure.
        result: std::result::Result<ModelDiscovery, ProviderError>,
    },
}

/// The Shell's handle to the runtime.
#[derive(Debug, Clone)]
pub struct AssistantHandle {
    requests: UnboundedSender<AssistantRequest>,
}

impl AssistantHandle {
    /// Queues a request. Never blocks.
    pub fn send(&self, request: AssistantRequest) -> Result<()> {
        self.requests
            .send(request)
            .map_err(|_| AssistantError::NotRunning)
    }
}

/// The event receiver the Shell pumps.
pub type AssistantEvents = UnboundedReceiver<AssistantEvent>;

/// Starts the runtime and returns its handle and event stream.
///
/// Must be called inside a Tokio runtime; the application starts it as a
/// command.
pub fn start(provider: Arc<dyn ProviderClient>) -> (AssistantHandle, AssistantEvents) {
    let (request_tx, mut request_rx) = unbounded_channel();
    let (event_tx, event_rx) = unbounded_channel();
    let cancellations: Arc<Mutex<HashMap<TurnId, TurnCancellation>>> =
        Arc::new(Mutex::new(HashMap::new()));

    tokio::spawn(async move {
        while let Some(request) = request_rx.recv().await {
            match request {
                AssistantRequest::StartTurn(input) => {
                    let cancellation = TurnCancellation::new();
                    lock(&cancellations).insert(input.turn, cancellation.clone());
                    let provider = Arc::clone(&provider);
                    let event_tx = event_tx.clone();
                    let cancellations = Arc::clone(&cancellations);
                    let turn = input.turn;
                    tokio::spawn(async move {
                        let (sender, mut receiver) = unbounded_channel();
                        let runner = tokio::spawn(agent::run(
                            *input,
                            provider,
                            cancellation,
                            sender.clone(),
                        ));
                        drop(sender);
                        while let Some(event) = receiver.recv().await {
                            let _ = event_tx.send(AssistantEvent::Turn { turn, event });
                        }
                        let _ = runner.await;
                        lock(&cancellations).remove(&turn);
                    });
                }
                AssistantRequest::Stop(turn) => {
                    if let Some(cancellation) = lock(&cancellations).get(&turn) {
                        cancellation.cancel();
                    }
                }
                AssistantRequest::TestConnection { id, connection } => {
                    let provider = Arc::clone(&provider);
                    let event_tx = event_tx.clone();
                    tokio::spawn(async move {
                        let result = provider.test_connection(&connection).await;
                        let _ = event_tx.send(AssistantEvent::ConnectionTested { id, result });
                    });
                }
                AssistantRequest::Shutdown => break,
            }
        }
    });

    (
        AssistantHandle {
            requests: request_tx,
        },
        event_rx,
    )
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
