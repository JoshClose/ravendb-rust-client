//! AI agent conversations end to end (7.2): real conversation turns through a live server
//! that calls a fake model instead of a real provider.
//!
//! The model is `support::fake_model::FakeModel`, an OpenAI-compatible chat completions
//! server in this process; the server reaches it at `http://host.docker.internal:<port>/v1`
//! (`RAVENDB_TEST_MODEL_HOST` overrides the host). No API key is involved. Until the client has
//! `RunConversationOperation` and `GetConversationMessagesOperation`, the turns run through raw
//! commands that send the same requests (`support::conversations`).
//!
//! Written from the behavior of the C# client's `RunConversationOperation`,
//! `GetConversationMessagesOperation` and `AiConversation` at 7.2.11 and of the server; the
//! reference clients have no server tests for conversations (theirs need a real model).
//!
//! AI agents need a licensed server (`LicenseLimitException` otherwise), so the server tests
//! are behind the test-only `licensed-tests` feature. The fake model's own tests need no server.
//!
//! With `RAVENDB_RECORD_FIXTURES=1`, the server tests rewrite the transcripts in
//! `tests/fixtures/ai_conversations/` (see the README there).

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
    use super::support::conversations::{
        ConversationResponse, ConversationTurn, GetConversationMessagesCommand, MULTIPART_BOUNDARY,
        RunConversationCommand,
    };
    use super::support::fake_model::{FAKE_API_KEY, FAKE_MODEL_NAME, FakeModel, Reply};
    use super::support::fixtures::Recorder;
    use ravendb_client::documents::commands::PutDocumentCommand;
    use ravendb_client::documents::operations::ai::agents::{
        AiAgentConfiguration, AiAgentToolAction, AiAgentToolQuery,
    };
    use ravendb_client::prelude::*;
    use ravendb_test_driver::TestDatabase;
    use serde_json::{Value, json};

    type BoxResult<T> = std::result::Result<T, Box<dyn std::error::Error>>;

    const AREA: &str = "ai_conversations";
    const CONNECTION_STRING: &str = "fake-model";
    const SYSTEM_PROMPT: &str = "You answer questions about the weather.";
    /// The agent's sample object; the server derives the answer's JSON schema from it.
    const SAMPLE_OBJECT: &str = r#"{"Answer":"the answer"}"#;

    /// A fake model, a fresh database and a chat connection string to the model.
    struct Setup {
        model: FakeModel,
        store: DocumentStore,
        /// Dropping it deletes the database.
        _db: TestDatabase,
    }

    async fn setup() -> BoxResult<Setup> {
        let model = FakeModel::start().await?;
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        model
            .put_connection_string(&store, CONNECTION_STRING)
            .await?;
        Ok(Setup {
            model,
            store,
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

    /// Runs a conversation step.
    async fn run(
        store: &DocumentStore,
        turn: &ConversationTurn,
    ) -> ravendb_client::Result<ConversationResponse> {
        let executor = store.request_executor(None)?;
        let mut command = RunConversationCommand::new(turn.clone());
        executor.execute(&mut command, None).await?;
        Ok(command
            .into_result()
            .unwrap_or_else(|e| panic!("reading the conversation response: {e}")))
    }

    /// The messages of a conversation, as received; `None` for a 404.
    async fn messages(
        store: &DocumentStore,
        conversation_id: &str,
        detail_level: &'static str,
    ) -> ravendb_client::Result<Option<Vec<u8>>> {
        let executor = store.request_executor(None)?;
        let mut command = GetConversationMessagesCommand::new(conversation_id, detail_level);
        executor.execute(&mut command, None).await?;
        Ok(command.into_result())
    }

    /// Writes a step's request and the server's response (`turn_<n>.*`). The database name in
    /// the path is written as `{database}`.
    fn record_turn(
        recorder: &Recorder,
        n: usize,
        turn: &ConversationTurn,
        response: &ConversationResponse,
    ) {
        let mut request = json!({
            "method": "POST",
            "path": turn.path_and_query("{database}"),
            "body": turn.body(),
        });
        if !turn.attachments.is_empty() {
            request["content_type"] = json!(format!(
                "multipart/mixed; boundary=\"{MULTIPART_BOUNDARY}\""
            ));
            request["attachment_commands"] = turn.attachment_commands();
            recorder.bytes(
                &format!("turn_{n}.request.multipart"),
                &turn.multipart_body(MULTIPART_BOUNDARY),
            );
        }
        recorder.json(&format!("turn_{n}.request.json"), &request);
        let extension = if turn.stream_property_path.is_some() {
            "ndjson"
        } else {
            "json"
        };
        recorder.bytes(&format!("turn_{n}.response.{extension}"), &response.raw);
    }

    /// The usage the fake model reports, `calls` times over, as the server writes it.
    fn usage(calls: u64) -> Value {
        json!({
            "PromptTokens": 21 * calls,
            "CompletionTokens": 8 * calls,
            "TotalTokens": 29 * calls,
            "CachedTokens": 3 * calls,
            "ReasoningTokens": 0
        })
    }

    fn text_message(role: &str, text: &str) -> Value {
        json!({ "role": role, "content": [{ "type": "text", "text": text }] })
    }

    /// (a) The model answers with JSON; the server returns it as the step's `Response`.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn plain_answer() -> TestResult {
        let recorder = Recorder::new(AREA, "plain_answer");
        let Setup { model, store, _db } = setup().await?;
        let agent_id = create_agent(&store, weather_agent()).await?;
        model.reply(Reply::json(&json!({ "Answer": "Sunny, 21 degrees." })));

        let turn = ConversationTurn::new(&agent_id, "chats/", "What is the weather in Paris?");
        let response = run(&store, &turn).await?;
        record_turn(&recorder, 1, &turn, &response);
        recorder.json("model_exchanges.json", &model.transcript());

        // The server's answer: a new conversation document and the model's JSON.
        assert!(
            response.conversation_id().starts_with("chats/"),
            "{}",
            response.conversation_id()
        );
        assert!(response.change_vector().is_some());
        assert_eq!(
            response.result["Response"],
            json!({ "Answer": "Sunny, 21 degrees." })
        );
        assert!(response.action_requests().is_empty());
        assert_eq!(response.result["Usage"], usage(1));
        assert_eq!(response.result["TotalUsage"], usage(1));
        assert!(response.result["Elapsed"].is_string());

        // What the server sent the model.
        let exchanges = model.exchanges();
        assert_eq!(exchanges.len(), 1);
        assert_eq!(model.remaining_replies(), 0);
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

    /// Runs the two steps of an action: the model calls `GetTemperature`, the server asks the
    /// client, the client answers, the model answers.
    async fn action_round_trip(
        model: &FakeModel,
        store: &DocumentStore,
        agent_id: &str,
        recorder: Option<&Recorder>,
    ) -> BoxResult<(ConversationResponse, ConversationResponse)> {
        model.reply(Reply::tool_call(
            "call_temperature_1",
            "GetTemperature",
            &json!({ "City": "Paris" }),
        ));
        let first = ConversationTurn::new(agent_id, "chats/", "How warm is it in Paris?");
        let pending = run(store, &first).await?;

        model.reply(Reply::json(
            &json!({ "Answer": "It is 21 degrees in Paris." }),
        ));
        let tool_id = pending.action_requests()[0]["ToolId"]
            .as_str()
            .expect("a tool id")
            .to_owned();
        let second = ConversationTurn::action_responses(
            agent_id,
            pending.conversation_id(),
            pending.change_vector(),
            &[(&tool_id, "21 degrees Celsius")],
        );
        let done = run(store, &second).await?;
        if let Some(recorder) = recorder {
            record_turn(recorder, 1, &first, &pending);
            record_turn(recorder, 2, &second, &done);
        }
        Ok((pending, done))
    }

    /// (b) The model calls one of the agent's actions; the server returns an action request,
    /// the client sends the action's response, and the model's final answer comes back.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn action_round_trip_returns_the_final_answer() -> TestResult {
        let recorder = Recorder::new(AREA, "action_round_trip");
        let Setup { model, store, _db } = setup().await?;
        let agent_id = create_agent(&store, weather_agent()).await?;
        let (pending, done) = action_round_trip(&model, &store, &agent_id, Some(&recorder)).await?;
        recorder.json("model_exchanges.json", &model.transcript());

        // First step: no answer yet, one action request.
        assert_eq!(pending.result["Response"], Value::Null);
        assert_eq!(
            pending.action_requests(),
            vec![json!({
                "Name": "GetTemperature",
                "ToolId": "call_temperature_1",
                "Arguments": r#"{"City":"Paris"}"#,
                "Type": "UserAction",
                "SubConversationId": null
            })]
        );
        assert_eq!(pending.result["Usage"], usage(1));

        // Second step: the same conversation, a new change vector, the answer.
        assert_eq!(done.conversation_id(), pending.conversation_id());
        assert_ne!(done.change_vector(), pending.change_vector());
        assert_eq!(
            done.result["Response"],
            json!({ "Answer": "It is 21 degrees in Paris." })
        );
        assert!(done.action_requests().is_empty());
        assert_eq!(done.result["Usage"], usage(1));
        assert_eq!(done.result["TotalUsage"], usage(2));

        // The model got the action as a tool, then the client's response as a tool message.
        let calls = model.chat_requests();
        assert_eq!(calls.len(), 2);
        assert_eq!(model.remaining_replies(), 0);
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

    /// (c) Streaming: the server asks the model to stream and streams the value of
    /// `streamPropertyPath` to the client, one JSON string per line, then the result.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn streaming_sends_the_property_in_chunks() -> TestResult {
        let recorder = Recorder::new(AREA, "streaming");
        let Setup { model, store, _db } = setup().await?;
        let agent_id = create_agent(&store, weather_agent()).await?;
        let answer = "The weather in Paris is sunny and warm.";
        model.reply(Reply::json(&json!({ "Answer": answer })));

        let turn =
            ConversationTurn::new(&agent_id, "chats/", "What is the weather?").streaming("Answer");
        let response = run(&store, &turn).await?;
        record_turn(&recorder, 1, &turn, &response);
        recorder.json("model_exchanges.json", &model.transcript());

        assert!(response.chunks.len() > 1, "{:?}", response.chunks);
        assert_eq!(response.chunks.concat(), answer);
        assert_eq!(response.result["Response"], json!({ "Answer": answer }));
        assert_eq!(response.result["Usage"], usage(1));
        // Every line but the last is a JSON string; the last is the result.
        let text = String::from_utf8(response.raw.clone())?;
        let lines: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(lines.len(), response.chunks.len() + 1);
        assert!(lines[..lines.len() - 1].iter().all(|l| l.starts_with('"')));
        assert!(lines[lines.len() - 1].starts_with('{'));

        let call = &model.chat_requests()[0];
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
        let Setup { model, store, _db } = setup().await?;
        let agent_id = create_agent(&store, weather_agent()).await?;
        let (_, done) = action_round_trip(&model, &store, &agent_id, None).await?;
        let conversation_id = done.conversation_id().to_owned();

        let levels = ["Simple", "Detailed", "Full"];
        let mut by_level = Vec::new();
        for level in levels {
            let raw = messages(&store, &conversation_id, level)
                .await?
                .expect("the conversation's messages");
            recorder.bytes(&format!("messages_{}.json", level.to_lowercase()), &raw);
            by_level.push(serde_json::from_slice::<Value>(&raw)?);
        }
        let requests: Vec<Value> = levels
            .iter()
            .map(|level| {
                json!({
                    "method": "GET",
                    "path": GetConversationMessagesCommand::new(&conversation_id, level)
                        .path_and_query("{database}"),
                })
            })
            .collect();
        recorder.json("requests.json", &Value::Array(requests));

        for result in &by_level {
            assert_eq!(result["ConversationId"], conversation_id);
            assert_eq!(result["Agent"], agent_id);
            assert_eq!(result["TotalUsage"], usage(2));
            assert_eq!(result["HasMoreMessages"], false);
            assert_eq!(result["Parameters"], json!({}));
        }
        let roles = |result: &Value| -> Vec<String> {
            result["Messages"]
                .as_array()
                .expect("messages")
                .iter()
                .map(|m| m["Role"].as_str().unwrap_or_default().to_owned())
                .collect()
        };
        // Simple: the user's prompt and the final answer.
        let simple = &by_level[0];
        assert_eq!(roles(simple), ["User", "Assistant"]);
        assert_eq!(simple["Messages"][0]["Content"], "How warm is it in Paris?");
        assert_eq!(
            simple["Messages"][1]["Content"],
            r#"{"Answer":"It is 21 degrees in Paris."}"#
        );
        // Detailed: also the system prompt and the tool call with its result.
        let detailed = &by_level[1];
        assert_eq!(
            roles(detailed),
            ["System", "User", "Assistant", "Assistant"]
        );
        assert_eq!(detailed["Messages"][0]["Content"], SYSTEM_PROMPT);
        assert_eq!(
            detailed["Messages"][2]["ToolCalls"],
            json!([{
                "Id": "call_temperature_1",
                "Name": "GetTemperature",
                "Arguments": r#"{"City":"Paris"}"#,
                "Result": "21 degrees Celsius",
                "SubConversationId": null
            }])
        );
        assert_eq!(detailed["Messages"][2]["Usage"], usage(1));
        assert_eq!(roles(&by_level[2]), roles(detailed));

        // A conversation that doesn't exist: 404 (C# returns null).
        assert_eq!(messages(&store, "chats/missing", "Simple").await?, None);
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
    /// back to the model, within one step; the client sees only the answer.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn query_tools_run_on_the_server() -> TestResult {
        let recorder = Recorder::new(AREA, "query_tool");
        let Setup { model, store, _db } = setup().await?;
        put_products(&store).await?;
        let agent_id = create_agent(&store, shop_agent()).await?;
        model.reply(Reply::tool_call(
            "call_query_1",
            "ProductsByCategory",
            &json!({ "category": "Fruit" }),
        ));
        model.reply(Reply::json(&json!({ "Answer": "Apples and Pears" })));

        let turn = ConversationTurn::new(&agent_id, "chats/", "Which fruit do you sell?");
        let response = run(&store, &turn).await?;
        record_turn(&recorder, 1, &turn, &response);
        recorder.json("model_exchanges.json", &model.transcript());

        assert_eq!(
            response.result["Response"],
            json!({ "Answer": "Apples and Pears" })
        );
        assert!(response.action_requests().is_empty());
        assert_eq!(response.result["TotalUsage"], usage(2));
        let calls = model.chat_requests();
        assert_eq!(calls.len(), 2);
        assert_eq!(model.remaining_replies(), 0);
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
        let Setup { model, store, _db } = setup().await?;
        put_products(&store).await?;
        let agent_id = create_agent(&store, shop_agent()).await?;
        model.reply(Reply::tool_call(
            "call_query_2",
            "ProductsByCategory",
            &json!({ "category": "Vegetable" }),
        ));
        model.reply(Reply::json(
            &json!({ "Answer": "Carrots are the only vegetable." }),
        ));

        let turn = ConversationTurn::new(&agent_id, "chats/", "Which vegetables do you sell?")
            .streaming("Answer");
        let response = run(&store, &turn).await?;
        record_turn(&recorder, 1, &turn, &response);
        recorder.json("model_exchanges.json", &model.transcript());

        assert_eq!(response.chunks.concat(), "Carrots are the only vegetable.");
        assert_eq!(
            response.result["Response"],
            json!({ "Answer": "Carrots are the only vegetable." })
        );
        let calls = model.chat_requests();
        assert_eq!(calls.len(), 2);
        assert_eq!(model.remaining_replies(), 0);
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

    /// (e) Attachments: a multipart step stores them on the conversation and the server sends
    /// them to the model, text as a text part and images as a data URL.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn attachments_reach_the_model() -> TestResult {
        let recorder = Recorder::new(AREA, "attachments");
        let Setup { model, store, _db } = setup().await?;
        let agent_id = create_agent(&store, weather_agent()).await?;
        model.reply(Reply::json(&json!({ "Answer": "Take an umbrella." })));

        let turn = ConversationTurn::new(&agent_id, "chats/", "Read my notes.")
            .attachment("notes.txt", "text/plain", b"Rain is expected at noon.")
            .attachment("dot.png", "image/png", PNG);
        let response = run(&store, &turn).await?;
        record_turn(&recorder, 1, &turn, &response);
        recorder.json("model_exchanges.json", &model.transcript());
        assert_eq!(
            response.result["Response"],
            json!({ "Answer": "Take an umbrella." })
        );

        let call = &model.chat_requests()[0];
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

        let raw = messages(&store, response.conversation_id(), "Full")
            .await?
            .expect("the conversation's messages");
        recorder.bytes("messages_full.json", &raw);
        let result: Value = serde_json::from_slice(&raw)?;
        let mut attachments: Vec<&str> = result["Attachments"]
            .as_array()
            .expect("the conversation's attachments")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        attachments.sort_unstable();
        assert_eq!(attachments, ["dot.png", "notes.txt"]);
        let with_attachments: Vec<&Value> = result["Messages"]
            .as_array()
            .expect("messages")
            .iter()
            .filter(|m| m["Attachments"].is_array())
            .collect();
        assert_eq!(with_attachments.len(), 1);
        assert_eq!(with_attachments[0]["Role"], "User");
        assert_eq!(
            with_attachments[0]["Attachments"],
            json!(["notes.txt", "dot.png"])
        );
        Ok(())
    }

    /// Plain-text answers (`OutputOptions.NoSchema`, what C# sends for a `string` answer):
    /// no JSON schema for the model and a string `Response`, also streamed with an empty
    /// property path.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn plain_text_answers() -> TestResult {
        let recorder = Recorder::new(AREA, "plain_text");
        let Setup { model, store, _db } = setup().await?;
        let agent_id = create_agent(&store, weather_agent()).await?;
        model.reply(Reply::content("Sunny all day."));
        model.reply(Reply::content("Still sunny tomorrow."));

        let mut first = ConversationTurn::new(&agent_id, "chats/", "Answer in plain text.");
        first.output_options = Some(json!({ "NoSchema": true }));
        let response = run(&store, &first).await?;
        assert_eq!(response.result["Response"], "Sunny all day.");

        let mut second =
            ConversationTurn::new(&agent_id, response.conversation_id(), "And tomorrow?")
                .streaming("");
        second.change_vector = response.change_vector().map(str::to_owned);
        second.output_options = Some(json!({ "NoSchema": true }));
        let streamed = run(&store, &second).await?;
        record_turn(&recorder, 1, &first, &response);
        record_turn(&recorder, 2, &second, &streamed);
        recorder.json("model_exchanges.json", &model.transcript());

        assert_eq!(streamed.chunks.concat(), "Still sunny tomorrow.");
        assert_eq!(streamed.result["Response"], "Still sunny tomorrow.");
        let calls = model.chat_requests();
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
        let Setup { model, store, _db } = setup().await?;
        let agent_id = create_agent(&store, weather_agent()).await?;

        // The model fails: an AiException (the server doesn't retry a 400).
        model.reply(Reply::error(400, "the fake model refuses this request"));
        let turn = ConversationTurn::new(&agent_id, "chats/", "Fail, please.");
        let error = run(&store, &turn).await.unwrap_err();
        assert!(matches!(error, Error::Ai { .. }), "{error:?}");
        assert!(
            error
                .to_string()
                .contains("the fake model refuses this request"),
            "{error}"
        );
        assert_eq!(model.exchanges().len(), 1);

        // A stale change vector: a ConcurrencyException, and the model isn't called.
        model.reply(Reply::json(&json!({ "Answer": "Fine." })));
        let done = run(
            &store,
            &ConversationTurn::new(&agent_id, "chats/", "Hello."),
        )
        .await?;
        let mut stale = ConversationTurn::new(&agent_id, done.conversation_id(), "Again.");
        stale.change_vector = Some("A:1-AAAAAAAAAAAAAAAAAAAAAA".to_owned());
        let error = run(&store, &stale).await.unwrap_err();
        match &error {
            Error::Concurrency {
                id,
                actual_change_vector,
                ..
            } => {
                assert_eq!(id.as_deref(), Some(done.conversation_id()));
                assert_eq!(actual_change_vector.as_deref(), done.change_vector());
            }
            other => panic!("expected a concurrency error: {other:?}"),
        }
        assert_eq!(model.chat_requests().len(), 2);

        // The model's stream ends without a complete JSON answer, after some of the answer
        // was streamed: the error comes as the stream's last line.
        model.clear_exchanges();
        let chunk = |delta: Value, finish_reason: Value| {
            json!({
                "id": "chatcmpl-broken",
                "object": "chat.completion.chunk",
                "created": 1_765_000_000,
                "model": FAKE_MODEL_NAME,
                "choices": [{ "index": 0, "delta": delta, "finish_reason": finish_reason }]
            })
        };
        model.reply(Reply::event_stream(&[
            chunk(json!({ "role": "assistant", "content": "" }), Value::Null),
            chunk(json!({ "content": r#"{"Answer":"Partial"# }), Value::Null),
            chunk(json!({ "content": " answer" }), Value::Null),
            chunk(json!({}), json!("stop")),
        ]));
        let turn =
            ConversationTurn::new(&agent_id, "chats/", "Break mid-stream.").streaming("Answer");
        let response = run(&store, &turn).await?;
        record_turn(&recorder, 1, &turn, &response);
        recorder.json("model_exchanges.json", &model.transcript());
        assert_eq!(response.chunks, ["Partial", " answer"]);
        assert_eq!(
            response.result["Type"],
            "Raven.Client.Exceptions.AiException"
        );
        assert!(
            response.result["Error"]
                .as_str()
                .is_some_and(|e| e.contains("did not form a complete JSON object")),
            "{}",
            response.result
        );
        assert!(
            response.result["Url"]
                .as_str()
                .is_some_and(|u| u.contains("/ai/agent?"))
        );
        Ok(())
    }
}
