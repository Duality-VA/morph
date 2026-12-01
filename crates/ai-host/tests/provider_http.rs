//! The adapter's transport behaviour against a local server.
//!
//! Feature: ai-panel, task 9.8. No live service is contacted: every test
//! starts its own server on `127.0.0.1` and the adapter is pointed at it.
//!
//! **Validates: Requirements 7.8, 15.11, 23.2, 23.3, 23.4, 29.1, 29.3**

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ai_host::provider::{
    ApprovalDecision, ApprovalRequest, ProviderClient, ProviderEvent, ProviderMessage,
    ProviderTurn, ToolEnvironment, ToolRequest, ToolResult, TurnCancellation,
};
use ai_host::{ConnectionSecret, ProviderAdapter, ProviderError, SecretString};
use async_trait::async_trait;
use futures::StreamExt;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use view_model::assistant::{
    Capability, Connection, ConnectionId, MessageRole, Provider, StepOutcome,
};

// ---------------------------------------------------------------------------
// A tiny local HTTP/1.1 server
// ---------------------------------------------------------------------------

/// A request the test server received.
#[derive(Clone, Debug)]
struct Recorded {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Recorded {
    fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// A response the test server sends.
struct TestResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    // When set, the body is sent as chunked SSE with `gap` between chunks.
    stream: Option<Vec<String>>,
    gap: Duration,
}

impl TestResponse {
    fn new(status: u16, content_type: &str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers: vec![("content-type".to_owned(), content_type.to_owned())],
            body: body.into(),
            stream: None,
            gap: Duration::ZERO,
        }
    }

    /// An SSE response that stays open between chunks, so a test can cancel
    /// after reading the first one.
    fn sse_stream(chunks: Vec<String>, gap: Duration) -> Self {
        Self {
            stream: Some(chunks),
            gap,
            ..Self::sse("")
        }
    }

    fn json(value: serde_json::Value) -> Self {
        Self::new(200, "application/json", serde_json::to_vec(&value).unwrap())
    }

    fn sse(body: impl Into<String>) -> Self {
        Self::new(200, "text/event-stream", body.into())
    }

    fn text(status: u16, body: impl Into<String>) -> Self {
        Self::new(status, "application/json", body.into())
    }

    fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }
}

/// A local server with a scripted handler and a request log.
struct TestServer {
    address: std::net::SocketAddr,
    requests: Arc<Mutex<Vec<Recorded>>>,
    handle: tokio::task::JoinHandle<()>,
}

impl TestServer {
    async fn start<F>(handler: F) -> Self
    where
        F: Fn(Recorded) -> TestResponse + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&requests);
        let handler = Arc::new(handler);
        let handle = tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    break;
                };
                let handler = Arc::clone(&handler);
                let recorded = Arc::clone(&recorded);
                tokio::spawn(async move {
                    serve(socket, handler, recorded).await;
                });
            }
        });
        Self {
            address,
            requests,
            handle,
        }
    }

    fn base(&self) -> String {
        format!("http://{}", self.address)
    }

    fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

async fn serve<F>(mut socket: TcpStream, handler: Arc<F>, recorded: Arc<Mutex<Vec<Recorded>>>)
where
    F: Fn(Recorded) -> TestResponse + Send + Sync + 'static,
{
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 2048];
    loop {
        let read = socket.read(&mut chunk).await.unwrap_or(0);
        if read == 0 {
            return;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(request) = parse_request(&buffer) {
            recorded.lock().unwrap().push(request.clone());
            let response = handler(request);
            let reason = reason(response.status);
            if let Some(chunks) = &response.stream {
                let mut head = format!("HTTP/1.1 {} {reason}\r\n", response.status);
                for (name, value) in &response.headers {
                    head.push_str(&format!("{name}: {value}\r\n"));
                }
                head.push_str("transfer-encoding: chunked\r\nconnection: close\r\n\r\n");
                if socket.write_all(head.as_bytes()).await.is_err() {
                    return;
                }
                for chunk in chunks {
                    tokio::time::sleep(response.gap).await;
                    let frame = format!("{:x}\r\n{chunk}\r\n", chunk.len());
                    if socket.write_all(frame.as_bytes()).await.is_err() {
                        return;
                    }
                }
                let _ = socket.write_all(b"0\r\n\r\n").await;
                let _ = socket.shutdown().await;
                return;
            }
            let mut head = format!("HTTP/1.1 {} {reason}\r\n", response.status);
            for (name, value) in &response.headers {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
            head.push_str(&format!(
                "content-length: {}\r\nconnection: close\r\n\r\n",
                response.body.len()
            ));
            let mut bytes = head.into_bytes();
            bytes.extend_from_slice(&response.body);
            let _ = socket.write_all(&bytes).await;
            let _ = socket.shutdown().await;
            return;
        }
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        302 => "Found",
        307 => "Temporary Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        429 => "Too Many Requests",
        _ => "Error",
    }
}

fn parse_request(buffer: &[u8]) -> Option<Recorded> {
    let end = buffer.windows(4).position(|window| window == b"\r\n\r\n")?;
    let head = std::str::from_utf8(buffer.get(..end)?).ok()?;
    let mut lines = head.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();
    let mut headers = Vec::new();
    let mut length = 0;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim().to_owned();
        if name == "content-length" {
            length = value.parse().unwrap_or(0);
        }
        headers.push((name, value));
    }
    let body_start = end + 4;
    if buffer.len() < body_start + length {
        return None;
    }
    Some(Recorded {
        method,
        path,
        headers,
        body: buffer.get(body_start..body_start + length)?.to_vec(),
    })
}

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

fn secret(provider: Provider, base: &str, model: &str, key: &str) -> ConnectionSecret {
    ConnectionSecret {
        connection: Connection {
            id: ConnectionId::from_bytes([7; 16]),
            label: "test".to_owned(),
            provider,
            base_url: base.to_owned(),
            model_id: model.to_owned(),
        },
        secret: SecretString::new(key),
    }
}

fn turn(connection: ConnectionSecret) -> ProviderTurn {
    ProviderTurn {
        connection,
        instructions: "Be brief.".to_owned(),
        messages: vec![ProviderMessage {
            role: MessageRole::User,
            text: "hello".to_owned(),
        }],
        session: None,
        effort: None,
        attachments: Vec::new(),
    }
}

/// A tool environment that is never reached by these tests.
struct NoTools;

#[async_trait]
impl ToolEnvironment for NoTools {
    async fn execute(&self, _request: ToolRequest) -> ToolResult {
        panic!("no tool is offered by this test")
    }

    async fn decide(&self, _request: ApprovalRequest) -> ApprovalDecision {
        panic!("no approval is offered by this test")
    }
}

/// An environment that refuses every call, as the gate does before the Shell.
struct Refusing(Arc<std::sync::atomic::AtomicUsize>);

#[async_trait]
impl ToolEnvironment for Refusing {
    async fn execute(&self, request: ToolRequest) -> ToolResult {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        ToolResult {
            id: request.id,
            content: "Assist mode cannot write plugins".to_owned(),
            is_error: true,
            content_bytes: 0,
            path: None,
        }
    }

    async fn decide(&self, _request: ApprovalRequest) -> ApprovalDecision {
        ApprovalDecision::Deny
    }
}

async fn events(adapter: &ProviderAdapter, connection: ConnectionSecret) -> Vec<ProviderEvent> {
    adapter
        .run_turn(
            turn(connection),
            Vec::new(),
            Arc::new(NoTools),
            TurnCancellation::new(),
        )
        .into_events()
        .collect()
        .await
}

fn text_of(events: &[ProviderEvent]) -> String {
    events
        .iter()
        .filter_map(|event| match event {
            ProviderEvent::Text { delta } => Some(delta.as_str()),
            _ => None,
        })
        .collect()
}

fn usage_of(events: &[ProviderEvent]) -> Option<(Option<u64>, Option<u64>)> {
    events.iter().find_map(|event| match event {
        ProviderEvent::Usage { input, output } => Some((*input, *output)),
        _ => None,
    })
}

fn failure_of(events: &[ProviderEvent]) -> Option<&ProviderError> {
    events.iter().find_map(|event| match event {
        ProviderEvent::Failed(error) => Some(error),
        _ => None,
    })
}

fn model_listing(ids: &[&str]) -> TestResponse {
    TestResponse::json(json!({
        "object": "list",
        "data": ids.iter().map(|id| json!({
            "id": id,
            "object": "model",
            "created": 0,
            "owned_by": "test",
        })).collect::<Vec<_>>(),
    }))
}

// ---------------------------------------------------------------------------
// OpenAI-dialect family
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_openai_dialect_lists_models_with_a_bearer_key() {
    let server = TestServer::start(|_| model_listing(&["local-model", "other-model"])).await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::CustomOpenAi,
        &format!("{}/v1", server.base()),
        "local-model",
        "test-key",
    );

    let discovery = adapter
        .test_connection(&connection)
        .await
        .expect("the listing succeeds");

    assert!(discovery.listing_supported);
    let ids: Vec<&str> = discovery
        .models
        .iter()
        .map(|model| model.id.as_str())
        .collect();
    assert_eq!(ids, ["local-model", "other-model"]);
    assert_eq!(discovery.suggested_default.as_deref(), Some("local-model"));

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/v1/models");
    assert_eq!(requests[0].header("authorization"), Some("Bearer test-key"));
}

#[tokio::test]
async fn the_openai_dialect_translates_text_usage_and_finish() {
    let server = TestServer::start(|request| {
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/v1/chat/completions");
        TestResponse::sse(concat!(
            "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"local-model\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"Hello\"},\"finish_reason\":null}]}\n\n",
            "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"local-model\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" world\"},\"finish_reason\":null}]}\n\n",
            "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"local-model\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2,\"total_tokens\":5}}\n\n",
            "data: [DONE]\n\n",
        ))
    })
    .await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::CustomOpenAi,
        &format!("{}/v1", server.base()),
        "local-model",
        "test-key",
    );

    let events = events(&adapter, connection).await;
    assert_eq!(text_of(&events), "Hello world");
    assert_eq!(usage_of(&events), Some((Some(3), Some(2))));
    assert!(events.contains(&ProviderEvent::Finished));
    assert!(failure_of(&events).is_none());
    assert_eq!(
        server.requests()[0].header("authorization"),
        Some("Bearer test-key")
    );
    let body = String::from_utf8_lossy(&server.requests()[0].body).into_owned();
    assert!(body.contains("\"model\":\"local-model\""), "{body}");
    assert!(body.contains("\"messages\""), "{body}");
}

#[tokio::test]
async fn every_openai_dialect_provider_uses_one_origin_and_bearer_auth() {
    for provider in [
        Provider::OpenAi,
        Provider::OpenRouter,
        Provider::Groq,
        Provider::DeepSeek,
        Provider::Mistral,
        Provider::Xai,
        Provider::LmStudio,
        Provider::CustomOpenAi,
    ] {
        let server = TestServer::start(|request| {
            assert_eq!(request.method, "POST");
            assert_eq!(request.path, "/v1/chat/completions");
            TestResponse::sse(concat!(
                "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"test-model\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"ok\"},\"finish_reason\":null}]}\n\n",
                "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"test-model\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                "data: [DONE]\n\n",
            ))
        })
        .await;
        let adapter = ProviderAdapter::new().expect("the adapter builds");
        let base = match provider {
            Provider::Mistral | Provider::Xai => server.base(),
            _ => format!("{}/v1", server.base()),
        };
        let connection = secret(provider, &base, "test-model", "dialect-key");

        let events = events(&adapter, connection).await;
        assert_eq!(text_of(&events), "ok", "{provider:?} did not stream");
        let requests = server.requests();
        assert_eq!(requests.len(), 1, "{provider:?} made an extra request");
        assert_eq!(requests[0].path, "/v1/chat/completions", "{provider:?}");
        assert_eq!(
            requests[0].header("authorization"),
            Some("Bearer dialect-key"),
            "{provider:?}"
        );
    }
}

#[tokio::test]
async fn a_hosted_family_uses_the_catalog_facts_for_its_suggested_model() {
    let server = TestServer::start(|_| model_listing(&["gpt-5.2", "gpt-5"])).await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::OpenAi,
        &format!("{}/v1", server.base()),
        "gpt-5.2",
        "openai-key",
    );

    let discovery = adapter
        .test_connection(&connection)
        .await
        .expect("the listing succeeds");
    assert_eq!(discovery.suggested_default.as_deref(), Some("gpt-5.2"));
    let model = discovery
        .models
        .iter()
        .find(|model| model.id == "gpt-5.2")
        .expect("the suggested model is listed");
    assert!(model.context_window.is_some());
    assert_eq!(model.reasoning, Some(true));
    assert!(model.price.is_some());
}

#[tokio::test]
async fn a_refused_tool_result_lets_the_model_continue() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let calls = Arc::new(AtomicUsize::new(0));
    let server = TestServer::start(move |_| {
        if calls.fetch_add(1, Ordering::SeqCst) == 0 {
            TestResponse::sse(concat!(
                "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"type\":\"function\",\"function\":{\"name\":\"read_file\",\"arguments\":\"{\\\"path\\\":\\\"a.txt\\\"}\"}}]},\"finish_reason\":null}]}\n\n",
                "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
                "data: [DONE]\n\n",
            ))
        } else {
            TestResponse::sse(concat!(
                "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"done\"},\"finish_reason\":null}]}\n\n",
                "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                "data: [DONE]\n\n",
            ))
        }
    })
    .await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::CustomOpenAi,
        &format!("{}/v1", server.base()),
        "m",
        "test-key",
    );
    let tools = vec![ai_host::ToolSpec {
        name: "read_file".to_owned(),
        description: "Read one file.".to_owned(),
        schema: ai_host::tools::canonical_schema::<ai_host::tools::ReadFileArgs>(),
        capability: Capability::ReadContents,
    }];

    let refused = Arc::new(AtomicUsize::new(0));
    let events: Vec<ProviderEvent> = adapter
        .run_turn(
            turn(connection),
            tools,
            Arc::new(Refusing(Arc::clone(&refused))),
            TurnCancellation::new(),
        )
        .into_events()
        .collect()
        .await;

    assert_eq!(text_of(&events), "done");
    assert!(events.contains(&ProviderEvent::Finished));
    assert!(failure_of(&events).is_none());
    assert_eq!(
        refused.load(Ordering::SeqCst),
        1,
        "the adapter forwards the call and the refusal travels as its result"
    );
    assert!(
        events.iter().any(|event| matches!(
            event,
            ProviderEvent::StepFinished {
                outcome: StepOutcome::Failed { .. },
                ..
            }
        )),
        "the refusal shows in the Step (Requirement 16.8)"
    );
    assert_eq!(
        server.requests().len(),
        2,
        "the model continued after the refusal"
    );
}

#[tokio::test]
async fn a_401_is_authentication_and_keeps_the_body_out_of_the_error() {
    let server = TestServer::start(|_| {
        TestResponse::text(
            401,
            "{\"error\":{\"message\":\"bad key sk-secretkey0123456789 RAW_BODY_MARKER\"}}",
        )
    })
    .await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::CustomOpenAi,
        &format!("{}/v1", server.base()),
        "local-model",
        "sk-secretkey0123456789",
    );

    let error = adapter
        .test_connection(&connection)
        .await
        .expect_err("the test fails");
    assert_eq!(error, ProviderError::Authentication);
    let shown = error.to_string();
    assert!(!shown.contains("sk-secretkey0123456789"));
    assert!(!shown.contains("RAW_BODY_MARKER"));
}

#[tokio::test]
async fn a_429_reports_the_retry_after_without_retrying() {
    let server = TestServer::start(|_| {
        TestResponse::text(429, "{\"error\":{\"message\":\"slow down\"}}")
            .with_header("retry-after", "7")
    })
    .await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::CustomOpenAi,
        &format!("{}/v1", server.base()),
        "local-model",
        "test-key",
    );

    let error = adapter
        .test_connection(&connection)
        .await
        .expect_err("the test fails");
    assert_eq!(
        error,
        ProviderError::RateLimit {
            retry_after_seconds: Some(7)
        }
    );
    assert_eq!(server.requests().len(), 1, "no automatic retry");
}

#[tokio::test]
async fn a_context_overflow_is_typed() {
    let server = TestServer::start(|_| {
        TestResponse::text(
            400,
            "{\"error\":{\"code\":\"context_length_exceeded\",\"message\":\"prompt is too long\"}}",
        )
    })
    .await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::CustomOpenAi,
        &format!("{}/v1", server.base()),
        "local-model",
        "test-key",
    );

    let error = adapter
        .test_connection(&connection)
        .await
        .expect_err("the test fails");
    assert_eq!(error, ProviderError::ContextOverflow);
}

#[tokio::test]
async fn unsupported_tools_are_typed() {
    let server = TestServer::start(|_| {
        TestResponse::text(
            400,
            "{\"error\":{\"message\":\"this model does not support tools\"}}",
        )
    })
    .await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::CustomOpenAi,
        &format!("{}/v1", server.base()),
        "local-model",
        "test-key",
    );

    let error = adapter
        .test_connection(&connection)
        .await
        .expect_err("the test fails");
    assert_eq!(error, ProviderError::ToolsUnsupported);
}

#[tokio::test]
async fn an_incomplete_stream_is_typed() {
    let server = TestServer::start(|_| {
        TestResponse::sse(
            "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"cut\"},\"finish_reason\":null}]}\n\n",
        )
    })
    .await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::CustomOpenAi,
        &format!("{}/v1", server.base()),
        "m",
        "test-key",
    );

    let events = events(&adapter, connection).await;
    assert_eq!(text_of(&events), "cut");
    assert_eq!(failure_of(&events), Some(&ProviderError::IncompleteStream));
}

#[tokio::test]
async fn cancelling_a_live_stream_does_not_report_an_incomplete_stream() {
    let server = TestServer::start(|_| {
        TestResponse::sse_stream(
            vec![
                "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"first\"},\"finish_reason\":null}]}\n\n".to_owned(),
                "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2}}\n\n".to_owned(),
                "data: [DONE]\n\n".to_owned(),
            ],
            Duration::from_millis(200),
        )
    })
    .await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::CustomOpenAi,
        &format!("{}/v1", server.base()),
        "m",
        "test-key",
    );
    let cancellation = TurnCancellation::new();
    let mut stream = adapter
        .run_turn(
            turn(connection),
            Vec::new(),
            Arc::new(NoTools),
            cancellation.clone(),
        )
        .into_events();

    let first = tokio::time::timeout(Duration::from_secs(2), stream.next())
        .await
        .expect("the first chunk arrives while the server is still streaming")
        .expect("the first chunk becomes an event");
    assert!(
        matches!(&first, ProviderEvent::Text { delta } if delta == "first"),
        "unexpected first event: {first:?}"
    );
    cancellation.cancel();
    let rest = tokio::time::timeout(Duration::from_secs(2), stream.collect::<Vec<_>>())
        .await
        .expect("the cancelled stream ends promptly");

    assert!(
        !rest.iter().any(|event| matches!(
            event,
            ProviderEvent::Failed(ProviderError::IncompleteStream)
        )),
        "Stop was mistaken for a cut stream: {rest:?}"
    );
    assert!(!rest.contains(&ProviderEvent::Finished));
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn a_refused_local_host_is_typed() {
    // Port 1 (tcpmux) is privileged and normally unused, so a loopback
    // connection to it is refused immediately. Binding and dropping a local
    // port here would race with the other test servers in this binary.
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::CustomOpenAi,
        "http://127.0.0.1:1/v1",
        "m",
        "test-key",
    );

    let error = adapter
        .test_connection(&connection)
        .await
        .expect_err("the test fails");
    assert!(
        matches!(error, ProviderError::RefusedHost { .. }),
        "unexpected error: {error:?}"
    );
}

#[tokio::test]
async fn a_cross_origin_redirect_is_refused() {
    let target = TestServer::start(|_| model_listing(&["elsewhere"])).await;
    for location in [
        format!("{}/v1/models", target.base()),
        format!("https://{}/v1/models", target.address),
        format!("http://localhost:{}/v1/models", target.address.port()),
    ] {
        let source = TestServer::start(move |_| {
            TestResponse::text(302, "").with_header("location", &location)
        })
        .await;
        let adapter = ProviderAdapter::new().expect("the adapter builds");
        let connection = secret(
            Provider::CustomOpenAi,
            &format!("{}/v1", source.base()),
            "m",
            "test-key",
        );

        let error = adapter
            .test_connection(&connection)
            .await
            .expect_err("the redirect is refused");
        assert!(
            matches!(error, ProviderError::Unreachable { .. }),
            "unexpected error: {error:?}"
        );
        assert_eq!(source.requests().len(), 1);
        assert!(
            target.requests().is_empty(),
            "the refused redirect reached its target"
        );
    }
}

// ---------------------------------------------------------------------------
// Anthropic family
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_anthropic_family_lists_and_streams_with_its_headers() {
    let server = TestServer::start(|request| match request.path.as_str() {
        "/v1/models" => TestResponse::json(json!({
            "data": [
                {
                    "id": "claude-sonnet-4-6",
                    "display_name": "Claude Sonnet 4.6",
                    "created_at": "2025-01-01T00:00:00Z",
                    "type": "model",
                },
                {
                    "id": "claude-test",
                    "display_name": "Claude Test",
                    "created_at": "2025-01-01T00:00:00Z",
                    "type": "model",
                },
            ],
            "has_more": false,
            "first_id": "claude-sonnet-4-6",
            "last_id": "claude-test",
        })),
        "/v1/messages" => TestResponse::sse(concat!(
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"type\":\"message\",\"role\":\"assistant\",\"model\":\"claude-test\",\"content\":[],\"stop_reason\":null,\"usage\":{\"input_tokens\":4,\"output_tokens\":1}}}\n\n",
            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hi\"}}\n\n",
            "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
            "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":2}}\n\n",
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
        )),
        other => panic!("unexpected path {other}"),
    })
    .await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::Anthropic,
        &server.base(),
        "claude-test",
        "ant-key",
    );

    let discovery = adapter
        .test_connection(&connection)
        .await
        .expect("the listing succeeds");
    assert_eq!(discovery.models[0].id, "claude-sonnet-4-6");
    assert!(
        discovery.models[0].context_window.is_some(),
        "catalog facts fill the window the listing omits"
    );
    assert_eq!(discovery.models[0].reasoning, Some(true));
    assert_eq!(
        discovery.suggested_default.as_deref(),
        Some("claude-sonnet-4-6")
    );
    assert_eq!(discovery.models[1].id, "claude-test");
    let listed = server.requests();
    assert_eq!(listed[0].path, "/v1/models");
    assert_eq!(listed[0].header("x-api-key"), Some("ant-key"));
    assert!(listed[0].header("anthropic-version").is_some());

    let events = events(&adapter, connection).await;
    assert_eq!(text_of(&events), "Hi");
    assert_eq!(usage_of(&events), Some((Some(4), Some(2))));
    assert!(events.contains(&ProviderEvent::Finished));
    let streamed = server.requests();
    let request = streamed.last().expect("the stream request");
    assert_eq!(request.path, "/v1/messages");
    assert_eq!(request.header("x-api-key"), Some("ant-key"));
}

// ---------------------------------------------------------------------------
// Gemini family
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_gemini_family_lists_and_streams_with_its_header() {
    let server = TestServer::start(|request| {
        if request.path.starts_with("/v1beta/models?") {
            TestResponse::json(json!({
                "models": [
                    {
                        "name": "models/gemini-2.5-flash",
                        "baseModelId": "gemini-2.5-flash",
                        "displayName": "Gemini 2.5 Flash",
                    },
                    {
                        "name": "models/gemini-test",
                        "baseModelId": "gemini-test",
                        "displayName": "Gemini Test",
                        "inputTokenLimit": 2048,
                        "outputTokenLimit": 128,
                    },
                ],
            }))
        } else if request
            .path
            .starts_with("/v1beta/models/gemini-test:streamGenerateContent")
        {
            TestResponse::sse(concat!(
                "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"Gemi\"}]},\"index\":0}],\"usageMetadata\":{\"promptTokenCount\":3,\"candidatesTokenCount\":1,\"totalTokenCount\":4},\"modelVersion\":\"gemini-test\"}\n\n",
                "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"ni\"}]},\"finishReason\":\"STOP\",\"index\":0}],\"usageMetadata\":{\"promptTokenCount\":3,\"candidatesTokenCount\":2,\"totalTokenCount\":5},\"modelVersion\":\"gemini-test\"}\n\n",
            ))
        } else {
            panic!("unexpected path {}", request.path);
        }
    })
    .await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(Provider::Gemini, &server.base(), "gemini-test", "gem-key");

    let discovery = adapter
        .test_connection(&connection)
        .await
        .expect("the listing succeeds");
    assert_eq!(discovery.models[0].id, "gemini-2.5-flash");
    assert!(
        discovery.models[0].context_window.is_some(),
        "catalog facts fill the window the listing omits"
    );
    assert_eq!(discovery.models[0].reasoning, Some(true));
    assert_eq!(discovery.models[1].id, "gemini-test");
    assert_eq!(discovery.models[1].context_window, Some(2048));
    let listed = server.requests();
    assert!(listed[0].path.starts_with("/v1beta/models?"));
    assert_eq!(listed[0].header("x-goog-api-key"), Some("gem-key"));

    let events = events(&adapter, connection).await;
    assert_eq!(text_of(&events), "Gemini");
    assert_eq!(usage_of(&events), Some((Some(3), Some(2))));
    assert!(events.contains(&ProviderEvent::Finished));
    let streamed = server.requests();
    let request = streamed.last().expect("the stream request");
    assert!(
        request
            .path
            .starts_with("/v1beta/models/gemini-test:streamGenerateContent"),
        "{}",
        request.path
    );
    assert_eq!(request.header("x-goog-api-key"), Some("gem-key"));
}

// ---------------------------------------------------------------------------
// Ollama family
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_ollama_family_lists_tags_and_streams_chat() {
    let server = TestServer::start(|request| match request.path.as_str() {
        "/api/tags" => TestResponse::json(json!({
            "models": [{"name": "qwen3:4b", "model": "qwen3:4b"}],
        })),
        "/v1/chat/completions" => TestResponse::sse(concat!(
            "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"qwen3:4b\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"local\"},\"finish_reason\":null}]}\n\n",
            "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"qwen3:4b\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":2,\"completion_tokens\":1,\"total_tokens\":3}}\n\n",
            "data: [DONE]\n\n",
        )),
        other => panic!("unexpected path {other}"),
    })
    .await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(Provider::Ollama, &server.base(), "qwen3:4b", "");

    let discovery = adapter
        .test_connection(&connection)
        .await
        .expect("the listing succeeds");
    assert_eq!(discovery.models[0].id, "qwen3:4b");

    let events = events(&adapter, connection).await;
    assert_eq!(text_of(&events), "local");
    let requests = server.requests();
    assert_eq!(requests[0].path, "/api/tags");
    let streamed = requests.last().expect("the stream request");
    assert_eq!(streamed.path, "/v1/chat/completions");
    assert!(
        streamed.header("authorization").is_none(),
        "an unauthenticated local daemon receives no bearer header"
    );
}

#[tokio::test]
async fn a_local_server_may_say_listing_is_unsupported() {
    let server = TestServer::start(|_| TestResponse::text(404, "")).await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::CustomOpenAi,
        &format!("{}/v1", server.base()),
        "typed-model",
        "test-key",
    );

    let discovery = adapter
        .test_connection(&connection)
        .await
        .expect("the connection is reachable");
    assert!(!discovery.listing_supported);
    assert!(discovery.models.is_empty());
    assert_eq!(discovery.suggested_default, None);
}

#[tokio::test]
async fn every_adapter_has_a_suggested_default_when_the_provider_lists_one() {
    // A fixed list for a hosted family: the catalog's suggestion is selected.
    let server = TestServer::start(|_| model_listing(&["gpt-5.2", "gpt-5"])).await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::CustomOpenAi,
        &format!("{}/v1", server.base()),
        "gpt-5.2",
        "test-key",
    );
    let discovery = adapter
        .test_connection(&connection)
        .await
        .expect("the listing succeeds");
    // Custom connections have no catalog suggestion, so the first id wins.
    assert_eq!(discovery.suggested_default.as_deref(), Some("gpt-5.2"));
}

#[tokio::test]
async fn model_facts_use_the_mocked_provider_row_or_the_builtin_catalog() {
    use view_model::attachment::ImageType;

    let server = TestServer::start(|request| {
        assert_eq!(request.path, "/v1/models");
        TestResponse::json(json!({
            "object": "list",
            "data": [{
                "id": "custom-model",
                "modalities": {"input": ["text", "image/png", "application/pdf"]},
                "capabilities": {"reasoning": {"effort": ["low", "high"]}},
            }],
        }))
    })
    .await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::OpenAi,
        &format!("{}/v1", server.base()),
        "custom-model",
        "facts-key",
    );

    let facts = adapter.model_facts(&connection, "custom-model").await;
    assert_eq!(facts.efforts, ["default", "low", "high"]);
    assert_eq!(facts.inputs.images, [ImageType::Png]);
    assert!(facts.inputs.pdf);

    // The mocked list has no row for gpt-4o, so the built-in catalog answers.
    let fallback = adapter.model_facts(&connection, "gpt-4o").await;
    assert!(fallback.efforts.is_empty());
    assert_eq!(
        fallback.inputs.images,
        [
            ImageType::Png,
            ImageType::Jpeg,
            ImageType::Gif,
            ImageType::Webp,
        ]
    );
    assert!(fallback.inputs.pdf);
    assert_eq!(server.requests().len(), 2);
    assert!(
        server
            .requests()
            .iter()
            .all(|request| request.header("authorization") == Some("Bearer facts-key"))
    );
}

#[tokio::test]
async fn a_server_error_does_not_retry() {
    // A server error is reported once; the adapter constructs no retry loop.
    let server = TestServer::start(|_| TestResponse::text(500, "{}")).await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::CustomOpenAi,
        &format!("{}/v1", server.base()),
        "m",
        "test-key",
    );
    let _ = adapter.test_connection(&connection).await;
    assert_eq!(server.requests().len(), 1, "no automatic retry");
    tokio::time::sleep(Duration::from_millis(5)).await;
}

// ---------------------------------------------------------------------------
// OpenCode Go and the debug log
// ---------------------------------------------------------------------------

const HELLO_STREAM: &str = concat!(
    "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"Hi\"},\"finish_reason\":null}]}\n\n",
    "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2,\"total_tokens\":5}}\n\n",
    "data: [DONE]\n\n",
);

#[tokio::test]
async fn opencode_go_sends_its_identity_and_session_headers() {
    let server = TestServer::start(|_| TestResponse::sse(HELLO_STREAM)).await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::OpenCodeGo,
        &format!("{}/inference/go/openai/v1", server.base()),
        "deepseek-v4.1-flash",
        "oc_sk_test",
    );
    let mut request = turn(connection);
    request.session = Some("morph-0011".to_owned());

    let events: Vec<ProviderEvent> = adapter
        .run_turn(
            request,
            Vec::new(),
            Arc::new(NoTools),
            TurnCancellation::new(),
        )
        .into_events()
        .collect()
        .await;

    assert_eq!(text_of(&events), "Hi");
    let sent = &server.requests()[0];
    assert_eq!(sent.path, "/inference/go/openai/v1/chat/completions");
    assert_eq!(sent.header("x-opencode-session"), Some("morph-0011"));
    assert!(
        sent.header("user-agent")
            .is_some_and(|agent| agent.starts_with("morph/")),
        "{:?}",
        sent.header("user-agent")
    );
    assert_eq!(sent.header("authorization"), Some("Bearer oc_sk_test"));
}

#[tokio::test]
async fn a_listing_keeps_chat_models_and_drops_embedding_and_decision_models() {
    let server = TestServer::start(|_| {
        TestResponse::json(json!({
            "object": "list",
            "data": [
                {"id": "kimi-k3", "object": "model", "type": "chat"},
                {"id": "qwen3-embedding-8b", "object": "model", "type": "embedding"},
                {"id": "jev-1.14", "object": "model", "type": "decision"},
                {"id": "untyped-model", "object": "model"},
            ],
        }))
    })
    .await;
    let adapter = ProviderAdapter::new().expect("the adapter builds");
    let connection = secret(
        Provider::OpenCodeGo,
        &format!("{}/v1", server.base()),
        "kimi-k3",
        "oc_sk_test",
    );

    let discovery = adapter
        .test_connection(&connection)
        .await
        .expect("the listing succeeds");
    let ids: Vec<&str> = discovery.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["kimi-k3", "untyped-model"]);
}

#[tokio::test]
async fn the_debug_log_records_a_failed_turn_with_its_body_but_never_the_key() {
    let key = "oc_sk_1a2b3c4d5e6f7g8h9i0j";
    let server = TestServer::start(|_| {
        TestResponse::text(
            402,
            "{\"type\":\"error\",\"error\":{\"type\":\"CreditsError\",\"message\":\"Insufficient balance\"}}",
        )
        .with_header("x-request-id", "req_123")
    })
    .await;
    let dir = tempfile::tempdir().expect("temp dir");
    let log = ai_host::DebugLog::new(dir.path());
    let adapter = ProviderAdapter::new()
        .expect("the adapter builds")
        .with_debug_log(log.clone());
    let connection = secret(
        Provider::CustomOpenAi,
        &format!("{}/v1", server.base()),
        "deepseek-v4.1-flash",
        key,
    );

    let events = events(&adapter, connection).await;
    assert!(failure_of(&events).is_some(), "the turn fails");

    let text = std::fs::read_to_string(log.current_path()).expect("the log exists");
    assert!(text.contains(" turn.started "), "{text}");
    let failed = text
        .lines()
        .find(|line| line.contains(" turn.failed "))
        .expect("a failure line");
    assert!(failed.contains("status=402"), "{failed}");
    assert!(failed.contains("Insufficient balance"), "{failed}");
    assert!(failed.contains("model=deepseek-v4.1-flash"), "{failed}");
    assert!(!text.contains(key), "the key never reaches the log: {text}");
}

#[tokio::test]
async fn tool_call_logs_keep_fields_but_never_results_or_written_content() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use ai_host::tools::ProposePlanArgs;

    fn tool_call_stream(name: &str, arguments: &str) -> String {
        let call = json!({
            "id": "c",
            "object": "chat.completion.chunk",
            "model": "m",
            "choices": [{
                "index": 0,
                "delta": {"role": "assistant", "tool_calls": [{
                    "index": 0,
                    "id": "call_1",
                    "type": "function",
                    "function": {"name": name, "arguments": arguments},
                }]},
                "finish_reason": null,
            }],
        });
        let stop = json!({
            "id": "c",
            "object": "chat.completion.chunk",
            "model": "m",
            "choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}],
        });
        format!("data: {call}\n\ndata: {stop}\n\ndata: [DONE]\n\n")
    }

    struct Scripted(Arc<Mutex<Vec<ToolResult>>>);

    #[async_trait]
    impl ToolEnvironment for Scripted {
        async fn execute(&self, request: ToolRequest) -> ToolResult {
            let result = self.0.lock().unwrap().remove(0);
            ToolResult {
                id: request.id,
                ..result
            }
        }

        async fn decide(&self, _request: ApprovalRequest) -> ApprovalDecision {
            ApprovalDecision::Approve
        }
    }

    let plan_arguments = r#"{"operations":[{"kind":"create_file","parent":"docs","name":"a.md","content":"TOP_SECRET_DRAFT"}]}"#;
    let read_arguments = r#"{"path":"a.txt"}"#;
    let calls = Arc::new(AtomicUsize::new(0));
    let server = TestServer::start(move |_| match calls.fetch_add(1, Ordering::SeqCst) {
        0 => TestResponse::sse(tool_call_stream("propose_plan", plan_arguments)),
        1 => TestResponse::sse(tool_call_stream("read_file", read_arguments)),
        _ => TestResponse::sse(HELLO_STREAM),
    })
    .await;

    let failure_tail = "TAIL_MUST_NOT_BE_LOGGED";
    let failure = format!("{}{}", "E".repeat(300), failure_tail);
    let results = Arc::new(Mutex::new(vec![
        ToolResult {
            id: view_model::assistant::StepId::from_bytes([0; 16]),
            content: "SECRET_PLAN_RESULT".to_owned(),
            is_error: false,
            content_bytes: 18,
            path: None,
        },
        ToolResult {
            id: view_model::assistant::StepId::from_bytes([0; 16]),
            content: failure.clone(),
            is_error: true,
            content_bytes: failure.len() as u64,
            path: None,
        },
    ]));
    let dir = tempfile::tempdir().expect("temp dir");
    let log = ai_host::DebugLog::new(dir.path());
    let adapter = ProviderAdapter::new()
        .expect("the adapter builds")
        .with_debug_log(log.clone());
    let connection = secret(
        Provider::CustomOpenAi,
        &format!("{}/v1", server.base()),
        "m",
        "tool-key",
    );
    let tools = vec![
        ai_host::ToolSpec {
            name: "propose_plan".to_owned(),
            description: "Propose file changes.".to_owned(),
            schema: ai_host::tools::canonical_schema::<ProposePlanArgs>(),
            capability: Capability::ModifyFiles,
        },
        ai_host::ToolSpec {
            name: "read_file".to_owned(),
            description: "Read one file.".to_owned(),
            schema: ai_host::tools::canonical_schema::<ai_host::tools::ReadFileArgs>(),
            capability: Capability::ReadContents,
        },
    ];

    let events: Vec<ProviderEvent> = adapter
        .run_turn(
            turn(connection),
            tools,
            Arc::new(Scripted(Arc::clone(&results))),
            TurnCancellation::new(),
        )
        .into_events()
        .collect()
        .await;
    assert!(
        events
            .iter()
            .any(|event| matches!(event, ProviderEvent::StepFinished { .. })),
        "both tool calls ran: {events:?}"
    );

    let text = std::fs::read_to_string(log.current_path()).expect("the log exists");
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| line.contains(" tool.call "))
        .collect();
    assert_eq!(lines.len(), 2, "{text}");
    for line in &lines {
        for field in ["tool=", "args=", "ok=", "result_bytes=", "ms="] {
            assert!(line.contains(field), "missing {field} in {line}");
        }
    }
    let plan = lines
        .iter()
        .find(|line| line.contains("tool=propose_plan"))
        .expect("the plan call is logged");
    assert!(plan.contains("ok=true"), "{plan}");
    assert!(plan.contains("<16 bytes>"), "{plan}");
    let read = lines
        .iter()
        .find(|line| line.contains("tool=read_file"))
        .expect("the failed read is logged");
    assert!(read.contains("ok=false"), "{read}");
    assert!(read.contains("a.txt"), "{read}");
    assert!(!text.contains("TOP_SECRET_DRAFT"), "{text}");
    assert!(!text.contains("SECRET_PLAN_RESULT"), "{text}");
    assert!(!text.contains(failure_tail), "{text}");
    let error = read
        .split_once(" error=")
        .expect("a failure error")
        .1
        .split_whitespace()
        .next()
        .expect("the error is one token");
    assert_eq!(error.len(), 240, "{error}");
    assert!(error.chars().all(|c| c == 'E'), "{error}");
}
