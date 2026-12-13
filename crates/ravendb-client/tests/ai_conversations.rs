//! AI agent conversations end to end (7.2): real conversation turns through a live server
//! that calls a fake model instead of a real provider.
//!
//! The model is `support::fake_model::FakeModel`, an OpenAI-compatible chat completions
//! server in this process; the server reaches it at `http://host.docker.internal:<port>/v1`
//! (`RAVENDB_TEST_MODEL_HOST` overrides the host). No API key is involved. The turns are the
//! client's own `RunConversationOperation`, and the messages its
//! `GetConversationMessagesOperation`, sent with `store.maintenance()`;
//! `support::conversations::Traffic` keeps the requests as they went over the wire, so the
//! tests check those too. The body of a turn with attachments is streamed; `support::wire`
//! reads it from a local socket the same turn is sent to.
//!
//! Written from the behavior of the C# client's `RunConversationOperation`,
//! `GetConversationMessagesOperation` and `AiConversation` at 7.2.11 and of the server; the
//! reference clients have no server tests for conversations (theirs need a real model).
//!
//! AI agents need a licensed server (`LicenseLimitException` otherwise), so the server tests
//! are behind the test-only `licensed-tests` feature. The fake model's own tests need no server.
//!
//! With `RAVENDB_RECORD_FIXTURES=1`, the server tests rewrite the transcripts in
//! `tests/fixtures/ai_conversations/` (see the README there), which
//! `tests/ai_conversation_fixtures.rs` reads back through the client without a server.

mod support;

use serde_json::{Value, json};
use std::time::Duration;
use support::fake_model::{FAKE_MODEL_NAME, FakeModel, Reply, decode_chunked};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

/// Sends one HTTP/1.1 request to the fake model on 127.0.0.1, with a chunked body as .NET's
/// `HttpClient` sends it, and returns the status line, the headers and the de-chunked body.
async fn post_to_model(
    model: &FakeModel,
    path: &str,
    body: &Value,
) -> std::io::Result<(String, String, Vec<u8>)> {
    let mut stream = TcpStream::connect(("127.0.0.1", model.port())).await?;
    let body = body.to_string();
    let (first, second) = body.split_at(body.len() / 2);
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{first}\r\n{:x}\r\n{second}\r\n0\r\n\r\n",
        first.len(),
        second.len()
    );
    stream.write_all(request.as_bytes()).await?;
    let mut response = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut response))
        .await
        .map_err(std::io::Error::other)??;
    let head_end = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("a complete head");
    let head = String::from_utf8_lossy(&response[..head_end]).into_owned();
    let raw_body = &response[head_end + 4..];
    let (status, headers) = head.split_once("\r\n").unwrap_or((&head, ""));
    let body = if headers.contains("Transfer-Encoding: chunked") {
        decode_chunked(raw_body)?.expect("a complete chunked body")
    } else {
        raw_body.to_vec()
    };
    Ok((status.to_owned(), headers.to_owned(), body))
}

#[tokio::test]
async fn fake_model_answers_chat_completions_from_its_script() -> TestResult {
    let model = FakeModel::start().await?;
    assert!(model.endpoint().ends_with(&format!(":{}/v1", model.port())));
    model.reply(Reply::json(&json!({ "Answer": "42" })));
    model.reply(Reply::tool_call("call_1", "Lookup", &json!({ "Key": "k" })));

    let request =
        json!({ "model": FAKE_MODEL_NAME, "messages": [{ "role": "user", "content": "q" }] });
    let (status, headers, body) = post_to_model(&model, "/v1/chat/completions", &request).await?;
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert!(
        headers.contains("Content-Type: application/json"),
        "{headers}"
    );
    let body: Value = serde_json::from_slice(&body)?;
    assert_eq!(body["object"], "chat.completion");
    assert_eq!(body["choices"][0]["finish_reason"], "stop");
    assert_eq!(
        body["choices"][0]["message"]["content"],
        r#"{"Answer":"42"}"#
    );
    assert_eq!(body["usage"]["total_tokens"], 29);

    let (_, _, body) = post_to_model(&model, "/v1/chat/completions", &request).await?;
    let body: Value = serde_json::from_slice(&body)?;
    assert_eq!(body["choices"][0]["finish_reason"], "tool_calls");
    let call = &body["choices"][0]["message"]["tool_calls"][0];
    assert_eq!(call["id"], "call_1");
    assert_eq!(call["function"]["name"], "Lookup");
    assert_eq!(call["function"]["arguments"], r#"{"Key":"k"}"#);

    // The script is used up; other paths are not served.
    let (status, _, _) = post_to_model(&model, "/v1/chat/completions", &request).await?;
    assert_eq!(status, "HTTP/1.1 500 Internal Server Error");
    let (status, _, _) = post_to_model(&model, "/v1/embeddings", &request).await?;
    assert_eq!(status, "HTTP/1.1 404 Not Found");

    let exchanges = model.exchanges();
    assert_eq!(exchanges.len(), 4);
    assert_eq!(exchanges[0].request.method, "POST");
    assert_eq!(exchanges[0].request.path, "/v1/chat/completions");
    assert_eq!(exchanges[0].request.json(), Some(request.clone()));
    assert_eq!(
        exchanges[0].request.header("content-type"),
        Some("application/json")
    );
    assert_eq!(model.chat_requests().len(), 3);
    assert_eq!(model.transcript()[0]["request"]["body"], request);
    Ok(())
}

#[tokio::test]
async fn fake_model_streams_when_asked() -> TestResult {
    let model = FakeModel::start().await?;
    model.reply(Reply::content("Hello, streaming world"));
    model.reply(Reply::tool_call("call_7", "Lookup", &json!({ "Key": "k" })));
    let request = json!({
        "model": FAKE_MODEL_NAME,
        "messages": [],
        "stream": true,
        "stream_options": { "include_usage": true }
    });

    let (status, headers, body) = post_to_model(&model, "/v1/chat/completions", &request).await?;
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert!(headers.contains("text/event-stream"), "{headers}");
    let events: Vec<String> = String::from_utf8_lossy(&body)
        .split("\n\n")
        .filter(|e| !e.is_empty())
        .map(|e| e.strip_prefix("data: ").expect("a data line").to_owned())
        .collect();
    assert_eq!(events.last().map(String::as_str), Some("[DONE]"));
    let chunks: Vec<Value> = events[..events.len() - 1]
        .iter()
        .map(|e| serde_json::from_str(e))
        .collect::<Result<_, _>>()?;
    let content: String = chunks
        .iter()
        .filter_map(|c| c["choices"][0]["delta"]["content"].as_str())
        .collect();
    assert_eq!(content, "Hello, streaming world");
    assert!(chunks.len() > 4, "the content comes in pieces");
    let finish = &chunks[chunks.len() - 2];
    assert_eq!(finish["choices"][0]["finish_reason"], "stop");
    let usage = &chunks[chunks.len() - 1];
    assert_eq!(usage["choices"], json!([]));
    assert_eq!(usage["usage"]["prompt_tokens"], 21);

    let (_, _, body) = post_to_model(&model, "/v1/chat/completions", &request).await?;
    let text = String::from_utf8_lossy(&body).into_owned();
    assert!(text.contains(r#""id":"call_7""#), "{text}");
    assert!(text.contains(r#""finish_reason":"tool_calls""#), "{text}");
    // What was sent is recorded as sent.
    assert_eq!(model.exchanges()[0].content_type, "text/event-stream");
    assert!(model.exchanges()[1].body.ends_with("data: [DONE]\n\n"));
    Ok(())
}

#[test]
fn chunked_bodies_are_decoded() {
    assert_eq!(
        decode_chunked(b"3\r\nabc\r\n2;ext=1\r\nde\r\n0\r\n\r\n").unwrap(),
        Some(b"abcde".to_vec())
    );
    assert_eq!(
        decode_chunked(b"1\r\na\r\n0\r\nTrailer: x\r\n\r\n").unwrap(),
        Some(b"a".to_vec())
    );
    assert_eq!(decode_chunked(b"3\r\nabc\r\n").unwrap(), None);
    assert_eq!(decode_chunked(b"3\r\nab").unwrap(), None);
    assert_eq!(decode_chunked(b"1\r\na\r\n0\r\n").unwrap(), None);
    assert!(decode_chunked(b"zz\r\n").is_err());
}

#[cfg(feature = "licensed-tests")]
mod server {
    use super::TestResult;
    use super::support::conversations::{Sent, Traffic, expect_error};
    use super::support::fake_model::{FAKE_API_KEY, FAKE_MODEL_NAME, FakeModel, Reply};
    use super::support::fixtures::{Recorder, multipart_boundary, parse_multipart};
    use super::support::wire::{self, WireRequest};
    use ravendb_client::documents::ai::{
        AiConversationCreationOptions, AiConversationParameterOptions, AiConversationResult,
        AiOutputOptions,
    };
    use ravendb_client::documents::commands::PutDocumentCommand;
    use ravendb_client::documents::commands::batches::{CommandData, PutAttachmentCommandData};
    use ravendb_client::documents::conventions::DocumentConventions;
    use ravendb_client::documents::operations::MaintenanceOperation;
    use ravendb_client::documents::operations::ai::AiUsage;
    use ravendb_client::documents::operations::ai::agents::{
        AiAgentActionRequestType, AiAgentActionResponse, AiAgentConfiguration, AiAgentParameter,
        AiAgentToolAction, AiAgentToolQuery, AiConversationDetailLevel,
        AiConversationMessagesResult, AiMessageRole, ConversationResult,
        GetConversationMessagesOperation, GetConversationMessagesOptions, RunConversationOperation,
    };
    use ravendb_client::prelude::*;
    use ravendb_test_driver::TestDatabase;
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};
    use std::convert::Infallible;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    type BoxResult<T> = std::result::Result<T, Box<dyn std::error::Error>>;

    const AREA: &str = "ai_conversations";
    const CONNECTION_STRING: &str = "fake-model";
    const SYSTEM_PROMPT: &str = "You answer questions about the weather.";
    /// The agent's sample object; the server derives the answer's JSON schema from it.
    const SAMPLE_OBJECT: &str = r#"{"Answer":"the answer"}"#;
    /// The creation options C# sends when none are given.
    const DEFAULT_CREATION_OPTIONS: &str =
        r#"{"ExpirationInSec":null,"MaxModelIterationsPerCall":null,"Parameters":null}"#;

    /// The answer of the agents here (their sample object).
    #[derive(Debug, Clone, PartialEq, Deserialize)]
    struct Answer {
        #[serde(rename = "Answer")]
        answer: String,
    }

    fn answer(text: &str) -> Option<Answer> {
        Some(Answer {
            answer: text.to_owned(),
        })
    }

    /// A fake model, a fresh database, a chat connection string to the model, and the
    /// requests the store sends.
    struct Setup {
        model: FakeModel,
        store: DocumentStore,
        traffic: Traffic,
        /// Dropping it deletes the database.
        _db: TestDatabase,
    }

    impl Setup {
        /// Sends a conversation turn with `store.maintenance()`.
        async fn turn<T>(&self, turn: RunConversationOperation<T>) -> Sent<ConversationResult<T>>
        where
            T: serde::de::DeserializeOwned + Send + 'static,
        {
            self.traffic.send(&self.store, turn).await
        }

        /// The messages of a conversation with `store.maintenance()`.
        async fn messages(
            &self,
            conversation_id: &str,
            detail_level: AiConversationDetailLevel,
        ) -> BoxResult<Sent<Option<AiConversationMessagesResult>>> {
            let operation = GetConversationMessagesOperation::with_options(
                GetConversationMessagesOptions::new(conversation_id).detail_level(detail_level),
            )?;
            Ok(self.traffic.send(&self.store, operation).await)
        }
    }

    async fn setup() -> BoxResult<Setup> {
        let model = FakeModel::start().await?;
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        model
            .put_connection_string(&store, CONNECTION_STRING)
            .await?;
        let traffic = Traffic::attach(&store)?;
        Ok(Setup {
            model,
            store,
            traffic,
            _db: db,
        })
    }

    /// An agent that answers `{"Answer": …}` and has a `GetTemperature` action.
    fn weather_agent() -> AiAgentConfiguration {
        let mut agent = AiAgentConfiguration::new("Weather", CONNECTION_STRING, SYSTEM_PROMPT);
        agent.sample_object = Some(SAMPLE_OBJECT.to_owned());
        let mut action = AiAgentToolAction::new("GetTemperature", "Gets the temperature in a city");
        action.parameters_sample_object = Some(r#"{"City":"the city name"}"#.to_owned());
        agent.actions = vec![action];
        agent
    }

    async fn create_agent(store: &DocumentStore, agent: AiAgentConfiguration) -> BoxResult<String> {
        let created = store.ai().create_agent(agent).await?;
        Ok(created.identifier.expect("an agent identifier"))
    }

    /// The chunks a streamed turn passed to its callback.
    type Chunks = Arc<Mutex<Vec<String>>>;

    /// A chunk callback for [`RunConversationOperation::stream`] that keeps the chunks.
    fn chunk_collector() -> (
        Chunks,
        impl FnMut(String) -> std::future::Ready<Result<(), Infallible>> + Send + 'static,
    ) {
        let chunks = Chunks::default();
        let kept = Arc::clone(&chunks);
        (chunks, move |chunk: String| {
            kept.lock().unwrap().push(chunk);
            std::future::ready(Ok(()))
        })
    }

    fn chunks(chunks: &Chunks) -> Vec<String> {
        chunks.lock().unwrap().clone()
    }

    /// Writes a turn's request and the server's response (`turn_<n>.*`).
    fn record_turn<R>(recorder: &Recorder, n: usize, sent: &Sent<R>) {
        record_turn_request(recorder, n, sent, None);
    }

    /// The same for a turn with attachments: `multipart` is the turn as a local socket
    /// received it, with plain JSON parts (its body is streamed, so `sent` doesn't have it).
    fn record_multipart_turn<R>(
        recorder: &Recorder,
        n: usize,
        sent: &Sent<R>,
        multipart: &WireRequest,
    ) {
        record_turn_request(recorder, n, sent, Some(multipart));
    }

    fn record_turn_request<R>(
        recorder: &Recorder,
        n: usize,
        sent: &Sent<R>,
        multipart: Option<&WireRequest>,
    ) {
        let request = &sent.request;
        let mut json = json!({ "method": request.method, "path": request.path });
        match multipart {
            Some(multipart) => {
                let content_type = multipart.content_type().expect("a content type");
                let boundary = multipart_boundary(content_type).expect("a boundary");
                let parts = parse_multipart(&multipart.body, boundary);
                json["content_type"] = json!(content_type);
                json["body"] = serde_json::from_slice(&parts[0].body).expect("the turn's JSON");
                json["attachment_commands"] =
                    serde_json::from_slice(&parts[1].body).expect("the attachment commands");
                recorder.bytes(&format!("turn_{n}.request.multipart"), &multipart.body);
            }
            None => json["body"] = request.json_body(),
        }
        recorder.json(&format!("turn_{n}.request.json"), &json);
        if let Some(response) = &sent.response {
            let extension = if request.path.contains("&streaming=true") {
                "ndjson"
            } else {
                "json"
            };
            recorder.bytes(&format!("turn_{n}.response.{extension}"), response);
        }
    }

    /// Writes the messages at each detail level (`messages_<level>.json`) and their requests
    /// (`requests.json`).
    fn record_messages(
        recorder: &Recorder,
        pages: &[(
            AiConversationDetailLevel,
            &Sent<Option<AiConversationMessagesResult>>,
        )],
    ) {
        let mut requests = Vec::new();
        for (level, sent) in pages {
            if let Some(response) = &sent.response {
                let file = format!("messages_{}.json", level.as_str().to_lowercase());
                recorder.bytes(&file, response);
            }
            requests.push(json!({ "method": sent.request.method, "path": sent.request.path }));
        }
        recorder.json("requests.json", &Value::Array(requests));
    }

    /// The usage the fake model reports, `calls` times over, as the server sums it.
    fn usage(calls: i64) -> AiUsage {
        let mut usage = AiUsage::default();
        usage.prompt_tokens = 21 * calls;
        usage.completion_tokens = 8 * calls;
        usage.total_tokens = 29 * calls;
        usage.cached_tokens = 3 * calls;
        usage
    }

    fn text_message(role: &str, text: &str) -> Value {
        json!({ "role": role, "content": [{ "type": "text", "text": text }] })
    }

    /// The path of a turn, as the client sends it: the query string of C#'s
    /// `RunConversationOperation`, then the empty `raft-request-id` of a Raft command whose
    /// conversation id doesn't end with `|`.
    fn turn_path(query: &str) -> String {
        format!("/databases/{{database}}/ai/agent?{query}&raft-request-id=")
    }

    /// The body of a turn with one prompt and nothing else, as C# sends it.
    fn prompt_body(prompt: &str) -> Value {
        json!({
            "ActionResponses": [],
            "ArtificialActions": [],
            "CreationOptions": serde_json::from_str::<Value>(DEFAULT_CREATION_OPTIONS).unwrap(),
            "UserPrompt": [{ "type": "text", "text": prompt }]
        })
    }

    /// (a) The model answers with JSON; the server returns it as the turn's `Response`.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn plain_answer() -> TestResult {
        let recorder = Recorder::new(AREA, "plain_answer");
        let s = setup().await?;
        let agent_id = create_agent(&s.store, weather_agent()).await?;
        s.model
            .reply(Reply::json(&json!({ "Answer": "Sunny, 21 degrees." })));

        let turn = RunConversationOperation::<Answer>::new(&agent_id, "chats/")?
            .user_prompt(["What is the weather in Paris?"]);
        let sent = s.turn(turn).await;
        record_turn(&recorder, 1, &sent);
        recorder.json("model_exchanges.json", &s.model.transcript());

        // The request on the wire.
        assert_eq!(sent.request.method, "POST");
        assert_eq!(
            sent.request.path,
            turn_path("conversationId=chats%2F&agentId=weather&cancelPendingActionTools=False")
        );
        assert_eq!(sent.request.content_type, None);
        assert_eq!(
            sent.request.json_body(),
            prompt_body("What is the weather in Paris?")
        );

        // The server's answer: a new conversation document and the model's JSON.
        let result = sent.result?;
        let conversation_id = result.conversation_id.as_deref().unwrap_or_default();
        assert!(conversation_id.starts_with("chats/"), "{conversation_id}");
        assert!(result.change_vector.is_some());
        assert_eq!(result.response, answer("Sunny, 21 degrees."));
        assert!(result.action_requests.is_empty());
        assert_eq!(result.status(), AiConversationResult::Done);
        assert_eq!(result.usage, Some(usage(1)));
        assert_eq!(result.total_usage, Some(usage(1)));
        assert!(result.elapsed > Duration::ZERO);

        // What the server sent the model.
        let exchanges = s.model.exchanges();
        assert_eq!(exchanges.len(), 1);
        assert_eq!(s.model.remaining_replies(), 0);
        let request = &exchanges[0].request;
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/v1/chat/completions");
        let authorization = format!("Bearer {FAKE_API_KEY}");
        assert_eq!(
            request.header("authorization"),
            Some(authorization.as_str())
        );
        let call = request.json().expect("a JSON body");
        assert_eq!(call["model"], FAKE_MODEL_NAME);
        assert_eq!(call.get("stream"), None);
        assert_eq!(call["tools"][0]["function"]["name"], "GetTemperature");
        assert_eq!(
            call["messages"],
            json!([
                { "role": "system", "content": SYSTEM_PROMPT },
                text_message("user", "What is the weather in Paris?")
            ])
        );
        let format = &call["response_format"];
        assert_eq!(format["type"], "json_schema");
        assert_eq!(format["json_schema"]["strict"], true);
        assert_eq!(
            format["json_schema"]["schema"],
            json!({
                "type": "object",
                "properties": { "Answer": { "type": "string", "description": "the answer" } },
                "required": ["Answer"],
                "additionalProperties": false
            })
        );
        Ok(())
    }

    /// The two turns of an action: the model calls `GetTemperature`, the server asks the
    /// client, the client answers, the model answers.
    struct RoundTrip {
        pending: Sent<ConversationResult<Answer>>,
        done: Sent<ConversationResult<Answer>>,
    }

    async fn action_round_trip(s: &Setup, agent_id: &str) -> BoxResult<RoundTrip> {
        s.model.reply(Reply::tool_call(
            "call_temperature_1",
            "GetTemperature",
            &json!({ "City": "Paris" }),
        ));
        let first = RunConversationOperation::<Answer>::new(agent_id, "chats/")?
            .user_prompt(["How warm is it in Paris?"]);
        let pending = s.turn(first).await;
        let result = pending.result.as_ref().map_err(ToString::to_string)?;

        s.model.reply(Reply::json(
            &json!({ "Answer": "It is 21 degrees in Paris." }),
        ));
        let responses = result
            .action_requests
            .iter()
            .map(|request| AiAgentActionResponse::new(&request.tool_id, "21 degrees Celsius"));
        let mut second = RunConversationOperation::<Answer>::new(
            agent_id,
            result.conversation_id.clone().expect("a conversation id"),
        )?
        .action_responses(responses);
        if let Some(change_vector) = &result.change_vector {
            second = second.change_vector(change_vector);
        }
        let done = s.turn(second).await;
        Ok(RoundTrip { pending, done })
    }

    /// (b) The model calls one of the agent's actions; the server returns an action request,
    /// the client sends the action's response, and the model's final answer comes back.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn action_round_trip_returns_the_final_answer() -> TestResult {
        let recorder = Recorder::new(AREA, "action_round_trip");
        let s = setup().await?;
        let agent_id = create_agent(&s.store, weather_agent()).await?;
        let RoundTrip { pending, done } = action_round_trip(&s, &agent_id).await?;
        record_turn(&recorder, 1, &pending);
        record_turn(&recorder, 2, &done);
        recorder.json("model_exchanges.json", &s.model.transcript());

        // First turn: no answer yet, one action request.
        let pending_result = pending.result?;
        assert_eq!(pending_result.response, None);
        assert_eq!(
            pending_result.status(),
            AiConversationResult::ActionRequired
        );
        assert_eq!(pending_result.action_requests.len(), 1);
        let request = &pending_result.action_requests[0];
        assert_eq!(request.name, "GetTemperature");
        assert_eq!(request.tool_id, "call_temperature_1");
        assert_eq!(request.arguments, r#"{"City":"Paris"}"#);
        assert_eq!(request.request_type, AiAgentActionRequestType::UserAction);
        assert_eq!(request.sub_conversation_id, None);
        assert_eq!(pending_result.usage, Some(usage(1)));

        // Second turn on the wire: the response, no prompt (an empty list), the change vector.
        let conversation_id = pending_result.conversation_id.clone().unwrap();
        let change_vector = pending_result.change_vector.clone().unwrap();
        assert_eq!(
            done.request.path,
            turn_path(&format!(
                "conversationId={}&agentId=weather&changeVector={}&cancelPendingActionTools=False",
                escape(&conversation_id),
                escape(&change_vector)
            ))
        );
        let body = done.request.json_body();
        assert_eq!(
            body["ActionResponses"],
            json!([{ "ToolId": "call_temperature_1", "Content": "21 degrees Celsius" }])
        );
        assert_eq!(body["UserPrompt"], json!([]));

        // Second turn: the same conversation, a new change vector, the answer.
        let done_result = done.result?;
        assert_eq!(done_result.conversation_id, Some(conversation_id));
        assert_ne!(done_result.change_vector, Some(change_vector));
        assert_eq!(done_result.response, answer("It is 21 degrees in Paris."));
        assert!(done_result.action_requests.is_empty());
        assert_eq!(done_result.status(), AiConversationResult::Done);
        assert_eq!(done_result.usage, Some(usage(1)));
        assert_eq!(done_result.total_usage, Some(usage(2)));

        // The model got the action as a tool, then the client's response as a tool message.
        let calls = s.model.chat_requests();
        assert_eq!(calls.len(), 2);
        assert_eq!(s.model.remaining_replies(), 0);
        assert_eq!(
            calls[0]["tools"],
            json!([{
                "type": "function",
                "function": {
                    "name": "GetTemperature",
                    "description": "Gets the temperature in a city",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "City": { "type": "string", "description": "the city name" }
                        },
                        "required": ["City"],
                        "additionalProperties": false
                    }
                },
                "strict": true
            }])
        );
        let messages = calls[1]["messages"].as_array().expect("messages");
        assert_eq!(messages.len(), 4);
        assert_eq!(messages[2]["role"], "assistant");
        assert_eq!(messages[2]["tool_calls"][0]["id"], "call_temperature_1");
        assert_eq!(
            messages[2]["tool_calls"][0]["function"],
            json!({ "name": "GetTemperature", "arguments": r#"{"City":"Paris"}"# })
        );
        assert_eq!(
            messages[3],
            json!({
                "role": "tool",
                "tool_call_id": "call_temperature_1",
                "content": "21 degrees Celsius"
            })
        );
        Ok(())
    }

    /// `Uri.EscapeDataString`, as the client escapes query values.
    fn escape(value: &str) -> String {
        ravendb_client::util::escape_data_string(value).into_owned()
    }

    /// (c) Streaming: the server asks the model to stream and streams the value of
    /// `streamPropertyPath` to the client, one JSON string per line, then the result.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn streaming_sends_the_property_in_chunks() -> TestResult {
        let recorder = Recorder::new(AREA, "streaming");
        let s = setup().await?;
        let agent_id = create_agent(&s.store, weather_agent()).await?;
        let text = "The weather in Paris is sunny and warm.";
        s.model.reply(Reply::json(&json!({ "Answer": text })));

        let (streamed, on_chunk) = chunk_collector();
        let turn = RunConversationOperation::<Answer>::new(&agent_id, "chats/")?
            .user_prompt(["What is the weather?"])
            .stream("Answer", on_chunk);
        let sent = s.turn(turn).await;
        record_turn(&recorder, 1, &sent);
        recorder.json("model_exchanges.json", &s.model.transcript());

        assert_eq!(
            sent.request.path,
            turn_path(
                "conversationId=chats%2F&agentId=weather&streaming=true&streamPropertyPath=Answer&cancelPendingActionTools=False"
            )
        );
        let result = sent.result?;
        let streamed = chunks(&streamed);
        assert!(streamed.len() > 1, "{streamed:?}");
        assert_eq!(streamed.concat(), text);
        assert_eq!(result.response, answer(text));
        assert_eq!(result.usage, Some(usage(1)));
        if let Some(raw) = &sent.response {
            // Every line but the last is a JSON string; the last is the result.
            let raw = String::from_utf8(raw.to_vec())?;
            let lines: Vec<&str> = raw.split("\r\n").collect();
            assert_eq!(lines.len(), streamed.len() + 1);
            assert!(lines[..lines.len() - 1].iter().all(|l| l.starts_with('"')));
            assert!(lines[lines.len() - 1].starts_with('{'));
        }

        let call = &s.model.chat_requests()[0];
        assert_eq!(call["stream"], true);
        assert_eq!(call["stream_options"], json!({ "include_usage": true }));
        assert_eq!(call["response_format"]["type"], "json_schema");
        Ok(())
    }

    /// (d) The conversation's messages after an action round trip, at each detail level.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn conversation_messages_after_a_turn() -> TestResult {
        let recorder = Recorder::new(AREA, "conversation_messages");
        let s = setup().await?;
        let agent_id = create_agent(&s.store, weather_agent()).await?;
        let RoundTrip { done, .. } = action_round_trip(&s, &agent_id).await?;
        let conversation_id = done.result?.conversation_id.expect("a conversation id");

        let levels = [
            AiConversationDetailLevel::Simple,
            AiConversationDetailLevel::Detailed,
            AiConversationDetailLevel::Full,
        ];
        let mut sent = Vec::new();
        for level in &levels {
            sent.push(s.messages(&conversation_id, level.clone()).await?);
        }
        let pages: Vec<_> = levels.iter().cloned().zip(sent.iter()).collect();
        record_messages(&recorder, &pages);

        let mut by_level = Vec::new();
        for (level, page) in levels.iter().zip(sent) {
            assert_eq!(page.request.method, "GET");
            assert_eq!(
                page.request.path,
                format!(
                    "/databases/{{database}}/ai/agent/conversation/messages?conversationId={}&pageSize=2147483647&detailLevel={level}",
                    escape(&conversation_id)
                )
            );
            by_level.push(page.result?.expect("the conversation's messages"));
        }
        for result in &by_level {
            assert_eq!(result.conversation_id.as_deref(), Some(&*conversation_id));
            assert_eq!(result.agent.as_deref(), Some(&*agent_id));
            assert_eq!(result.total_usage, Some(usage(2)));
            assert!(!result.has_more_messages);
            assert_eq!(result.parameters.as_ref().map(|p| p.len()), Some(0));
            assert!(result.sub_conversation_ids.is_empty());
            assert!(result.attachments.is_empty());
            // Timestamps are unique and increasing; the last is LastMessageAt.
            let times: Vec<_> = result.messages.iter().map(|m| m.timestamp).collect();
            assert!(times.windows(2).all(|w| w[0] < w[1]), "{times:?}");
            assert_eq!(times.last(), Some(&result.last_message_at));
        }
        let roles = |result: &AiConversationMessagesResult| -> Vec<AiMessageRole> {
            result.messages.iter().map(|m| m.role.clone()).collect()
        };
        // Simple: the user's prompt and the final answer.
        let simple = &by_level[0];
        assert_eq!(
            roles(simple),
            [AiMessageRole::User, AiMessageRole::Assistant]
        );
        assert_eq!(
            simple.messages[0].content.as_deref(),
            Some("How warm is it in Paris?")
        );
        assert_eq!(
            simple.messages[1].content.as_deref(),
            Some(r#"{"Answer":"It is 21 degrees in Paris."}"#)
        );
        // Detailed: also the system prompt and the tool call with its result.
        let detailed = &by_level[1];
        assert_eq!(
            roles(detailed),
            [
                AiMessageRole::System,
                AiMessageRole::User,
                AiMessageRole::Assistant,
                AiMessageRole::Assistant
            ]
        );
        assert_eq!(detailed.messages[0].content.as_deref(), Some(SYSTEM_PROMPT));
        let call = &detailed.messages[2];
        assert_eq!(call.content, None);
        assert_eq!(call.tool_calls.len(), 1);
        assert_eq!(call.tool_calls[0].id, "call_temperature_1");
        assert_eq!(call.tool_calls[0].name, "GetTemperature");
        assert_eq!(call.tool_calls[0].arguments, r#"{"City":"Paris"}"#);
        assert_eq!(
            call.tool_calls[0].result.as_deref(),
            Some("21 degrees Celsius")
        );
        assert_eq!(call.tool_calls[0].sub_conversation_id, None);
        assert_eq!(call.usage, Some(usage(1)));
        assert_eq!(roles(&by_level[2]), roles(detailed));

        // A conversation that doesn't exist: 404, which C# returns as null.
        let missing = s
            .messages("chats/missing", AiConversationDetailLevel::Simple)
            .await?;
        assert!(missing.result?.is_none());
        Ok(())
    }

    async fn put_products(store: &DocumentStore) -> ravendb_client::Result<()> {
        let executor = store.request_executor(None)?;
        for (id, name, category) in [
            ("products/1", "Apples", "Fruit"),
            ("products/2", "Carrots", "Vegetable"),
            ("products/3", "Pears", "Fruit"),
        ] {
            let document = json!({
                "Name": name,
                "Category": category,
                "@metadata": { "@collection": "Products" }
            });
            let mut put = PutDocumentCommand::new(id, None, &document)?;
            executor.execute(&mut put, None).await?;
        }
        Ok(())
    }

    fn shop_agent() -> AiAgentConfiguration {
        let mut agent = AiAgentConfiguration::new(
            "Shop",
            CONNECTION_STRING,
            "You answer questions about products.",
        );
        agent.sample_object = Some(SAMPLE_OBJECT.to_owned());
        let mut query = AiAgentToolQuery::new(
            "ProductsByCategory",
            "Finds the products in a category",
            "from Products where Category = $category select Name",
        );
        query.parameters_sample_object = Some(r#"{"category":"the category"}"#.to_owned());
        agent.queries = vec![query];
        agent
    }

    /// (e) A query tool: the server runs the query the model asks for and sends the results
    /// back to the model, within one turn; the client sees only the answer.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn query_tools_run_on_the_server() -> TestResult {
        let recorder = Recorder::new(AREA, "query_tool");
        let s = setup().await?;
        put_products(&s.store).await?;
        let agent_id = create_agent(&s.store, shop_agent()).await?;
        s.model.reply(Reply::tool_call(
            "call_query_1",
            "ProductsByCategory",
            &json!({ "category": "Fruit" }),
        ));
        s.model
            .reply(Reply::json(&json!({ "Answer": "Apples and Pears" })));

        let turn = RunConversationOperation::<Answer>::new(&agent_id, "chats/")?
            .user_prompt(["Which fruit do you sell?"]);
        let sent = s.turn(turn).await;
        record_turn(&recorder, 1, &sent);
        recorder.json("model_exchanges.json", &s.model.transcript());

        let result = sent.result?;
        assert_eq!(result.response, answer("Apples and Pears"));
        assert!(result.action_requests.is_empty());
        assert_eq!(result.usage, Some(usage(1)));
        assert_eq!(result.total_usage, Some(usage(2)));
        let calls = s.model.chat_requests();
        assert_eq!(calls.len(), 2);
        assert_eq!(s.model.remaining_replies(), 0);
        assert_eq!(
            calls[0]["tools"][0]["function"]["name"],
            "ProductsByCategory"
        );
        let tool_message = &calls[1]["messages"][3];
        assert_eq!(tool_message["role"], "tool");
        assert_eq!(tool_message["tool_call_id"], "call_query_1");
        let results: Value =
            serde_json::from_str(tool_message["content"].as_str().expect("the query results"))?;
        let names: Vec<&str> = results
            .as_array()
            .expect("an array of results")
            .iter()
            .filter_map(|r| r["Name"].as_str())
            .collect();
        assert_eq!(names, ["Apples", "Pears"]);
        assert_eq!(results[0]["@metadata"]["@id"], "products/1");
        Ok(())
    }

    /// (e) The same with streaming: the model streams its tool call too.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn query_tools_with_streaming() -> TestResult {
        let recorder = Recorder::new(AREA, "query_tool_streaming");
        let s = setup().await?;
        put_products(&s.store).await?;
        let agent_id = create_agent(&s.store, shop_agent()).await?;
        s.model.reply(Reply::tool_call(
            "call_query_2",
            "ProductsByCategory",
            &json!({ "category": "Vegetable" }),
        ));
        s.model.reply(Reply::json(
            &json!({ "Answer": "Carrots are the only vegetable." }),
        ));

        let (streamed, on_chunk) = chunk_collector();
        let turn = RunConversationOperation::<Answer>::new(&agent_id, "chats/")?
            .user_prompt(["Which vegetables do you sell?"])
            .stream("Answer", on_chunk);
        let sent = s.turn(turn).await;
        record_turn(&recorder, 1, &sent);
        recorder.json("model_exchanges.json", &s.model.transcript());

        let result = sent.result?;
        assert_eq!(
            chunks(&streamed).concat(),
            "Carrots are the only vegetable."
        );
        assert_eq!(result.response, answer("Carrots are the only vegetable."));
        assert_eq!(result.total_usage, Some(usage(2)));
        let calls = s.model.chat_requests();
        assert_eq!(calls.len(), 2);
        assert_eq!(s.model.remaining_replies(), 0);
        assert!(calls.iter().all(|c| c["stream"] == true));
        let tool_message = &calls[1]["messages"][3];
        assert_eq!(tool_message["tool_call_id"], "call_query_2");
        assert!(
            tool_message["content"]
                .as_str()
                .is_some_and(|c| c.contains("Carrots")),
            "{tool_message}"
        );
        Ok(())
    }

    /// A 1x1 PNG.
    const PNG: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    const NOTES: &[u8] = b"Rain is expected at noon.";

    /// (e) Attachments: a multipart turn stores them on the conversation and the server sends
    /// them to the model, text as a text part and images as a data URL.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn attachments_reach_the_model() -> TestResult {
        let recorder = Recorder::new(AREA, "attachments");
        let s = setup().await?;
        let agent_id = create_agent(&s.store, weather_agent()).await?;
        s.model
            .reply(Reply::json(&json!({ "Answer": "Take an umbrella." })));

        // C#'s AiConversation.AddAttachment: a PUT on the conversation document, "__this__".
        // The second attachment comes from a stream, which is read while the turn is sent.
        let turn = || -> ravendb_client::Result<RunConversationOperation<Answer>> {
            let commands: Vec<Box<dyn CommandData>> = vec![
                Box::new(PutAttachmentCommandData::new(
                    "__this__",
                    "notes.txt",
                    NOTES,
                    Some("text/plain"),
                    None,
                )?),
                Box::new(PutAttachmentCommandData::new(
                    "__this__",
                    "dot.png",
                    ravendb_client::http::StreamBody::from_reader(PNG),
                    Some("image/png"),
                    None,
                )?),
            ];
            Ok(
                RunConversationOperation::<Answer>::new(&agent_id, "chats/")?
                    .user_prompt(["Read my notes."])
                    .attachment_commands(commands),
            )
        };
        // The turn's body is streamed, so the request executor's event can't show it. The
        // same turn goes to a local socket first, with plain JSON parts: that is what the
        // fixture keeps. The server then gets the turn with the store's conventions, which
        // compress the JSON parts.
        let plain = DocumentConventions::builder()
            .use_http_compression(false)
            .build()?;
        let on_the_wire = wire::send(&mut turn()?.get_command(&plain)?, &plain, "{}").await;
        let sent = s.turn(turn()?).await;
        record_multipart_turn(&recorder, 1, &sent, &on_the_wire);
        recorder.json("model_exchanges.json", &s.model.transcript());

        // On the wire: the turn's JSON, the commands, then each attachment, read by position.
        assert_eq!(
            sent.request.path,
            turn_path("conversationId=chats%2F&agentId=weather&cancelPendingActionTools=False")
        );
        let boundary = sent.request.multipart_boundary().expect("a multipart turn");
        assert_eq!(
            sent.request.content_type.as_deref(),
            Some(&*format!("multipart/mixed; boundary=\"{boundary}\""))
        );
        assert_eq!(on_the_wire.headers["transfer-encoding"], "chunked");
        let boundary = multipart_boundary(on_the_wire.content_type().expect("a content type"))
            .expect("a boundary");
        let parts = parse_multipart(&on_the_wire.body, boundary);
        assert_eq!(parts.len(), 4);
        assert!(parts[0].headers.is_empty() && parts[1].headers.is_empty());
        assert_eq!(
            serde_json::from_slice::<Value>(&parts[0].body)?,
            prompt_body("Read my notes.")
        );
        let put = |name: &str, content_type: &str| {
            json!({
                "Id": "__this__", "Name": name, "ContentType": content_type,
                "ChangeVector": null, "Type": "AttachmentPUT", "FromEtl": false,
                "RemoteParameters": null, "Hash": null
            })
        };
        assert_eq!(
            serde_json::from_slice::<Value>(&parts[1].body)?,
            json!({ "Commands": [put("notes.txt", "text/plain"), put("dot.png", "image/png")] })
        );
        for (part, content) in parts[2..].iter().zip([NOTES, PNG]) {
            assert_eq!(
                part.headers,
                [("Command-Type".to_owned(), "AttachmentStream".to_owned())]
            );
            assert_eq!(part.body, content);
        }

        let result = sent.result?;
        assert_eq!(result.response, answer("Take an umbrella."));
        let call = &s.model.chat_requests()[0];
        let messages_sent = call["messages"].as_array().expect("messages");
        assert_eq!(messages_sent.len(), 3);
        assert_eq!(
            messages_sent[2],
            json!({
                "role": "user",
                "content": [
                    { "type": "text", "text": "Rain is expected at noon." },
                    { "type": "image_url", "image_url": {
                        "url": "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGMAAQAABQABDQottAAAAABJRU5ErkJggg=="
                    } }
                ]
            })
        );

        let conversation_id = result.conversation_id.expect("a conversation id");
        let page = s
            .messages(&conversation_id, AiConversationDetailLevel::Full)
            .await?;
        record_messages(&recorder, &[(AiConversationDetailLevel::Full, &page)]);
        let page = page.result?.expect("the conversation's messages");
        let mut attachments = page.attachments.clone();
        attachments.sort_unstable();
        assert_eq!(attachments, ["dot.png", "notes.txt"]);
        let with_attachments: Vec<_> = page
            .messages
            .iter()
            .filter(|m| !m.attachments.is_empty())
            .collect();
        assert_eq!(with_attachments.len(), 1);
        assert_eq!(with_attachments[0].role, AiMessageRole::User);
        assert_eq!(with_attachments[0].content, None);
        assert_eq!(with_attachments[0].attachments, ["notes.txt", "dot.png"]);
        Ok(())
    }

    /// Plain-text answers (`OutputOptions.NoSchema`, what C# sends for a `string` answer):
    /// no JSON schema for the model and a string `Response`, also streamed with an empty
    /// property path.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn plain_text_answers() -> TestResult {
        let recorder = Recorder::new(AREA, "plain_text");
        let s = setup().await?;
        let agent_id = create_agent(&s.store, weather_agent()).await?;
        s.model.reply(Reply::content("Sunny all day."));
        s.model.reply(Reply::content("Still sunny tomorrow."));

        let first = RunConversationOperation::<String>::new(&agent_id, "chats/")?
            .user_prompt(["Answer in plain text."])
            .output_options(AiOutputOptions::no_schema());
        let sent_first = s.turn(first).await;
        assert_eq!(
            sent_first.request.json_body()["OutputOptions"],
            json!({ "NoSchema": true })
        );
        let result = sent_first.result.as_ref().map_err(ToString::to_string)?;
        assert_eq!(result.response.as_deref(), Some("Sunny all day."));

        let (streamed, on_chunk) = chunk_collector();
        let mut second = RunConversationOperation::<String>::new(
            &agent_id,
            result.conversation_id.clone().expect("a conversation id"),
        )?
        .user_prompt(["And tomorrow?"])
        .output_options(AiOutputOptions::no_schema())
        .stream("", on_chunk);
        if let Some(change_vector) = &result.change_vector {
            second = second.change_vector(change_vector);
        }
        let sent_second = s.turn(second).await;
        record_turn(&recorder, 1, &sent_first);
        record_turn(&recorder, 2, &sent_second);
        recorder.json("model_exchanges.json", &s.model.transcript());

        assert!(
            sent_second
                .request
                .path
                .contains("&streaming=true&streamPropertyPath=&cancelPendingActionTools=False"),
            "{}",
            sent_second.request.path
        );
        let streamed_result = sent_second.result?;
        assert_eq!(chunks(&streamed).concat(), "Still sunny tomorrow.");
        assert_eq!(
            streamed_result.response.as_deref(),
            Some("Still sunny tomorrow.")
        );
        let calls = s.model.chat_requests();
        assert_eq!(calls[0].get("response_format"), None);
        assert_eq!(calls[1].get("response_format"), None);
        assert_eq!(calls[1]["stream"], true);
        assert_eq!(
            calls[1]["messages"][2],
            json!({
                "role": "assistant",
                "content": "Sunny all day.",
                "refusal": null,
                "annotations": []
            })
        );
        Ok(())
    }

    /// Errors: the model's error, a stale change vector, and an error after streaming started
    /// (written into the stream with status 200, as the standard error object).
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn errors_reach_the_client() -> TestResult {
        let recorder = Recorder::new(AREA, "stream_error_after_start");
        let s = setup().await?;
        let agent_id = create_agent(&s.store, weather_agent()).await?;

        // The model fails: an AiException (the server doesn't retry a 400).
        s.model
            .reply(Reply::error(400, "the fake model refuses this request"));
        let turn = RunConversationOperation::<Answer>::new(&agent_id, "chats/")?
            .user_prompt(["Fail, please."]);
        let sent = s.turn(turn).await;
        let error = expect_error(&sent);
        assert!(matches!(error, Error::Ai { .. }), "{error:?}");
        assert!(
            error
                .to_string()
                .contains("the fake model refuses this request"),
            "{error}"
        );
        assert_eq!(s.model.exchanges().len(), 1);

        // A stale change vector: a ConcurrencyException, and the model isn't called.
        s.model.reply(Reply::json(&json!({ "Answer": "Fine." })));
        let turn =
            RunConversationOperation::<Answer>::new(&agent_id, "chats/")?.user_prompt(["Hello."]);
        let done = s.turn(turn).await.result?;
        let conversation_id = done.conversation_id.clone().expect("a conversation id");
        let stale = RunConversationOperation::<Answer>::new(&agent_id, &conversation_id)?
            .user_prompt(["Again."])
            .change_vector("A:1-AAAAAAAAAAAAAAAAAAAAAA");
        let sent = s.turn(stale).await;
        match expect_error(&sent) {
            Error::Concurrency {
                id,
                actual_change_vector,
                ..
            } => {
                assert_eq!(id.as_deref(), Some(&*conversation_id));
                assert_eq!(actual_change_vector, &done.change_vector);
            }
            other => panic!("expected a concurrency error: {other:?}"),
        }
        assert_eq!(s.model.chat_requests().len(), 2);

        // The model's stream ends without a complete JSON answer, after some of the answer
        // was streamed: the error comes as the stream's last line, and the turn fails with it.
        s.model.clear_exchanges();
        let chunk = |delta: Value, finish_reason: Value| {
            json!({
                "id": "chatcmpl-broken",
                "object": "chat.completion.chunk",
                "created": 1_765_000_000,
                "model": FAKE_MODEL_NAME,
                "choices": [{ "index": 0, "delta": delta, "finish_reason": finish_reason }]
            })
        };
        s.model.reply(Reply::event_stream(&[
            chunk(json!({ "role": "assistant", "content": "" }), Value::Null),
            chunk(json!({ "content": r#"{"Answer":"Partial"# }), Value::Null),
            chunk(json!({ "content": " answer" }), Value::Null),
            chunk(json!({}), json!("stop")),
        ]));
        let (streamed, on_chunk) = chunk_collector();
        let turn = RunConversationOperation::<Answer>::new(&agent_id, "chats/")?
            .user_prompt(["Break mid-stream."])
            .stream("Answer", on_chunk);
        let sent = s.turn(turn).await;
        record_turn(&recorder, 1, &sent);
        recorder.json("model_exchanges.json", &s.model.transcript());
        assert_eq!(chunks(&streamed), ["Partial", " answer"]);
        let error = expect_error(&sent);
        let Error::Ai { message, .. } = error else {
            panic!("expected an AI error: {error:?}");
        };
        assert!(
            message.contains("did not form a complete JSON object"),
            "{message}"
        );
        assert!(
            message.contains("/ai/agent?") && message.ends_with("responded with status code: OK."),
            "{message}"
        );
        Ok(())
    }

    /// The conversation's creation options: its parameters (the model sees only those it may;
    /// the messages list them all, by name), its expiration and its tool-call limit.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn creation_options_reach_the_server() -> TestResult {
        let recorder = Recorder::new(AREA, "creation_options");
        let s = setup().await?;
        let mut agent = weather_agent();
        agent.parameters = vec![
            AiAgentParameter::with_description("city", "the user's city"),
            AiAgentParameter::with_description("user", "the user's id"),
        ];
        let agent_id = create_agent(&s.store, agent).await?;
        s.model
            .reply(Reply::json(&json!({ "Answer": "Sunny in Paris." })));

        let options = AiConversationCreationOptions::new()
            .add_parameter("city", "Paris")?
            .add_parameter_with_options(
                "user",
                "users/1-A",
                AiConversationParameterOptions::new().send_to_model(false),
            )?
            .expiration_in_sec(3600)
            .max_model_iterations_per_call(3);
        let turn = RunConversationOperation::<Answer>::new(&agent_id, "chats/")?
            .user_prompt(["What is the weather here?"])
            .creation_options(options);
        let sent = s.turn(turn).await;
        record_turn(&recorder, 1, &sent);
        recorder.json("model_exchanges.json", &s.model.transcript());

        assert_eq!(
            sent.request.json_body()["CreationOptions"],
            json!({
                "ExpirationInSec": 3600,
                "MaxModelIterationsPerCall": 3,
                "Parameters": {
                    "city": { "Value": "Paris", "SendToModel": true },
                    "user": { "Value": "users/1-A", "SendToModel": false }
                }
            })
        );
        let result = sent.result?;
        assert_eq!(result.response, answer("Sunny in Paris."));

        // The model gets the parameter it may see, after the system prompt.
        let call = &s.model.chat_requests()[0];
        assert_eq!(
            call["messages"][1],
            json!({ "role": "user", "content": "AI Agent Parameters:\ncity = Paris\n" })
        );
        assert!(!call.to_string().contains("users/1-A"), "{call}");

        // The messages: every parameter, by name, with its value.
        let conversation_id = result.conversation_id.expect("a conversation id");
        let page = s
            .messages(&conversation_id, AiConversationDetailLevel::Full)
            .await?;
        record_messages(&recorder, &[(AiConversationDetailLevel::Full, &page)]);
        let page = page.result?.expect("the conversation's messages");
        let parameters = page.parameters.expect("the parameters");
        assert_eq!(
            parameters.into_iter().collect::<Vec<_>>(),
            [
                ("city".to_owned(), json!("Paris")),
                ("user".to_owned(), json!("users/1-A"))
            ]
        );
        assert_eq!(
            page.messages[1].content.as_deref(),
            Some("AI Agent Parameters:\ncity = Paris\n")
        );
        Ok(())
    }

    /// A turn's answer as the sample object of `output_options_override_the_agent_schema`.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Forecast {
        summary: String,
        score: i64,
    }

    /// An explicit schema for [`Forecast`], in the form the server sends the model.
    const FORECAST_SCHEMA: &str = r#"{"name":"forecast","strict":true,"schema":{"type":"object","properties":{"Summary":{"type":"string"},"Score":{"type":"integer"}},"required":["Summary","Score"],"additionalProperties":false}}"#;

    /// Output options override the agent's schema for one turn: a sample object (sent as a
    /// JSON string), an explicit schema, and empty options (`{}`, the agent's schema again),
    /// the last one with `debug=True`, which changes nothing in the result.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn output_options_override_the_agent_schema() -> TestResult {
        let recorder = Recorder::new(AREA, "output_options");
        let s = setup().await?;
        let agent_id = create_agent(&s.store, weather_agent()).await?;
        s.model
            .reply(Reply::json(
                &json!({ "Summary": "Rain later.", "Score": 3 }),
            ))
            .reply(Reply::json(&json!({ "Summary": "Dry.", "Score": 8 })))
            .reply(Reply::json(&json!({ "Answer": "Back to answers." })));

        let sample = Forecast {
            summary: "a short summary".to_owned(),
            score: 5,
        };
        let first = RunConversationOperation::<Forecast>::new(&agent_id, "chats/")?
            .user_prompt(["Summarize the forecast."])
            .output_options(AiOutputOptions::with_sample_object(&sample)?);
        let sent_first = s.turn(first).await;
        let first_result = sent_first.result.as_ref().map_err(ToString::to_string)?;
        let conversation_id = first_result.conversation_id.clone().unwrap();

        let second = RunConversationOperation::<Forecast>::new(&agent_id, &conversation_id)?
            .user_prompt(["And tomorrow?"])
            .output_options(AiOutputOptions::with_output_schema(FORECAST_SCHEMA)?)
            .change_vector(first_result.change_vector.clone().unwrap());
        let sent_second = s.turn(second).await;
        let second_result = sent_second.result.as_ref().map_err(ToString::to_string)?;

        let third = RunConversationOperation::<Answer>::new(&agent_id, &conversation_id)?
            .user_prompt(["Just answer."])
            .output_options(AiOutputOptions::new())
            .debug(true)
            .change_vector(second_result.change_vector.clone().unwrap());
        let sent_third = s.turn(third).await;
        record_turn(&recorder, 1, &sent_first);
        record_turn(&recorder, 2, &sent_second);
        record_turn(&recorder, 3, &sent_third);
        recorder.json("model_exchanges.json", &s.model.transcript());

        // On the wire: C#'s AiOutputOptions.ToJson.
        assert_eq!(
            sent_first.request.json_body()["OutputOptions"],
            json!({ "SampleObject": r#"{"Summary":"a short summary","Score":5}"# })
        );
        assert_eq!(
            sent_second.request.json_body()["OutputOptions"],
            json!({ "OutputSchema": FORECAST_SCHEMA })
        );
        assert_eq!(sent_third.request.json_body()["OutputOptions"], json!({}));
        assert!(
            sent_third
                .request
                .path
                .contains("&debug=True&cancelPendingActionTools=False&raft-request-id="),
            "{}",
            sent_third.request.path
        );

        // The answers, each in its turn's shape.
        assert_eq!(
            first_result.response,
            Some(Forecast {
                summary: "Rain later.".to_owned(),
                score: 3
            })
        );
        assert_eq!(
            second_result.response,
            Some(Forecast {
                summary: "Dry.".to_owned(),
                score: 8
            })
        );
        let third_result = sent_third.result?;
        assert_eq!(third_result.response, answer("Back to answers."));
        assert_eq!(third_result.total_usage, Some(usage(3)));

        // The schema the model got each time.
        let schemas: Vec<Value> = s
            .model
            .chat_requests()
            .iter()
            .map(|call| call["response_format"]["json_schema"].clone())
            .collect();
        let forecast = |summary: Value| {
            json!({
                "type": "object",
                "properties": { "Summary": summary, "Score": { "type": "integer" } },
                "required": ["Summary", "Score"],
                "additionalProperties": false
            })
        };
        assert_eq!(
            schemas[0]["schema"],
            forecast(json!({ "type": "string", "description": "a short summary" }))
        );
        assert_eq!(schemas[1]["name"], "forecast");
        assert_eq!(schemas[1]["schema"], forecast(json!({ "type": "string" })));
        assert_eq!(
            schemas[2]["schema"]["properties"],
            json!({ "Answer": { "type": "string", "description": "the answer" } })
        );
        Ok(())
    }

    /// `cancelPendingActionTools=True`: a new prompt instead of the responses the model waits
    /// for; the server answers the pending call itself.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn pending_actions_can_be_canceled() -> TestResult {
        let recorder = Recorder::new(AREA, "cancel_pending_actions");
        let s = setup().await?;
        let agent_id = create_agent(&s.store, weather_agent()).await?;
        s.model
            .reply(Reply::tool_call(
                "call_temperature_1",
                "GetTemperature",
                &json!({ "City": "Paris" }),
            ))
            .reply(Reply::json(&json!({ "Answer": "Never mind then." })));
        let first = RunConversationOperation::<Answer>::new(&agent_id, "chats/")?
            .user_prompt(["How warm is it in Paris?"]);
        let sent_first = s.turn(first).await;
        let pending = sent_first.result.as_ref().map_err(ToString::to_string)?;
        assert_eq!(pending.status(), AiConversationResult::ActionRequired);
        let conversation_id = pending.conversation_id.clone().unwrap();

        let second = RunConversationOperation::<Answer>::new(&agent_id, &conversation_id)?
            .user_prompt(["Never mind."])
            .cancel_pending_action_tools(true)
            .change_vector(pending.change_vector.clone().unwrap());
        let sent_second = s.turn(second).await;
        let page = s
            .messages(&conversation_id, AiConversationDetailLevel::Detailed)
            .await?;
        record_turn(&recorder, 1, &sent_first);
        record_turn(&recorder, 2, &sent_second);
        record_messages(&recorder, &[(AiConversationDetailLevel::Detailed, &page)]);
        recorder.json("model_exchanges.json", &s.model.transcript());

        assert!(
            sent_second
                .request
                .path
                .ends_with("&cancelPendingActionTools=True&raft-request-id="),
            "{}",
            sent_second.request.path
        );
        let result = sent_second.result?;
        assert_eq!(result.response, answer("Never mind then."));
        assert_eq!(result.status(), AiConversationResult::Done);

        // The model got the canceled call answered, then the new prompt.
        let messages = s.model.chat_requests()[1]["messages"].clone();
        assert_eq!(
            messages[3],
            json!({
                "role": "tool",
                "tool_call_id": "call_temperature_1",
                "content": "This action was canceled by the user"
            })
        );
        assert_eq!(messages[4], text_message("user", "Never mind."));

        // The messages show the canceled call with that result.
        let page = page.result?.expect("the conversation's messages");
        let call = page
            .messages
            .iter()
            .find(|m| !m.tool_calls.is_empty())
            .expect("the tool call");
        assert_eq!(
            call.tool_calls[0].result.as_deref(),
            Some("This action was canceled by the user")
        );
        Ok(())
    }
}
