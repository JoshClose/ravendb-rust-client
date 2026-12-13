//! A fake OpenAI-compatible chat model that runs inside the test process, for AI agent tests.
//!
//! [`FakeModel::start`] binds `0.0.0.0` on an ephemeral port and answers the RavenDB server's
//! `POST <endpoint>/chat/completions` calls from a per-test script of [`Reply`]s, one reply per
//! call, in order. It records every request it gets ([`Exchange`]), with its method, path,
//! headers and body, and the response it sent.
//!
//! The server reaches the test process at [`FakeModel::endpoint`]: `http://<host>:<port>/v1`,
//! where `<host>` is `RAVENDB_TEST_MODEL_HOST` ([`MODEL_HOST_ENV`]), or `host.docker.internal`
//! ([`DEFAULT_MODEL_HOST`]) when it is unset. That name reaches the host from a container on
//! Docker Desktop; on Linux, containers get it from `--add-host=host.docker.internal:host-gateway`
//! (the test driver, `cargo xtask test-server up` and the CI service containers pass it). Set
//! `RAVENDB_TEST_MODEL_HOST=127.0.0.1` for a server that runs on the host itself.
//!
//! The HTTP/1.1 is hand-rolled and minimal: one request per connection (`Connection: close`),
//! request bodies with `Content-Length` or chunked, responses with `Content-Length`, and
//! streamed responses (server-sent events) chunked. No real model and no API key is involved:
//! the connection string carries [`FAKE_API_KEY`].
//!
//! ```ignore
//! let model = FakeModel::start().await?;
//! model.put_connection_string(&store, "fake").await?;
//! model.reply(Reply::json(&json!({ "answer": "42" })));
//! // ... run a conversation turn through the server ...
//! assert_eq!(model.chat_requests().len(), 1);
//! ```

#![allow(dead_code)] // each test binary uses a different part of the support module

use ravendb_client::documents::DocumentStore;
use ravendb_client::documents::operations::ai::{AiConnectionString, AiModelType, OpenAiSettings};
use ravendb_client::documents::operations::connection_strings::PutConnectionStringOperation;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// The host name or IP address the RavenDB server uses to reach the test process.
pub const MODEL_HOST_ENV: &str = "RAVENDB_TEST_MODEL_HOST";
/// The default for [`MODEL_HOST_ENV`]: the host as seen from a Docker container.
pub const DEFAULT_MODEL_HOST: &str = "host.docker.internal";
/// The API key in the fake model's connection strings. A dummy: it is never checked.
pub const FAKE_API_KEY: &str = "fake-api-key";
/// The model name in the fake model's connection strings.
pub const FAKE_MODEL_NAME: &str = "fake-model";
/// The token usage the fake model reports for every completion.
pub const FAKE_USAGE: Usage = Usage {
    prompt_tokens: 21,
    completion_tokens: 8,
    cached_tokens: 3,
};

/// Streamed content is cut into pieces of this many characters, one event each.
const STREAM_PIECE_CHARS: usize = 6;
/// The pause between two streamed events, so the server sees them arrive one by one.
const STREAM_EVENT_DELAY: Duration = Duration::from_millis(15);

/// Token counts in a completion's `usage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    /// `prompt_tokens`.
    pub prompt_tokens: u64,
    /// `completion_tokens`.
    pub completion_tokens: u64,
    /// `prompt_tokens_details.cached_tokens`.
    pub cached_tokens: u64,
}

impl Usage {
    fn to_json(self) -> Value {
        json!({
            "prompt_tokens": self.prompt_tokens,
            "completion_tokens": self.completion_tokens,
            "total_tokens": self.prompt_tokens + self.completion_tokens,
            "prompt_tokens_details": { "cached_tokens": self.cached_tokens, "audio_tokens": 0 },
            "completion_tokens_details": {
                "reasoning_tokens": 0,
                "audio_tokens": 0,
                "accepted_prediction_tokens": 0,
                "rejected_prediction_tokens": 0
            }
        })
    }
}

/// A function call the model asks for (an entry of the message's `tool_calls`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    /// The call's id; the server answers it with a `tool` message of the same `tool_call_id`.
    pub id: String,
    /// The function (an agent query or action) to call.
    pub name: String,
    /// The arguments, a JSON object as a string.
    pub arguments: String,
}

impl ToolCall {
    /// A call of `name` with `arguments` (serialized to a string, as OpenAI sends them).
    pub fn new(id: impl Into<String>, name: impl Into<String>, arguments: &Value) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            arguments: arguments.to_string(),
        }
    }
}

/// What the fake model answers to one call.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// An assistant message with this content (`finish_reason` `stop`).
    Content(String),
    /// An assistant message that calls functions (`finish_reason` `tool_calls`).
    ToolCalls(Vec<ToolCall>),
    /// A raw HTTP response, such as an error.
    Http {
        /// The status code.
        status: u16,
        /// The `Content-Type`.
        content_type: String,
        /// The body.
        body: String,
    },
}

impl Reply {
    /// An assistant message with `text` as its content.
    pub fn content(text: impl Into<String>) -> Self {
        Reply::Content(text.into())
    }

    /// An assistant message whose content is `value` as JSON text (what a model answers to a
    /// `response_format` with a JSON schema).
    pub fn json(value: &Value) -> Self {
        Reply::Content(value.to_string())
    }

    /// An assistant message that calls one function.
    pub fn tool_call(id: impl Into<String>, name: impl Into<String>, arguments: &Value) -> Self {
        Reply::ToolCalls(vec![ToolCall::new(id, name, arguments)])
    }

    /// An OpenAI-style error response.
    pub fn error(status: u16, message: &str) -> Self {
        Reply::Http {
            status,
            content_type: "application/json".to_owned(),
            body: json!({
                "error": { "message": message, "type": "invalid_request_error", "param": null, "code": null }
            })
            .to_string(),
        }
    }

    /// A streamed response made of these `chat.completion.chunk` events as they are, then
    /// `data: [DONE]`, for streams the model wouldn't normally send (one that ends with
    /// incomplete JSON, for example).
    pub fn event_stream(events: &[Value]) -> Self {
        Reply::Http {
            status: 200,
            content_type: "text/event-stream".to_owned(),
            body: event_texts(events).concat(),
        }
    }
}

/// A request the fake model received.
#[derive(Debug, Clone)]
pub struct RecordedRequest {
    /// The method, such as `POST`.
    pub method: String,
    /// The path and query string, such as `/v1/chat/completions`.
    pub path: String,
    /// The headers, in the order received.
    pub headers: Vec<(String, String)>,
    /// The body (de-chunked).
    pub body: Vec<u8>,
}

impl RecordedRequest {
    /// The first header named `name` (case-insensitive).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// The body as JSON, if it is JSON.
    pub fn json(&self) -> Option<Value> {
        serde_json::from_slice(&self.body).ok()
    }

    /// Whether this is a chat completion call.
    pub fn is_chat_completion(&self) -> bool {
        self.method == "POST"
            && self
                .path
                .split('?')
                .next()
                .unwrap_or("")
                .ends_with("/chat/completions")
    }
}

/// A request and the response the fake model sent.
#[derive(Debug, Clone)]
pub struct Exchange {
    /// The request.
    pub request: RecordedRequest,
    /// The response's status code.
    pub status: u16,
    /// The response's `Content-Type`.
    pub content_type: String,
    /// The response body; for a streamed response, the server-sent events as sent.
    pub body: String,
}

impl Exchange {
    /// The exchange as JSON, for fixtures: the request body is parsed when it is JSON, and a
    /// JSON response body too.
    pub fn to_json(&self) -> Value {
        let headers: serde_json::Map<String, Value> = self
            .request
            .headers
            .iter()
            .map(|(n, v)| (n.clone(), Value::String(v.clone())))
            .collect();
        let request_body = self.request.json().unwrap_or_else(|| {
            Value::String(String::from_utf8_lossy(&self.request.body).into_owned())
        });
        let response_body = if self.content_type.starts_with("application/json") {
            serde_json::from_str(&self.body).unwrap_or_else(|_| Value::String(self.body.clone()))
        } else {
            Value::String(self.body.clone())
        };
        json!({
            "request": {
                "method": self.request.method,
                "path": self.request.path,
                "headers": headers,
                "body": request_body,
            },
            "response": {
                "status": self.status,
                "content_type": self.content_type,
                "body": response_body,
            }
        })
    }
}

#[derive(Default)]
struct State {
    replies: VecDeque<Reply>,
    exchanges: Vec<Exchange>,
    next_id: u64,
}

type Shared = Arc<Mutex<State>>;

fn lock(state: &Shared) -> std::sync::MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The fake model server. Stops accepting connections when dropped.
pub struct FakeModel {
    address: SocketAddr,
    host: String,
    state: Shared,
    accept: JoinHandle<()>,
}

impl Drop for FakeModel {
    fn drop(&mut self) {
        self.accept.abort();
    }
}

impl FakeModel {
    /// Starts the server on `0.0.0.0` and an ephemeral port.
    pub async fn start() -> io::Result<Self> {
        let listener = TcpListener::bind(("0.0.0.0", 0)).await?;
        let address = listener.local_addr()?;
        let state: Shared = Arc::default();
        let accept = tokio::spawn(accept_loop(listener, state.clone()));
        let host = std::env::var(MODEL_HOST_ENV)
            .ok()
            .map(|h| h.trim().to_owned())
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| DEFAULT_MODEL_HOST.to_owned());
        Ok(Self {
            address,
            host,
            state,
            accept,
        })
    }

    /// The port the server listens on.
    pub fn port(&self) -> u16 {
        self.address.port()
    }

    /// The URL the RavenDB server should call: `http://<host>:<port>/v1`.
    pub fn endpoint(&self) -> String {
        format!("http://{}:{}/v1", self.host, self.port())
    }

    /// OpenAI settings that point at this server, with a dummy key.
    pub fn open_ai_settings(&self) -> OpenAiSettings {
        OpenAiSettings::new(FAKE_API_KEY, self.endpoint(), FAKE_MODEL_NAME)
    }

    /// A chat connection string named `name` to this server.
    pub fn connection_string(&self, name: &str) -> AiConnectionString {
        AiConnectionString::new(name, AiModelType::Chat)
            .with_identifier(name.to_ascii_lowercase())
            .with_open_ai(self.open_ai_settings())
    }

    /// Stores [`connection_string`](Self::connection_string) in the store's database.
    pub async fn put_connection_string(
        &self,
        store: &DocumentStore,
        name: &str,
    ) -> ravendb_client::Result<()> {
        store
            .maintenance()
            .send(PutConnectionStringOperation::new(
                self.connection_string(name),
            ))
            .await
            .map(drop)
    }

    /// Adds a reply to the end of the script.
    pub fn reply(&self, reply: Reply) -> &Self {
        lock(&self.state).replies.push_back(reply);
        self
    }

    /// How many scripted replies are left.
    pub fn remaining_replies(&self) -> usize {
        lock(&self.state).replies.len()
    }

    /// Every request so far, with the response sent.
    pub fn exchanges(&self) -> Vec<Exchange> {
        lock(&self.state).exchanges.clone()
    }

    /// The bodies of the chat completion calls so far.
    pub fn chat_requests(&self) -> Vec<Value> {
        lock(&self.state)
            .exchanges
            .iter()
            .filter(|e| e.request.is_chat_completion())
            .filter_map(|e| e.request.json())
            .collect()
    }

    /// Forgets the recorded exchanges (the script is kept).
    pub fn clear_exchanges(&self) {
        lock(&self.state).exchanges.clear();
    }

    /// The exchanges as a JSON array, for fixtures ([`Exchange::to_json`]), with the
    /// ephemeral port in the `Host` header written as `<port>` so recordings compare.
    pub fn transcript(&self) -> Value {
        let port = format!(":{}", self.port());
        Value::Array(
            self.exchanges()
                .iter()
                .map(|exchange| {
                    let mut json = exchange.to_json();
                    if let Some(host) = json["request"]["headers"]["Host"].as_str() {
                        json["request"]["headers"]["Host"] =
                            Value::String(host.replace(&port, ":<port>"));
                    }
                    json
                })
                .collect(),
        )
    }
}

async fn accept_loop(listener: TcpListener, state: Shared) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                tokio::spawn(serve(stream, state.clone()));
            }
            Err(e) => {
                eprintln!("fake model: accept failed: {e}");
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }
}

async fn serve(mut stream: TcpStream, state: Shared) {
    if let Err(e) = serve_one(&mut stream, &state).await {
        eprintln!("fake model: {e}");
    }
    let _ = stream.shutdown().await;
}

async fn serve_one(stream: &mut TcpStream, state: &Shared) -> io::Result<()> {
    let Some(request) = read_request(stream).await? else {
        return Ok(());
    };
    let (reply, id) = {
        let mut state = lock(state);
        state.next_id += 1;
        let reply = if request.is_chat_completion() {
            state.replies.pop_front()
        } else {
            None
        };
        (reply, state.next_id)
    };
    let body_json = request.json().unwrap_or(Value::Null);
    let model = body_json["model"]
        .as_str()
        .unwrap_or(FAKE_MODEL_NAME)
        .to_owned();
    let streamed = body_json["stream"].as_bool().unwrap_or(false);
    let include_usage = body_json["stream_options"]["include_usage"]
        .as_bool()
        .unwrap_or(false);

    let json_type = "application/json".to_owned();
    let (status, content_type, body, events) = if !request.is_chat_completion() {
        let message = format!(
            "the fake model only serves POST .../chat/completions, not {} {}",
            request.method, request.path
        );
        let body = json!({ "error": { "message": message, "type": "invalid_request_error" } });
        (404, json_type, body.to_string(), None)
    } else {
        match reply {
            None => {
                let message = "the fake model has no scripted reply left for this call";
                let body = json!({ "error": { "message": message, "type": "server_error" } });
                (500, json_type, body.to_string(), None)
            }
            Some(Reply::Http {
                status,
                content_type,
                body,
            }) => (status, content_type, body, None),
            Some(reply) if streamed => {
                let events = event_texts(&stream_events(&reply, id, &model, include_usage));
                let body = events.concat();
                (200, "text/event-stream".to_owned(), body, Some(events))
            }
            Some(reply) => {
                let body = completion(&reply, id, &model).to_string();
                (200, json_type, body, None)
            }
        }
    };
    // Recorded before the response is sent: the server may answer its client (and the test
    // read the exchanges) as soon as it has the response.
    lock(state).exchanges.push(Exchange {
        request,
        status,
        content_type: content_type.clone(),
        body: body.clone(),
    });
    match events {
        Some(events) => write_event_stream(stream, &events).await,
        None => write_response(stream, status, &content_type, &body).await,
    }
}

const CREATED: u64 = 1_765_000_000;

/// A `chat.completion` object.
fn completion(reply: &Reply, id: u64, model: &str) -> Value {
    let (message, finish_reason) = match reply {
        Reply::Content(text) => (
            json!({ "role": "assistant", "content": text, "refusal": null, "annotations": [] }),
            "stop",
        ),
        Reply::ToolCalls(calls) => (
            json!({
                "role": "assistant",
                "content": null,
                "refusal": null,
                "annotations": [],
                "tool_calls": calls.iter().map(|c| json!({
                    "id": c.id,
                    "type": "function",
                    "function": { "name": c.name, "arguments": c.arguments }
                })).collect::<Vec<_>>()
            }),
            "tool_calls",
        ),
        Reply::Http { .. } => unreachable!("raw replies are sent as they are"),
    };
    json!({
        "id": format!("chatcmpl-fake-{id}"),
        "object": "chat.completion",
        "created": CREATED,
        "model": model,
        "choices": [{ "index": 0, "message": message, "logprobs": null, "finish_reason": finish_reason }],
        "usage": FAKE_USAGE.to_json(),
        "service_tier": "default",
        "system_fingerprint": "fp_fake"
    })
}

/// The `chat.completion.chunk` events of a streamed reply, without the final `[DONE]`.
fn stream_events(reply: &Reply, id: u64, model: &str, include_usage: bool) -> Vec<Value> {
    let chunk = |delta: Value, finish_reason: Value| {
        json!({
            "id": format!("chatcmpl-fake-{id}"),
            "object": "chat.completion.chunk",
            "created": CREATED,
            "model": model,
            "service_tier": "default",
            "system_fingerprint": "fp_fake",
            "choices": [{ "index": 0, "delta": delta, "logprobs": null, "finish_reason": finish_reason }],
            "usage": null
        })
    };
    let mut events = vec![chunk(
        json!({ "role": "assistant", "content": "", "refusal": null }),
        Value::Null,
    )];
    let finish_reason = match reply {
        Reply::Content(text) => {
            for piece in pieces(text) {
                events.push(chunk(json!({ "content": piece }), Value::Null));
            }
            "stop"
        }
        Reply::ToolCalls(calls) => {
            for (index, call) in calls.iter().enumerate() {
                events.push(chunk(
                    json!({ "tool_calls": [{
                        "index": index,
                        "id": call.id,
                        "type": "function",
                        "function": { "name": call.name, "arguments": "" }
                    }] }),
                    Value::Null,
                ));
                for piece in pieces(&call.arguments) {
                    events.push(chunk(
                        json!({ "tool_calls": [{ "index": index, "function": { "arguments": piece } }] }),
                        Value::Null,
                    ));
                }
            }
            "tool_calls"
        }
        Reply::Http { .. } => unreachable!("raw replies are sent as they are"),
    };
    events.push(chunk(json!({}), Value::String(finish_reason.to_owned())));
    if include_usage {
        events.push(json!({
            "id": format!("chatcmpl-fake-{id}"),
            "object": "chat.completion.chunk",
            "created": CREATED,
            "model": model,
            "service_tier": "default",
            "system_fingerprint": "fp_fake",
            "choices": [],
            "usage": FAKE_USAGE.to_json()
        }));
    }
    events
}

/// `text` cut into pieces of [`STREAM_PIECE_CHARS`] characters.
fn pieces(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    chars
        .chunks(STREAM_PIECE_CHARS)
        .map(|c| c.iter().collect())
        .collect()
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

async fn write_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &str,
) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        reason(status),
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    stream.flush().await
}

/// The server-sent events for `events`, then `data: [DONE]`.
fn event_texts(events: &[Value]) -> Vec<String> {
    let mut texts: Vec<String> = events.iter().map(|e| format!("data: {e}\n\n")).collect();
    texts.push("data: [DONE]\n\n".to_owned());
    texts
}

/// Writes server-sent events in a chunked response, one HTTP chunk per event, with a pause
/// between them.
async fn write_event_stream(stream: &mut TcpStream, events: &[String]) -> io::Result<()> {
    stream
        .write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-cache\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
        )
        .await?;
    for text in events {
        let mut chunk = String::new();
        let _ = write!(chunk, "{:x}\r\n{text}\r\n", text.len());
        stream.write_all(chunk.as_bytes()).await?;
        stream.flush().await?;
        tokio::time::sleep(STREAM_EVENT_DELAY).await;
    }
    stream.write_all(b"0\r\n\r\n").await?;
    stream.flush().await
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

async fn read_more(stream: &mut TcpStream, buffer: &mut Vec<u8>) -> io::Result<bool> {
    let mut chunk = [0u8; 16 * 1024];
    let n = stream.read(&mut chunk).await?;
    buffer.extend_from_slice(&chunk[..n]);
    Ok(n > 0)
}

/// Reads one request. `None` when the peer closed the connection before sending one.
async fn read_request(stream: &mut TcpStream) -> io::Result<Option<RecordedRequest>> {
    let mut buffer = Vec::new();
    let head_end = loop {
        if let Some(end) = find(&buffer, b"\r\n\r\n") {
            break end;
        }
        if !read_more(stream, &mut buffer).await? {
            return Ok(None);
        }
    };
    let head = String::from_utf8_lossy(&buffer[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut request_line = lines.next().unwrap_or_default().split(' ');
    let method = request_line.next().unwrap_or_default().to_owned();
    let path = request_line.next().unwrap_or_default().to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_owned(), v.trim().to_owned()))
        .collect();
    let header = |name: &str| {
        headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    };
    if header("expect").is_some_and(|v| v.eq_ignore_ascii_case("100-continue")) {
        stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").await?;
    }
    let mut rest = buffer.split_off(head_end + 4);
    let body = if header("transfer-encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
        loop {
            if let Some(body) = decode_chunked(&rest)? {
                break body;
            }
            if !read_more(stream, &mut rest).await? {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the connection closed inside a chunked body",
                ));
            }
        }
    } else {
        let length: usize = header("content-length")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        while rest.len() < length {
            if !read_more(stream, &mut rest).await? {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the connection closed inside the body",
                ));
            }
        }
        rest.truncate(length);
        rest
    };
    Ok(Some(RecordedRequest {
        method,
        path,
        headers,
        body,
    }))
}

/// Decodes a chunked HTTP/1.1 body; `None` while it is incomplete.
pub fn decode_chunked(data: &[u8]) -> io::Result<Option<Vec<u8>>> {
    let mut body = Vec::new();
    let mut at = 0;
    loop {
        let Some(line_end) = find(&data[at..], b"\r\n") else {
            return Ok(None);
        };
        let size_line = String::from_utf8_lossy(&data[at..at + line_end]);
        let size_text = size_line.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size_text, 16).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("bad chunk size {size_text:?}: {e}"),
            )
        })?;
        at += line_end + 2;
        if size == 0 {
            // The last chunk, then trailers (if any), then an empty line.
            let rest = &data[at..];
            let complete = rest.starts_with(b"\r\n") || find(rest, b"\r\n\r\n").is_some();
            return Ok(complete.then_some(body));
        }
        if data.len() < at + size + 2 {
            return Ok(None);
        }
        body.extend_from_slice(&data[at..at + size]);
        at += size + 2;
    }
}
