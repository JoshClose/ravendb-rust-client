//! The client against recorded AI agent conversations (7.2.11), without a server.
//!
//! `tests/fixtures/ai_conversations/` holds real traffic between a RavenDB 7.2.11 server, the
//! fake model and this client's own operations, recorded by `tests/ai_conversations.rs` (see
//! the README there). Here:
//!
//! - every recorded response is read through the client: `ConversationResult::from_json` and
//!   the turn's command for JSON results, the turn's streamed reader for streams (the chunks
//!   reach the callback), `GetConversationMessagesCommand` for messages. Each field the client
//!   reads is compared with the recorded JSON read on its own, and the recorded objects must
//!   hold no field the client doesn't read, except the internal `ToolsIterations`;
//! - every recorded request is built again with `RunConversationOperation` or
//!   `GetConversationMessagesOperation` and compared: the method, the path and query string
//!   (with the `raft-request-id` the request executor appends), the body as JSON (the recorder
//!   sorts keys), and the multipart body of the attachments turn part by part. That body is
//!   streamed, so it is read from a local socket the turn is sent to (`support/wire.rs`).
//!
//! Values that change with each recording (change vectors, `Elapsed`, timestamps) are compared
//! with the recorded JSON; the rest also with literal values.

#[path = "support/fixtures.rs"]
mod fixtures;
#[path = "support/wire.rs"]
mod wire;

use bytes::Bytes;
use chrono::{DateTime, NaiveDateTime, Utc};
use fixtures::{multipart_boundary, parse_multipart};
use http::{HeaderMap, StatusCode};
use ravendb_client::Error;
use ravendb_client::documents::ai::{
    AiConversationCreationOptions, AiConversationParameterOptions, AiConversationResult,
    AiOutputOptions,
};
use ravendb_client::documents::commands::batches::{CommandData, PutAttachmentCommandData};
use ravendb_client::documents::conventions::DocumentConventions;
use ravendb_client::documents::operations::MaintenanceOperation;
use ravendb_client::documents::operations::ai::AiUsage;
use ravendb_client::documents::operations::ai::agents::{
    AiAgentActionRequestType, AiAgentActionResponse, AiConversationDetailLevel,
    AiConversationMessagesResult, AiMessageRole, ConversationResult,
    GetConversationMessagesOperation, GetConversationMessagesOptions, RunConversationOperation,
};
use ravendb_client::documents::operations::attachments::AttachmentContent;
use ravendb_client::http::{
    HttpCache, RavenCommand, RavenRequest, RavenResponse, RequestBody, ServerNode, StreamBody,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The bytes of a recorded file.
macro_rules! recorded {
    ($scenario:literal, $file:literal) => {
        &include_bytes!(concat!("fixtures/ai_conversations/", $scenario, "/", $file))[..]
    };
}

/// Every recorded file of the client's traffic, which the tests below check. The
/// `model_exchanges.json` files (the server's traffic with the model) aren't the client's.
const CHECKED: &[&str] = &[
    "action_round_trip/turn_1.request.json",
    "action_round_trip/turn_1.response.json",
    "action_round_trip/turn_2.request.json",
    "action_round_trip/turn_2.response.json",
    "attachments/messages_full.json",
    "attachments/requests.json",
    "attachments/turn_1.request.json",
    "attachments/turn_1.request.multipart",
    "attachments/turn_1.response.json",
    "cancel_pending_actions/messages_detailed.json",
    "cancel_pending_actions/requests.json",
    "cancel_pending_actions/turn_1.request.json",
    "cancel_pending_actions/turn_1.response.json",
    "cancel_pending_actions/turn_2.request.json",
    "cancel_pending_actions/turn_2.response.json",
    "conversation_messages/messages_detailed.json",
    "conversation_messages/messages_full.json",
    "conversation_messages/messages_simple.json",
    "conversation_messages/requests.json",
    "creation_options/messages_full.json",
    "creation_options/requests.json",
    "creation_options/turn_1.request.json",
    "creation_options/turn_1.response.json",
    "output_options/turn_1.request.json",
    "output_options/turn_1.response.json",
    "output_options/turn_2.request.json",
    "output_options/turn_2.response.json",
    "output_options/turn_3.request.json",
    "output_options/turn_3.response.json",
    "plain_answer/turn_1.request.json",
    "plain_answer/turn_1.response.json",
    "plain_text/turn_1.request.json",
    "plain_text/turn_1.response.json",
    "plain_text/turn_2.request.json",
    "plain_text/turn_2.response.ndjson",
    "query_tool/turn_1.request.json",
    "query_tool/turn_1.response.json",
    "query_tool_streaming/turn_1.request.json",
    "query_tool_streaming/turn_1.response.ndjson",
    "stream_error_after_start/turn_1.request.json",
    "stream_error_after_start/turn_1.response.ndjson",
    "streaming/turn_1.request.json",
    "streaming/turn_1.response.ndjson",
];

/// A recording with files nobody checks fails here, so a new scenario gets its tests.
#[test]
fn every_recorded_file_is_checked() {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ai_conversations");
    let mut found = BTreeSet::new();
    for scenario in std::fs::read_dir(&root).unwrap() {
        let scenario = scenario.unwrap();
        if !scenario.file_type().unwrap().is_dir() {
            continue;
        }
        for file in std::fs::read_dir(scenario.path()).unwrap() {
            let file = file.unwrap().file_name().into_string().unwrap();
            if file != "model_exchanges.json" {
                found.insert(format!("{}/{file}", scenario.file_name().to_string_lossy()));
            }
        }
    }
    let checked: BTreeSet<String> = CHECKED.iter().map(|f| (*f).to_owned()).collect();
    assert_eq!(found, checked);
}

// ----- Reading what was recorded on its own -----

fn json(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap()
}

fn keys(object: &Value) -> BTreeSet<&str> {
    object
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect()
}

fn set<'a>(names: &[&'a str]) -> BTreeSet<&'a str> {
    names.iter().copied().collect()
}

/// .NET's constant `TimeSpan` format for less than a day (`hh:mm:ss.fffffff`), read without
/// the client.
fn time_span(text: &str) -> Duration {
    let (clock, fraction) = text.split_once('.').unwrap_or((text, ""));
    let parts: Vec<u64> = clock.split(':').map(|p| p.parse().unwrap()).collect();
    assert_eq!(parts.len(), 3, "{text}");
    let ticks: u64 = format!("{fraction:0<7}").parse().unwrap();
    Duration::from_secs(parts[0] * 3600 + parts[1] * 60 + parts[2])
        + Duration::from_nanos(ticks * 100)
}

/// A date in the Raven default format, read without the client: `Z` for UTC, none for .NET's
/// `DateTimeKind.Unspecified` (as `DateTime.MinValue` is written).
fn date(text: &str) -> DateTime<Utc> {
    NaiveDateTime::parse_from_str(text.trim_end_matches('Z'), "%Y-%m-%dT%H:%M:%S%.f")
        .unwrap()
        .and_utc()
}

/// An `AiUsage` object, read without the client.
fn usage_of(value: &Value) -> Option<AiUsage> {
    if value.is_null() {
        return None;
    }
    assert_eq!(
        keys(value),
        set(&[
            "PromptTokens",
            "CompletionTokens",
            "TotalTokens",
            "CachedTokens",
            "ReasoningTokens"
        ])
    );
    let mut usage = AiUsage::default();
    usage.prompt_tokens = value["PromptTokens"].as_i64().unwrap();
    usage.completion_tokens = value["CompletionTokens"].as_i64().unwrap();
    usage.total_tokens = value["TotalTokens"].as_i64().unwrap();
    usage.cached_tokens = value["CachedTokens"].as_i64().unwrap();
    usage.reasoning_tokens = value["ReasoningTokens"].as_i64().unwrap();
    Some(usage)
}

/// The usage the fake model reports, `calls` times over.
fn usage(calls: i64) -> Option<AiUsage> {
    let mut usage = AiUsage::default();
    usage.prompt_tokens = 21 * calls;
    usage.completion_tokens = 8 * calls;
    usage.total_tokens = 29 * calls;
    usage.cached_tokens = 3 * calls;
    Some(usage)
}

// ----- Turn results -----

/// The answer of the recorded agents (their sample object).
#[derive(Debug, PartialEq, Deserialize)]
struct Answer {
    #[serde(rename = "Answer")]
    answer: String,
}

fn answer(text: &str) -> Option<Answer> {
    Some(Answer {
        answer: text.to_owned(),
    })
}

/// The answer of the `output_options` turns with a sample object or a schema.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Forecast {
    summary: String,
    score: i64,
}

/// The fields of a turn's result the client reads (C#'s `ConversationResult.Convert`).
const RESULT_FIELDS: &[&str] = &[
    "ConversationId",
    "ChangeVector",
    "Response",
    "ActionRequests",
    "TotalUsage",
    "Usage",
    "Elapsed",
];

/// Checks a result read by the client against its recorded JSON, field by field.
fn check_result(result: &ConversationResult<Value>, raw: &Value) {
    // Everything the server sends is read, except the internal ToolsIterations.
    let mut expected = set(RESULT_FIELDS);
    expected.insert("ToolsIterations");
    assert_eq!(keys(raw), expected);

    assert_eq!(
        result.conversation_id.as_deref(),
        raw["ConversationId"].as_str()
    );
    assert_eq!(
        result.change_vector.as_deref(),
        raw["ChangeVector"].as_str()
    );
    let response = &raw["Response"];
    assert_eq!(
        result.response.as_ref(),
        (!response.is_null()).then_some(response)
    );
    assert_eq!(result.total_usage, usage_of(&raw["TotalUsage"]));
    assert_eq!(result.usage, usage_of(&raw["Usage"]));
    assert_eq!(result.elapsed, time_span(raw["Elapsed"].as_str().unwrap()));
    assert!(result.elapsed > Duration::ZERO);

    let requests = raw["ActionRequests"].as_array().unwrap();
    assert_eq!(result.action_requests.len(), requests.len());
    for (request, raw) in result.action_requests.iter().zip(requests) {
        assert_eq!(
            keys(raw),
            set(&["Name", "ToolId", "Arguments", "Type", "SubConversationId"])
        );
        assert_eq!(request.name, raw["Name"].as_str().unwrap());
        assert_eq!(request.tool_id, raw["ToolId"].as_str().unwrap());
        assert_eq!(request.arguments, raw["Arguments"].as_str().unwrap());
        assert_eq!(request.request_type.as_str(), raw["Type"].as_str().unwrap());
        assert_eq!(
            request.sub_conversation_id.as_deref(),
            raw["SubConversationId"].as_str()
        );
    }
    let status = if requests.is_empty() {
        AiConversationResult::Done
    } else {
        AiConversationResult::ActionRequired
    };
    assert_eq!(result.status(), status);
}

/// Reads a recorded JSON result: with `from_json` and through a turn's command, as the
/// request executor hands it the body.
fn read_result<T: DeserializeOwned + Send + 'static>(bytes: &[u8]) -> ConversationResult<T> {
    let raw = json(bytes);
    check_result(
        &ConversationResult::<Value>::from_json(bytes).unwrap(),
        &raw,
    );

    let operation = RunConversationOperation::<T>::new("weather", "chats/").unwrap();
    let mut command = operation
        .get_command(&DocumentConventions::default())
        .unwrap();
    command.set_response(Some(bytes), false).unwrap();
    let through_command = command.into_result();
    let direct = ConversationResult::<T>::from_json(bytes).unwrap();
    assert_eq!(through_command.conversation_id, direct.conversation_id);
    assert_eq!(through_command.elapsed, direct.elapsed);
    direct
}

type Chunks = Arc<Mutex<Vec<String>>>;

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

const TURN_URL: &str = "http://127.0.0.1:8080/databases/db/ai/agent";

/// Reads a recorded stream through a streamed turn's command, as the request executor hands it
/// the response (HTTP 200, the body as recorded): the chunks its callback got, and the result
/// or the error.
async fn read_stream<T: DeserializeOwned + Send + 'static>(
    property_path: &str,
    bytes: &[u8],
) -> (Vec<String>, ravendb_client::Result<ConversationResult<T>>) {
    let (chunks, on_chunk) = chunk_collector();
    let operation = RunConversationOperation::<T>::new("weather", "chats/")
        .unwrap()
        .stream(property_path, on_chunk);
    let mut command = operation
        .get_command(&DocumentConventions::default())
        .unwrap();
    let response =
        RavenResponse::from_bytes(TURN_URL, StatusCode::OK, HeaderMap::new(), bytes.to_vec());
    let outcome = command
        .process_response(&HttpCache::new(1024), response, TURN_URL)
        .await
        .map(|_| command.into_result());
    let chunks = chunks.lock().unwrap().clone();
    (chunks, outcome)
}

/// Splits a recorded stream as the server writes it: each chunk line ends with CRLF and is a
/// JSON string; the last line, without a line end, is an object. Returns the chunks and the
/// last line.
fn split_stream(bytes: &[u8]) -> (Vec<String>, Value) {
    let text = std::str::from_utf8(bytes).unwrap();
    let (chunks, last) = text.rsplit_once("\r\n").unwrap();
    assert!(last.starts_with('{') && !last.contains('\n'), "{last}");
    let chunks = chunks
        .split("\r\n")
        .map(|line| match serde_json::from_str(line).unwrap() {
            Value::String(chunk) => chunk,
            other => panic!("a chunk that isn't a JSON string: {other}"),
        })
        .collect();
    (chunks, serde_json::from_str(last).unwrap())
}

/// Reads a recorded stream of a turn that succeeded, and checks the chunks and the result
/// against the recording. Returns the chunks and the typed result.
async fn read_successful_stream<T: DeserializeOwned + Send + 'static>(
    property_path: &str,
    bytes: &[u8],
) -> (Vec<String>, ConversationResult<T>) {
    let (expected_chunks, raw) = split_stream(bytes);
    let (chunks, result) = read_stream::<Value>(property_path, bytes).await;
    assert_eq!(chunks, expected_chunks);
    check_result(&result.unwrap(), &raw);
    let (chunks, result) = read_stream::<T>(property_path, bytes).await;
    (chunks, result.unwrap())
}

#[test]
fn plain_answer_result() {
    let result: ConversationResult<Answer> =
        read_result(recorded!("plain_answer", "turn_1.response.json"));
    assert_eq!(
        result.conversation_id.as_deref(),
        Some("chats/0000000000000000001-A")
    );
    assert_eq!(result.response, answer("Sunny, 21 degrees."));
    assert_eq!(result.status(), AiConversationResult::Done);
    assert_eq!(result.usage, usage(1));
    assert_eq!(result.total_usage, usage(1));
}

#[test]
fn action_round_trip_results() {
    let pending: ConversationResult<Answer> =
        read_result(recorded!("action_round_trip", "turn_1.response.json"));
    assert_eq!(pending.response, None);
    assert_eq!(pending.status(), AiConversationResult::ActionRequired);
    let [request] = &pending.action_requests[..] else {
        panic!("one action request: {:?}", pending.action_requests);
    };
    assert_eq!(request.name, "GetTemperature");
    assert_eq!(request.tool_id, "call_temperature_1");
    assert_eq!(request.arguments, r#"{"City":"Paris"}"#);
    assert_eq!(request.request_type, AiAgentActionRequestType::UserAction);
    assert_eq!(request.sub_conversation_id, None);

    let done: ConversationResult<Answer> =
        read_result(recorded!("action_round_trip", "turn_2.response.json"));
    assert_eq!(done.conversation_id, pending.conversation_id);
    assert_ne!(done.change_vector, pending.change_vector);
    assert_eq!(done.response, answer("It is 21 degrees in Paris."));
    assert_eq!(done.status(), AiConversationResult::Done);
    assert_eq!(done.usage, usage(1));
    assert_eq!(done.total_usage, usage(2));
}

#[test]
fn query_tool_result() {
    let result: ConversationResult<Answer> =
        read_result(recorded!("query_tool", "turn_1.response.json"));
    assert_eq!(result.response, answer("Apples and Pears"));
    assert_eq!(result.usage, usage(1));
    assert_eq!(result.total_usage, usage(2));
}

#[test]
fn attachments_result() {
    let result: ConversationResult<Answer> =
        read_result(recorded!("attachments", "turn_1.response.json"));
    assert_eq!(result.response, answer("Take an umbrella."));
}

#[test]
fn creation_options_result() {
    let result: ConversationResult<Answer> =
        read_result(recorded!("creation_options", "turn_1.response.json"));
    assert_eq!(result.response, answer("Sunny in Paris."));
}

#[test]
fn output_options_results() {
    let first: ConversationResult<Forecast> =
        read_result(recorded!("output_options", "turn_1.response.json"));
    assert_eq!(
        first.response,
        Some(Forecast {
            summary: "Rain later.".to_owned(),
            score: 3
        })
    );
    let second: ConversationResult<Forecast> =
        read_result(recorded!("output_options", "turn_2.response.json"));
    assert_eq!(
        second.response,
        Some(Forecast {
            summary: "Dry.".to_owned(),
            score: 8
        })
    );
    // The third turn ran with debug=True: the result has nothing more.
    let third: ConversationResult<Answer> =
        read_result(recorded!("output_options", "turn_3.response.json"));
    assert_eq!(third.response, answer("Back to answers."));
    assert_eq!(third.total_usage, usage(3));
}

#[test]
fn cancel_pending_actions_results() {
    let pending: ConversationResult<Answer> =
        read_result(recorded!("cancel_pending_actions", "turn_1.response.json"));
    assert_eq!(pending.status(), AiConversationResult::ActionRequired);
    let done: ConversationResult<Answer> =
        read_result(recorded!("cancel_pending_actions", "turn_2.response.json"));
    assert_eq!(done.response, answer("Never mind then."));
    assert_eq!(done.status(), AiConversationResult::Done);
}

#[test]
fn plain_text_result() {
    let result: ConversationResult<String> =
        read_result(recorded!("plain_text", "turn_1.response.json"));
    assert_eq!(result.response.as_deref(), Some("Sunny all day."));
}

#[tokio::test]
async fn streaming_result() {
    let bytes = recorded!("streaming", "turn_1.response.ndjson");
    let (chunks, result) = read_successful_stream::<Answer>("Answer", bytes).await;
    assert!(chunks.len() > 1, "{chunks:?}");
    assert_eq!(chunks.concat(), "The weather in Paris is sunny and warm.");
    assert_eq!(
        result.response,
        answer("The weather in Paris is sunny and warm.")
    );
    assert_eq!(result.usage, usage(1));
}

#[tokio::test]
async fn query_tool_streaming_result() {
    let bytes = recorded!("query_tool_streaming", "turn_1.response.ndjson");
    let (chunks, result) = read_successful_stream::<Answer>("Answer", bytes).await;
    assert_eq!(chunks.concat(), "Carrots are the only vegetable.");
    assert_eq!(result.response, answer("Carrots are the only vegetable."));
    assert_eq!(result.total_usage, usage(2));
}

#[tokio::test]
async fn plain_text_streaming_result() {
    let bytes = recorded!("plain_text", "turn_2.response.ndjson");
    let (chunks, result) = read_successful_stream::<String>("", bytes).await;
    assert_eq!(chunks.concat(), "Still sunny tomorrow.");
    assert_eq!(result.response.as_deref(), Some("Still sunny tomorrow."));
}

#[tokio::test]
async fn an_error_after_streaming_started_fails_the_turn() {
    let bytes = recorded!("stream_error_after_start", "turn_1.response.ndjson");
    let (expected_chunks, raw) = split_stream(bytes);
    assert_eq!(keys(&raw), set(&["Url", "Type", "Message", "Error"]));
    assert_eq!(raw["Type"], "Raven.Client.Exceptions.AiException");

    let (chunks, outcome) = read_stream::<Answer>("Answer", bytes).await;
    assert_eq!(chunks, expected_chunks);
    assert_eq!(chunks, ["Partial", " answer"]);
    let error = outcome.unwrap_err();
    assert!(error.is_ai());
    let Error::Ai { message, .. } = &error else {
        panic!("expected an AI error: {error:?}");
    };
    // C#'s ExceptionDispatcher.Get(json, HttpStatusCode.OK).
    assert_eq!(
        *message,
        format!(
            "{}\nThe server at {} responded with status code: OK.",
            raw["Error"].as_str().unwrap(),
            raw["Url"].as_str().unwrap()
        )
    );
    assert!(message.contains("did not form a complete JSON object"));
}

// ----- Messages -----

const MESSAGES_FIELDS: &[&str] = &[
    "ConversationId",
    "Agent",
    "Parameters",
    "TotalUsage",
    "LastMessageAt",
    "CreatedAt",
    "HasMoreMessages",
    "SubConversationIds",
    "Attachments",
    "Messages",
];
const MESSAGE_FIELDS: &[&str] = &[
    "Role",
    "Content",
    "Attachments",
    "Timestamp",
    "ToolCalls",
    "Usage",
    "SubConversationId",
];
const TOOL_CALL_FIELDS: &[&str] = &["Id", "Name", "Arguments", "Result", "SubConversationId"];

fn strings(value: &Value) -> Vec<String> {
    match value {
        Value::Null => Vec::new(),
        Value::Array(items) => items
            .iter()
            .map(|i| i.as_str().unwrap().to_owned())
            .collect(),
        other => panic!("expected an array or null: {other}"),
    }
}

/// Reads a recorded page of messages through `GetConversationMessagesCommand` and checks it
/// against the recorded JSON, field by field.
fn read_messages(bytes: &[u8]) -> AiConversationMessagesResult {
    let raw = json(bytes);
    let conversation_id = raw["ConversationId"].as_str().unwrap();
    let operation = GetConversationMessagesOperation::new(conversation_id).unwrap();
    let mut command = operation
        .get_command(&DocumentConventions::default())
        .unwrap();
    command.set_response(Some(bytes), false).unwrap();
    let result = command.into_result().expect("a page of messages");

    assert_eq!(keys(&raw), set(MESSAGES_FIELDS));
    assert_eq!(result.conversation_id.as_deref(), Some(conversation_id));
    assert_eq!(result.agent.as_deref(), raw["Agent"].as_str());
    let parameters: Vec<(String, Value)> = result.parameters.clone().unwrap().into_iter().collect();
    let raw_parameters: Vec<(String, Value)> = raw["Parameters"]
        .as_object()
        .unwrap()
        .clone()
        .into_iter()
        .collect();
    // The same parameters (the recorder's JSON sorts keys; the names here are in order).
    assert_eq!(parameters, raw_parameters);
    assert_eq!(result.total_usage, usage_of(&raw["TotalUsage"]));
    assert_eq!(
        result.last_message_at,
        date(raw["LastMessageAt"].as_str().unwrap())
    );
    assert_eq!(result.created_at, date(raw["CreatedAt"].as_str().unwrap()));
    assert_eq!(
        result.has_more_messages,
        raw["HasMoreMessages"].as_bool().unwrap()
    );
    assert_eq!(
        result.sub_conversation_ids,
        strings(&raw["SubConversationIds"])
    );
    assert_eq!(result.attachments, strings(&raw["Attachments"]));

    let messages = raw["Messages"].as_array().unwrap();
    assert_eq!(result.messages.len(), messages.len());
    for (message, raw) in result.messages.iter().zip(messages) {
        assert_eq!(keys(raw), set(MESSAGE_FIELDS));
        assert_eq!(message.role.as_str(), raw["Role"].as_str().unwrap());
        assert!(!matches!(message.role, AiMessageRole::Unknown(_)));
        assert_eq!(message.content.as_deref(), raw["Content"].as_str());
        assert_eq!(message.attachments, strings(&raw["Attachments"]));
        assert_eq!(message.timestamp, date(raw["Timestamp"].as_str().unwrap()));
        assert_eq!(message.usage, usage_of(&raw["Usage"]));
        assert_eq!(
            message.sub_conversation_id.as_deref(),
            raw["SubConversationId"].as_str()
        );
        let calls = raw["ToolCalls"].as_array().cloned().unwrap_or_default();
        assert_eq!(message.tool_calls.len(), calls.len());
        for (call, raw) in message.tool_calls.iter().zip(&calls) {
            assert_eq!(keys(raw), set(TOOL_CALL_FIELDS));
            assert_eq!(call.id, raw["Id"].as_str().unwrap());
            assert_eq!(call.name, raw["Name"].as_str().unwrap());
            assert_eq!(call.arguments, raw["Arguments"].as_str().unwrap());
            assert_eq!(call.result.as_deref(), raw["Result"].as_str());
            assert_eq!(
                call.sub_conversation_id.as_deref(),
                raw["SubConversationId"].as_str()
            );
        }
    }
    // Unique, increasing timestamps; the last is LastMessageAt.
    let times: Vec<_> = result.messages.iter().map(|m| m.timestamp).collect();
    assert!(times.windows(2).all(|w| w[0] < w[1]), "{times:?}");
    assert_eq!(times.last(), Some(&result.last_message_at));
    result
}

fn roles(result: &AiConversationMessagesResult) -> Vec<AiMessageRole> {
    result.messages.iter().map(|m| m.role.clone()).collect()
}

/// What 7.2.11 writes for `CreatedAt`: .NET's `DateTime.MinValue`.
fn min_date() -> DateTime<Utc> {
    date("0001-01-01T00:00:00")
}

#[test]
fn conversation_messages_at_each_detail_level() {
    use AiMessageRole::{Assistant, System, User};
    let simple = read_messages(recorded!("conversation_messages", "messages_simple.json"));
    let detailed = read_messages(recorded!("conversation_messages", "messages_detailed.json"));
    let full = read_messages(recorded!("conversation_messages", "messages_full.json"));
    for page in [&simple, &detailed, &full] {
        assert_eq!(page.agent.as_deref(), Some("weather"));
        assert_eq!(page.parameters.as_ref().map(|p| p.len()), Some(0));
        assert_eq!(page.total_usage, usage(2));
        assert!(!page.has_more_messages);
        assert_eq!(page.created_at, min_date());
    }
    assert_eq!(roles(&simple), [User, Assistant]);
    assert_eq!(
        simple.messages[0].content.as_deref(),
        Some("How warm is it in Paris?")
    );
    assert_eq!(
        simple.messages[1].content.as_deref(),
        Some(r#"{"Answer":"It is 21 degrees in Paris."}"#)
    );
    assert_eq!(roles(&detailed), [System, User, Assistant, Assistant]);
    assert_eq!(roles(&full), roles(&detailed));
    let call = &detailed.messages[2];
    assert_eq!(call.content, None);
    assert_eq!(call.usage, usage(1));
    let [tool_call] = &call.tool_calls[..] else {
        panic!("one tool call: {:?}", call.tool_calls);
    };
    assert_eq!(tool_call.id, "call_temperature_1");
    assert_eq!(tool_call.name, "GetTemperature");
    assert_eq!(tool_call.arguments, r#"{"City":"Paris"}"#);
    assert_eq!(tool_call.result.as_deref(), Some("21 degrees Celsius"));
    assert_eq!(tool_call.sub_conversation_id, None);
}

#[test]
fn attachments_messages() {
    use AiMessageRole::{Assistant, System, User};
    let page = read_messages(recorded!("attachments", "messages_full.json"));
    assert_eq!(page.attachments, ["dot.png", "notes.txt"]);
    assert_eq!(roles(&page), [System, User, User, Assistant]);
    // The attachments come as a user message of their own, without text.
    let attachments = &page.messages[2];
    assert_eq!(attachments.content, None);
    assert_eq!(attachments.attachments, ["notes.txt", "dot.png"]);
    assert!(page.messages[1].attachments.is_empty());
}

#[test]
fn creation_options_messages() {
    use AiMessageRole::{Assistant, System, User};
    let page = read_messages(recorded!("creation_options", "messages_full.json"));
    // Every parameter by name, with its value (also those the model doesn't see).
    assert_eq!(
        page.parameters
            .clone()
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>(),
        [
            ("city".to_owned(), json!("Paris")),
            ("user".to_owned(), json!("users/1-A"))
        ]
    );
    assert_eq!(roles(&page), [System, User, User, Assistant]);
    assert_eq!(
        page.messages[1].content.as_deref(),
        Some("AI Agent Parameters:\ncity = Paris\n")
    );
}

#[test]
fn cancel_pending_actions_messages() {
    let page = read_messages(recorded!(
        "cancel_pending_actions",
        "messages_detailed.json"
    ));
    let call = page
        .messages
        .iter()
        .find(|m| !m.tool_calls.is_empty())
        .expect("the canceled tool call");
    assert_eq!(
        call.tool_calls[0].result.as_deref(),
        Some("This action was canceled by the user")
    );
}

// ----- Requests -----

/// The node the requests are built for: the recorded paths write the database as
/// `{database}`.
fn node() -> ServerNode {
    ServerNode::new("http://127.0.0.1:8080", "{database}")
}

fn path(request: &RavenRequest) -> &str {
    request.url.strip_prefix("http://127.0.0.1:8080").unwrap()
}

/// A recorded response's conversation id and change vector, for the next turn.
fn continuation(response: &[u8]) -> (String, String) {
    let raw = json(response);
    (
        raw["ConversationId"].as_str().unwrap().to_owned(),
        raw["ChangeVector"].as_str().unwrap().to_owned(),
    )
}

/// A chunk callback for turns that are only built.
fn ignore_chunks(_chunk: String) -> std::future::Ready<Result<(), Infallible>> {
    std::future::ready(Ok(()))
}

/// Builds `operation`'s request with `conventions` and compares its method and URL with the
/// recorded `turn_<n>.request.json`. Returns the request.
fn check_turn_url<T: DeserializeOwned + Send + 'static>(
    operation: &RunConversationOperation<T>,
    conventions: &DocumentConventions,
    recorded: &Value,
) -> RavenRequest {
    let command = operation.get_command(conventions).unwrap();
    let request = command.create_request(&node()).unwrap();
    assert!(!command.is_read_request());

    assert_eq!(request.method.as_str(), recorded["method"]);
    // A Raft command: the request executor appends its id, empty unless the conversation id
    // ends with '|'.
    let raft_id = command.raft_unique_request_id().expect("a Raft command");
    assert_eq!(raft_id, "");
    assert_eq!(
        format!("{}&raft-request-id={raft_id}", path(&request)),
        recorded["path"].as_str().unwrap()
    );
    request
}

/// Builds `operation`'s request and compares it with the recorded `turn_<n>.request.json`.
fn check_turn_request<T: DeserializeOwned + Send + 'static>(
    operation: &RunConversationOperation<T>,
    recorded: &[u8],
) {
    let recorded = json(recorded);
    let request = check_turn_url(operation, &DocumentConventions::default(), &recorded);
    assert_eq!(recorded.get("content_type"), None);
    assert!(request.headers.is_empty());
    let Some(RequestBody::Json(body)) = &request.body else {
        panic!("a JSON body: {:?}", request.body);
    };
    assert_eq!(json(body), recorded["body"]);
}

/// Conventions that leave the JSON parts of a multipart turn plain, as they were recorded.
fn uncompressed() -> DocumentConventions {
    DocumentConventions::builder()
        .use_http_compression(false)
        .build()
        .unwrap()
}

/// The same for a turn with attachments, which is a streamed multipart request: `turn()`
/// makes the turn (each request needs its own), and the body is what a local socket receives.
/// It is compared with the recorded `turn_<n>.request.multipart`, which has plain JSON parts
/// (it was recorded with `use_http_compression` off), and then sent with the default
/// conventions, which compress those parts.
async fn check_multipart_turn_request<T: DeserializeOwned + Send + 'static>(
    turn: impl Fn() -> RunConversationOperation<T>,
    recorded: &[u8],
    recorded_multipart: &[u8],
) {
    let recorded = json(recorded);
    let recorded_content_type = recorded["content_type"].as_str().unwrap();
    let recorded_boundary = multipart_boundary(recorded_content_type).unwrap();
    let recorded_parts = parse_multipart(recorded_multipart, recorded_boundary);

    for conventions in [uncompressed(), DocumentConventions::default()] {
        let compressed = conventions.use_http_compression();
        let operation = turn();
        let request = check_turn_url(&operation, &conventions, &recorded);
        assert!(
            matches!(request.body, Some(RequestBody::Stream(_))),
            "a streamed body: {:?}",
            request.body
        );
        // The request itself isn't compressed: only its JSON parts are.
        assert_eq!(request.headers.len(), 1);

        let mut command = operation.get_command(&conventions).unwrap();
        let sent = wire::send(&mut command, &conventions, "{}").await;
        assert_eq!(sent.method, "POST");
        // Sent in chunks, as C# sends it: the length isn't known up front.
        assert_eq!(sent.headers["transfer-encoding"], "chunked");
        assert!(!sent.headers.contains_key("content-encoding"));
        let content_type = sent.content_type().unwrap();
        let boundary = multipart_boundary(content_type).unwrap();
        assert_eq!(
            content_type,
            format!("multipart/mixed; boundary=\"{boundary}\"")
        );
        assert_eq!(
            recorded_content_type.replace(recorded_boundary, boundary),
            content_type
        );

        let parts = parse_multipart(&sent.body, boundary);
        assert_eq!(parts.len(), recorded_parts.len());
        // The turn's JSON, then the attachment commands (read by position): without headers
        // when they are plain, naming their encoding when they are compressed.
        for (part, recorded_part) in parts[..2].iter().zip(&recorded_parts) {
            if compressed {
                assert_eq!(
                    part.headers,
                    [("Content-Encoding".to_owned(), "zstd".to_owned())]
                );
            } else {
                assert!(part.headers.is_empty() && recorded_part.headers.is_empty());
            }
            assert_eq!(
                String::from_utf8(wire::decompress(&part.headers, &part.body)).unwrap(),
                String::from_utf8(recorded_part.body.clone()).unwrap()
            );
        }
        assert_eq!(json(&recorded_parts[0].body), recorded["body"]);
        assert_eq!(
            json(&recorded_parts[1].body),
            recorded["attachment_commands"]
        );
        // Then each attachment's content, as it is.
        for (part, recorded) in parts[2..].iter().zip(&recorded_parts[2..]) {
            assert_eq!(
                part.headers,
                [("Command-Type".to_owned(), "AttachmentStream".to_owned())]
            );
            assert_eq!(part.headers, recorded.headers);
            assert_eq!(part.body, recorded.body);
        }
        if !compressed {
            // Byte for byte but the boundary.
            let recorded_body =
                String::from_utf8_lossy(recorded_multipart).replace(recorded_boundary, boundary);
            assert_eq!(String::from_utf8_lossy(&sent.body), recorded_body);
        }
    }
}

#[test]
fn plain_answer_request() {
    let turn = RunConversationOperation::<Answer>::new("weather", "chats/")
        .unwrap()
        .user_prompt(["What is the weather in Paris?"]);
    check_turn_request(&turn, recorded!("plain_answer", "turn_1.request.json"));
}

#[test]
fn action_round_trip_requests() {
    let first = RunConversationOperation::<Answer>::new("weather", "chats/")
        .unwrap()
        .user_prompt(["How warm is it in Paris?"]);
    check_turn_request(
        &first,
        recorded!("action_round_trip", "turn_1.request.json"),
    );

    // The response to the action, with the conversation's id and change vector: no prompt.
    let (conversation_id, change_vector) =
        continuation(recorded!("action_round_trip", "turn_1.response.json"));
    let second = RunConversationOperation::<Answer>::new("weather", conversation_id)
        .unwrap()
        .action_responses([AiAgentActionResponse::new(
            "call_temperature_1",
            "21 degrees Celsius",
        )])
        .change_vector(change_vector);
    check_turn_request(
        &second,
        recorded!("action_round_trip", "turn_2.request.json"),
    );
}

#[test]
fn streaming_request() {
    let turn = RunConversationOperation::<Answer>::new("weather", "chats/")
        .unwrap()
        .user_prompt(["What is the weather?"])
        .stream("Answer", ignore_chunks);
    check_turn_request(&turn, recorded!("streaming", "turn_1.request.json"));
}

#[test]
fn query_tool_requests() {
    let turn = RunConversationOperation::<Answer>::new("shop", "chats/")
        .unwrap()
        .user_prompt(["Which fruit do you sell?"]);
    check_turn_request(&turn, recorded!("query_tool", "turn_1.request.json"));
    let turn = RunConversationOperation::<Answer>::new("shop", "chats/")
        .unwrap()
        .user_prompt(["Which vegetables do you sell?"])
        .stream("Answer", ignore_chunks);
    check_turn_request(
        &turn,
        recorded!("query_tool_streaming", "turn_1.request.json"),
    );
}

#[test]
fn plain_text_requests() {
    let first = RunConversationOperation::<String>::new("weather", "chats/")
        .unwrap()
        .user_prompt(["Answer in plain text."])
        .output_options(AiOutputOptions::no_schema());
    check_turn_request(&first, recorded!("plain_text", "turn_1.request.json"));

    let (conversation_id, change_vector) =
        continuation(recorded!("plain_text", "turn_1.response.json"));
    let second = RunConversationOperation::<String>::new("weather", conversation_id)
        .unwrap()
        .user_prompt(["And tomorrow?"])
        .output_options(AiOutputOptions::no_schema())
        .stream("", ignore_chunks)
        .change_vector(change_vector);
    check_turn_request(&second, recorded!("plain_text", "turn_2.request.json"));
}

#[test]
fn stream_error_after_start_request() {
    let turn = RunConversationOperation::<Answer>::new("weather", "chats/")
        .unwrap()
        .user_prompt(["Break mid-stream."])
        .stream("Answer", ignore_chunks);
    check_turn_request(
        &turn,
        recorded!("stream_error_after_start", "turn_1.request.json"),
    );
}

#[tokio::test]
async fn attachments_request() {
    // The attachments as recorded: the names and content types of the commands, the contents
    // of the parts after them.
    let recorded_request = json(recorded!("attachments", "turn_1.request.json"));
    let multipart = recorded!("attachments", "turn_1.request.multipart");
    let boundary = multipart_boundary(recorded_request["content_type"].as_str().unwrap()).unwrap();
    let parts = parse_multipart(multipart, boundary);
    let commands = recorded_request["attachment_commands"]["Commands"]
        .as_array()
        .unwrap();
    assert_eq!(commands.len(), parts.len() - 2);
    // The first attachment from memory, the second from a stream, read while the turn is
    // sent.
    let turn = || {
        let commands: Vec<Box<dyn CommandData>> = commands
            .iter()
            .zip(&parts[2..])
            .enumerate()
            .map(|(index, (command, part))| {
                let content: AttachmentContent = if index == 0 {
                    part.body.clone().into()
                } else {
                    let chunks: Vec<std::io::Result<Bytes>> = part
                        .body
                        .chunks(16)
                        .map(|chunk| Ok(Bytes::copy_from_slice(chunk)))
                        .collect();
                    StreamBody::new(futures_util::stream::iter(chunks)).into()
                };
                Box::new(
                    PutAttachmentCommandData::new(
                        "__this__",
                        command["Name"].as_str().unwrap(),
                        content,
                        command["ContentType"].as_str(),
                        None,
                    )
                    .unwrap(),
                ) as Box<dyn CommandData>
            })
            .collect();
        RunConversationOperation::<Answer>::new("weather", "chats/")
            .unwrap()
            .user_prompt(["Read my notes."])
            .attachment_commands(commands)
    };
    check_multipart_turn_request(
        turn,
        recorded!("attachments", "turn_1.request.json"),
        multipart,
    )
    .await;
    assert_eq!(parts[2].body, b"Rain is expected at noon.");
    assert!(parts[3].body.starts_with(b"\x89PNG\r\n\x1a\n"));
}

#[test]
fn creation_options_request() {
    let options = AiConversationCreationOptions::new()
        .add_parameter("city", "Paris")
        .unwrap()
        .add_parameter_with_options(
            "user",
            "users/1-A",
            AiConversationParameterOptions::new().send_to_model(false),
        )
        .unwrap()
        .expiration_in_sec(3600)
        .max_model_iterations_per_call(3);
    let turn = RunConversationOperation::<Answer>::new("weather", "chats/")
        .unwrap()
        .user_prompt(["What is the weather here?"])
        .creation_options(options);
    check_turn_request(&turn, recorded!("creation_options", "turn_1.request.json"));
}

/// The explicit schema of the `output_options` scenario's second turn.
const FORECAST_SCHEMA: &str = r#"{"name":"forecast","strict":true,"schema":{"type":"object","properties":{"Summary":{"type":"string"},"Score":{"type":"integer"}},"required":["Summary","Score"],"additionalProperties":false}}"#;

#[test]
fn output_options_requests() {
    let sample = Forecast {
        summary: "a short summary".to_owned(),
        score: 5,
    };
    let first = RunConversationOperation::<Forecast>::new("weather", "chats/")
        .unwrap()
        .user_prompt(["Summarize the forecast."])
        .output_options(AiOutputOptions::with_sample_object(&sample).unwrap());
    check_turn_request(&first, recorded!("output_options", "turn_1.request.json"));

    let (conversation_id, change_vector) =
        continuation(recorded!("output_options", "turn_1.response.json"));
    let second = RunConversationOperation::<Forecast>::new("weather", conversation_id.clone())
        .unwrap()
        .user_prompt(["And tomorrow?"])
        .output_options(AiOutputOptions::with_output_schema(FORECAST_SCHEMA).unwrap())
        .change_vector(change_vector);
    check_turn_request(&second, recorded!("output_options", "turn_2.request.json"));

    let (_, change_vector) = continuation(recorded!("output_options", "turn_2.response.json"));
    let third = RunConversationOperation::<Answer>::new("weather", conversation_id)
        .unwrap()
        .user_prompt(["Just answer."])
        .output_options(AiOutputOptions::new())
        .debug(true)
        .change_vector(change_vector);
    check_turn_request(&third, recorded!("output_options", "turn_3.request.json"));
}

#[test]
fn cancel_pending_actions_requests() {
    let first = RunConversationOperation::<Answer>::new("weather", "chats/")
        .unwrap()
        .user_prompt(["How warm is it in Paris?"]);
    check_turn_request(
        &first,
        recorded!("cancel_pending_actions", "turn_1.request.json"),
    );

    let (conversation_id, change_vector) =
        continuation(recorded!("cancel_pending_actions", "turn_1.response.json"));
    let second = RunConversationOperation::<Answer>::new("weather", conversation_id)
        .unwrap()
        .user_prompt(["Never mind."])
        .cancel_pending_action_tools(true)
        .change_vector(change_vector);
    check_turn_request(
        &second,
        recorded!("cancel_pending_actions", "turn_2.request.json"),
    );
}

/// Builds the messages requests for `levels` and compares them with `requests.json`.
fn check_messages_requests(recorded: &[u8], messages: &[u8], levels: &[AiConversationDetailLevel]) {
    let recorded = json(recorded);
    let recorded = recorded.as_array().unwrap();
    assert_eq!(recorded.len(), levels.len());
    let conversation_id = json(messages)["ConversationId"]
        .as_str()
        .unwrap()
        .to_owned();
    for (level, recorded) in levels.iter().zip(recorded) {
        let operation = GetConversationMessagesOperation::with_options(
            GetConversationMessagesOptions::new(conversation_id.clone())
                .detail_level(level.clone()),
        )
        .unwrap();
        let command = operation
            .get_command(&DocumentConventions::default())
            .unwrap();
        let request = command.create_request(&node()).unwrap();
        assert!(command.is_read_request());
        assert_eq!(command.raft_unique_request_id(), None);
        assert_eq!(request.method.as_str(), recorded["method"]);
        assert_eq!(path(&request), recorded["path"].as_str().unwrap());
        assert!(request.body.is_none() && request.headers.is_empty());
    }
}

#[test]
fn messages_requests() {
    use AiConversationDetailLevel::{Detailed, Full, Simple};
    check_messages_requests(
        recorded!("conversation_messages", "requests.json"),
        recorded!("conversation_messages", "messages_simple.json"),
        &[Simple, Detailed, Full],
    );
    check_messages_requests(
        recorded!("attachments", "requests.json"),
        recorded!("attachments", "messages_full.json"),
        &[Full],
    );
    check_messages_requests(
        recorded!("creation_options", "requests.json"),
        recorded!("creation_options", "messages_full.json"),
        &[Full],
    );
    check_messages_requests(
        recorded!("cancel_pending_actions", "requests.json"),
        recorded!("cancel_pending_actions", "messages_detailed.json"),
        &[Detailed],
    );
}
